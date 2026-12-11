use crate::value::View;
use crate::bytecode::{FuncCode, Op};
use crate::env::Env;
use crate::object::{Class, ClassField, Closure, ClosureKind, FieldKind, FuncKind, Obj};
use crate::property::{Desc, Prop, PropKey, CONFIGURABLE, HIDDEN, WRITABLE};
use crate::value::{JsResult, Value};
use crate::vm::{ErrorKind, Vm};
use std::rc::Rc;

pub struct TryHandler {
    pub target: u32,
    pub sp: usize,
    pub env: Option<Env>,
}

pub enum DelegateInput {
    Incoming(Resume),
    Settled(CallKind, Value),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CallKind {
    Next,
    Throw,
    Return,
}

pub enum Delegate {
    Idle,
    Yielded,
    Awaiting(CallKind),
    Input(DelegateInput),
}

pub struct Frame {
    pub code: Rc<FuncCode>,
    pub pc: usize,
    pub stack: Vec<Value>,
    pub env: Option<Env>,
    pub fn_env: Option<Env>,
    pub handlers: Vec<TryHandler>,
    pub args: Vec<Value>,
    pub retval: Value,
    pub func: Option<Obj>,
    pub delegate: Delegate,
}

pub enum Flow {
    Next,
    Return(Value),
    Yield(Value),
    YieldResult(Value),
    Await(Value),
    Start,
    TailCall(Box<(Value, Value, Vec<Value>)>),
}

#[derive(Clone)]
pub enum Resume {
    Next(Value),
    Throw(Value),
    Return(Value),
}

impl Frame {
    pub fn push(&mut self, v: Value) {
        self.stack.push(v);
    }

    pub fn pop(&mut self) -> Value {
        self.stack.pop().expect("operand stack underflow")
    }

    pub fn peek(&self) -> &Value {
        self.stack.last().expect("operand stack empty")
    }

    fn catches(&self, target: u32) -> bool {
        !matches!(self.code.ops.get(target as usize), Some(Op::Gosub(_)) | Some(Op::IterCloseSilent))
    }

    pub fn handle_exception(&mut self, e: Value) -> Result<(), Value> {
        let injected = e.is_empty();
        while let Some(h) = self.handlers.pop() {
            if injected && self.catches(h.target) {
                continue;
            }
            self.stack.truncate(h.sp);
            self.env = h.env;
            self.stack.push(e);
            self.pc = h.target as usize;
            return Ok(());
        }
        Err(e)
    }
}

struct FrameGuard(*mut Vm);

impl Drop for FrameGuard {
    fn drop(&mut self) {
        unsafe { (*self.0).frames.pop() };
    }
}

fn note_interpreted(code: &FuncCode) {
    thread_local! {
        static ON: bool = overture_base::log::enabled(overture_base::log::Level::Debug, "fallback");
        static COUNTS: std::cell::RefCell<std::collections::HashMap<usize, u64>> = std::cell::RefCell::new(std::collections::HashMap::new());
    }
    if !ON.with(|o| *o) {
        return;
    }
    let n = COUNTS.with(|c| {
        let mut c = c.borrow_mut();
        let e = c.entry(code as *const FuncCode as usize).or_insert(0);
        *e += 1;
        *e
    });
    let mut p = 1u64;
    while p < n {
        p *= 10;
    }
    if p != n {
        return;
    }
    let at = (code.span.0 as usize).min(code.source.len());
    let line = code.source.as_bytes()[..at].iter().filter(|b| **b == b'\n').count() + 1;
    let name = code.name.to_string();
    overture_base::log::debug("fallback", format_args!("interpreted call #{n} {}@{}:{} kind={:?}", if name.is_empty() { "<anon>" } else { &name }, code.origin, line, code.kind));
}

pub fn run(vm: &mut Vm, f: &mut Frame) -> JsResult<Flow> {
    if f.pc == 0 {
        note_interpreted(&f.code);
    }
    let _guard = FrameGuard(vm as *mut Vm);
    vm.frames.push((f as *const Frame, &_guard as *const FrameGuard as usize));
    if let Some(n) = f.code.native.get() {
        return unsafe { crate::aot::run_native(vm, f, n) };
    }
    let code = f.code.clone();
    loop {
        vm.ticks = vm.ticks.wrapping_add(1);
        if vm.ticks & 0xFFF == 0 {
            crate::gc::collect::poll(vm);
        }
        if (vm.ticks & 0xFFF == 0 || vm.aborted) && vm.deadline_exceeded() {
            f.handlers.clear();
            return vm.range_error("Execution time limit exceeded");
        }
        crate::exec_fast::run_fast(f, &code);
        match crate::exec::step_slow(vm, f, &code) {
            Ok(Flow::Next) => {}
            Ok(other) => return Ok(other),
            Err(e) => f.handle_exception(e)?,
        }
    }
}

pub fn resume(vm: &mut Vm, f: &mut Frame, mode: Resume, started: bool) -> JsResult<Flow> {
    let mode = match std::mem::replace(&mut f.delegate, Delegate::Idle) {
        Delegate::Yielded => {
            f.delegate = Delegate::Input(DelegateInput::Incoming(mode));
            return finish(run(vm, f), f);
        }
        Delegate::Awaiting(kind) => match mode {
            Resume::Next(v) => {
                f.delegate = Delegate::Input(DelegateInput::Settled(kind, v));
                return finish(run(vm, f), f);
            }
            other => other,
        },
        _ => mode,
    };
    match mode {
        Resume::Next(v) => {
            if started {
                f.push(v);
            }
        }
        Resume::Throw(e) => f.handle_exception(e)?,
        Resume::Return(v) => {
            f.retval = v.clone();
            if f.handle_exception(Value::Empty).is_err() {
                return Ok(Flow::Return(v));
            }
        }
    }
    finish(run(vm, f), f)
}

fn finish(outcome: JsResult<Flow>, f: &mut Frame) -> JsResult<Flow> {
    match outcome {
        Err(e) if e.is_empty() => Ok(Flow::Return(std::mem::replace(&mut f.retval, Value::Undefined))),
        other => other,
    }
}

struct FnShapes {
    plain: &'static crate::shape::Shape,
    with_proto: &'static crate::shape::Shape,
    sloppy: &'static crate::shape::Shape,
    ctor: &'static crate::shape::Shape,
    proto_key: PropKey,
}

thread_local! {
    static FN_SHAPES: FnShapes = {
        let root = crate::shape::Shape::root();
        let plain = root.add_always_attr(&PropKey::name("length"), CONFIGURABLE).add_always_attr(&PropKey::name("name"), CONFIGURABLE);
        let with_proto = plain.add_always_attr(&PropKey::name("prototype"), WRITABLE);
        let sloppy = plain.add_always_attr(&PropKey::name("arguments"), 0).add_always_attr(&PropKey::name("caller"), 0).add_always_attr(&PropKey::name("prototype"), WRITABLE);
        let ctor = root.add_always_attr(&PropKey::name("constructor"), HIDDEN);
        FnShapes { plain, with_proto, sloppy, ctor, proto_key: PropKey::name("prototype") }
    };
}

impl Vm {
    pub fn make_function(&mut self, code: Rc<FuncCode>, env: Option<Env>) -> Obj {
        let kind = code.kind;
        let proto = match kind {
            ClosureKind::Generator => self.intr.protos.get("GeneratorFunction.prototype"),
            ClosureKind::Async | ClosureKind::AsyncArrow => self.intr.protos.get("AsyncFunction.prototype"),
            ClosureKind::AsyncGenerator => self.intr.protos.get("AsyncGeneratorFunction.prototype"),
            _ => None,
        }
        .cloned()
        .unwrap_or_else(|| self.intr.function_proto.clone());
        let name = code.name.clone();
        let length = code.param_count;
        let sloppy = matches!(kind, ClosureKind::Normal) && !code.strict && !code.is_class_constructor;
        let closure = Closure { code, env, home: None, kind, fields: Vec::new(), realm: self.realm };
        let f = Obj::new_function_inline(Some(proto), FuncKind::Closure(closure), if sloppy { 5 } else { 3 });
        let len = Prop::data(Value::Num(length as f64), CONFIGURABLE);
        let nm = Prop::data(Value::Str(name), CONFIGURABLE);
        match kind {
            ClosureKind::Normal => {
                FN_SHAPES.with(|s| {
                    if sloppy {
                        f.borrow_mut().props.init_shaped(s.sloppy, [len, nm, Prop::data(Value::Null, 0), Prop::data(Value::Null, 0), Prop::data(Value::Empty, WRITABLE)]);
                    } else {
                        f.borrow_mut().props.init_shaped(s.with_proto, [len, nm, Prop::data(Value::Empty, WRITABLE)]);
                    }
                });
            }
            _ => FN_SHAPES.with(|s| f.borrow_mut().props.init_shaped(s.plain, [len, nm])),
        }
        match kind {
            ClosureKind::Generator | ClosureKind::AsyncGenerator => {
                let key =
                    if kind == ClosureKind::Generator { "Generator.prototype" } else { "AsyncGenerator.prototype" };
                let parent = self.intr.protos.get(key).cloned().unwrap_or_else(|| self.intr.object_proto.clone());
                let p = Obj::new(Some(parent), Class::Ordinary);
                f.set_raw("prototype", Value::Obj(p), WRITABLE);
            }
            _ => {}
        }
        f
    }

    pub fn has_lazy_proto(f: &Obj) -> bool {
        let d = f.borrow();
        if !matches!(&d.class, Class::Function(k) if matches!(&**k, FuncKind::Closure(c) if c.kind == ClosureKind::Normal)) {
            return false;
        }
        FN_SHAPES.with(|s| match d.props.get(&s.proto_key) {
            Some(crate::property::PropRef::Stored(p)) => p.val().is_some_and(|v| v.is_empty()),
            _ => false,
        })
    }

    pub fn materialize_proto(&self, f: &Obj) -> Option<Obj> {
        let realm = {
            let d = f.borrow();
            let Class::Function(k) = &d.class else { return None };
            let FuncKind::Closure(c) = &**k else { return None };
            if c.kind != ClosureKind::Normal {
                return None;
            }
            c.realm
        };
        if !Vm::has_lazy_proto(f) {
            return None;
        }
        let op = self.proto_in_realm(realm, &self.intr.object_proto);
        let p = Obj::new(Some(op), Class::Ordinary);
        FN_SHAPES.with(|s| {
            p.borrow_mut().props.init_shaped(s.ctor, [Prop::data(Value::Obj(*f), HIDDEN)]);
            let mut d = f.borrow_mut();
            if let Some(v) = d.props.get_mut(&s.proto_key).and_then(|x| x.val_mut()) {
                *v = Value::Obj(p);
            }
        });
        Some(p)
    }

    pub fn proto_from_constructor(&mut self, nt: &Obj, default: &Obj) -> JsResult<Obj> {
        thread_local! {
            static PROTOTYPE: crate::property::PropKey = crate::property::PropKey::name("prototype");
        }
        let direct = PROTOTYPE.with(|k| {
            let d = nt.borrow();
            if !matches!(d.class, Class::Function(_)) {
                return None;
            }
            let i = d.props.find_named(k)?;
            match d.props.val_at(i) {
                Some(p) if p.val().is_some_and(|v| v.is_object()) => Some(p.val().unwrap().as_object().unwrap().clone()),
                _ => None,
            }
        });
        if let Some(p) = direct {
            return Ok(p);
        }
        if let Some(p) = self.materialize_proto(nt) {
            return Ok(p);
        }
        match self.get_str(nt, "prototype")?.view() {
            View::Obj(p) => Ok(*p),
            _ => {
                let Some(realm) = self.checked_function_realm(nt) else {
                    return self.type_error("Cannot get the realm of a revoked proxy");
                };
                Ok(self.proto_in_realm(realm, default))
            }
        }
    }

    pub fn new_frame(
        &mut self,
        code: &Rc<FuncCode>,
        f: &Obj,
        cenv: Option<Env>,
        home: Option<Obj>,
        this: &Value,
        nt: Option<&Obj>,
        args: &[Value],
    ) -> JsResult<Frame> {
        let fn_env = Env::new(code.fn_layout.clone(), cenv);
        if let Some(s) = code.this_slot {
            if code.kind != ClosureKind::DerivedConstructor {
                let t = if code.strict {
                    this.clone()
                } else {
                    match this.view() {
                        View::Undefined | View::Null | View::Empty => Value::Obj(self.global.clone()),
                        View::Obj(_) => this.clone(),
                        _ => Value::Obj(self.to_object(this)?),
                    }
                };
                fn_env.set(s as usize, t);
            }
        }
        if let Some(s) = code.new_target_slot {
            fn_env.set(s as usize, nt.map_or(Value::Undefined, |o| Value::Obj(o.clone())));
        }
        if let Some(s) = code.home_slot {
            fn_env.set(s as usize, home.map_or(Value::Undefined, Value::Obj));
        }
        if let Some(s) = code.func_slot {
            fn_env.set(s as usize, Value::Obj(f.clone()));
        }
        if let Some(s) = code.self_slot {
            fn_env.set(s as usize, Value::Obj(f.clone()));
        }
        Ok(Frame {
            code: code.clone(),
            pc: 0,
            stack: Vec::with_capacity(8),
            env: Some(fn_env.clone()),
            fn_env: Some(fn_env),
            handlers: Vec::new(),
            args: args.to_vec(),
            retval: Value::Undefined,
            func: Some(f.clone()),
            delegate: Delegate::Idle,
        })
    }

    pub fn run_script(&mut self, source: &str) -> JsResult<Value> {
        let code = match crate::features::compile_script(source, self.script_origin.clone()) {
            Ok(c) => c,
            Err(e) => {
                if let Some(m) = e.0.strip_prefix("EvalError: ") {
                    return self.throw(ErrorKind::Eval, m);
                }
                let msg = e.0.strip_prefix("SyntaxError: ").unwrap_or(&e.0).to_string();
                return self.throw(ErrorKind::Syntax, &msg);
            }
        };
        self.run_code(code)
    }

    pub fn run_code(&mut self, code: Rc<FuncCode>) -> JsResult<Value> {
        if let Some(ff) = code.fast.get() {
            let this = Value::Obj(self.global.clone());
            let func = self.global.clone();
            let env: Option<crate::env::Env> = None;
            let ctx = crate::fast::FastCtx { code: &*code, env: &env, this: &this, func: &func, nt: std::ptr::null() };
            let mut out = std::mem::MaybeUninit::<Value>::uninit();
            let none: [Value; 0] = [];
            let st = unsafe { ff(self, &ctx, none.as_ptr(), 0, out.as_mut_ptr()) };
            let v = unsafe { out.assume_init() };
            return if st == 0 { Ok(Value::Undefined) } else { Err(v) };
        }
        let mut frame = Frame {
            code,
            pc: 0,
            stack: Vec::new(),
            env: None,
            fn_env: None,
            handlers: Vec::new(),
            args: Vec::new(),
            retval: Value::Undefined,
            func: None,
            delegate: Delegate::Idle,
        };
        run(self, &mut frame)?;
        Ok(std::mem::replace(&mut frame.retval, Value::Undefined))
    }

    pub fn initialize_fields(&mut self, obj: &Obj, ctor: &Obj) -> JsResult<()> {
        let fields: Vec<ClassField> = match &ctor.borrow().class {
            Class::Function(k) => match &**k {
                FuncKind::Closure(c) => c.fields.clone(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        let recv = Value::Obj(obj.clone());
        let mut added: Vec<PropKey> = Vec::new();
        for field in fields.iter().filter(|f| f.kind != FieldKind::Field) {
            self.define_private_member(obj, field, Some(&mut added))?;
        }
        for field in fields.iter().filter(|f| f.kind == FieldKind::Field) {
            let v = match &field.init {
                Some(init) => self.call_obj(init, &recv, &[])?,
                None => Value::Undefined,
            };
            if field.private {
                self.private_add(obj, &field.key, Prop::data(v, WRITABLE))?;
            } else if !self.create_data_property(obj, &field.key, v)? {
                return self.type_error("Cannot define class field");
            }
        }
        Ok(())
    }

    pub fn define_private_static(&mut self, ctor: &Obj, field: &ClassField) -> JsResult<()> {
        self.define_private_member(ctor, field, None)
    }

    fn define_private_member(&mut self, obj: &Obj, field: &ClassField, added: Option<&mut Vec<PropKey>>) -> JsResult<()> {
        let f = field.init.clone();
        match field.kind {
            FieldKind::Method => {
                self.private_add(obj, &field.key, Prop::data(f.map_or(Value::Undefined, Value::Obj), 0))
            }
            FieldKind::Getter | FieldKind::Setter => {
                if let Some(added) = added {
                    if !added.contains(&field.key) {
                        if obj.borrow().props.contains_key(&field.key) {
                            return self.type_error("Cannot initialize private member twice on the same object");
                        }
                        added.push(field.key.clone());
                    }
                }
                let existing = obj.get_own(&field.key);
                let (mut g, mut s) = match existing.map(|p| p.into_slot()) {
                    Some(crate::property::Slot::Accessor(a)) => {
                        let a = *a;
                        (a.get, a.set)
                    }
                    _ => (None, None),
                };
                if field.kind == FieldKind::Getter {
                    g = f;
                } else {
                    s = f;
                }
                obj.borrow_mut().props.insert(field.key.clone(), Prop::accessor(g, s, 0));
                Ok(())
            }
            FieldKind::Field => Ok(()),
        }
    }

    pub fn private_add(&mut self, obj: &Obj, key: &PropKey, p: Prop) -> JsResult<()> {
        if obj.borrow().props.contains_key(key) {
            return self.type_error("Cannot initialize private member twice on the same object");
        }
        obj.borrow_mut().props.insert(key.clone(), p);
        Ok(())
    }

    pub fn define_accessor_half(
        &mut self,
        target: &Obj,
        key: &PropKey,
        f: Obj,
        getter: bool,
        flags: u8,
    ) -> JsResult<()> {
        let mut d = Desc {
            enumerable: Some(flags & crate::property::ENUMERABLE != 0),
            configurable: Some(true),
            ..Desc::default()
        };
        if getter {
            d.get = Some(Value::Obj(f));
        } else {
            d.set = Some(Value::Obj(f));
        }
        if !self.define_own_property(target, key, &d)? {
            return self.type_error("Cannot redefine property");
        }
        Ok(())
    }

    pub fn set_closure_home(&mut self, f: &Obj, home: &Obj) {
        if let Class::Function(k) = &mut f.borrow_mut().class {
            if let FuncKind::Closure(c) = &mut **k {
                c.home = Some(home.clone());
            }
        }
    }
}

pub fn call_closure(vm: &mut Vm, f: &Obj, this: &Value, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let (code, cenv, home) = match &f.borrow().class {
        Class::Function(k) => match &**k {
            FuncKind::Closure(c) => (c.code.clone(), c.env.clone(), c.home.clone()),
            _ => unreachable!("closure expected"),
        },
        _ => unreachable!("function expected"),
    };
    if code.is_class_constructor && nt.is_none() {
        let name = code.name.to_rust();
        return vm.type_error(&format!("Class constructor {name} cannot be invoked without 'new'"));
    }
    if nt.is_none() {
        if let Some(ff) = code.fast.get() {
            let ctx = crate::fast::FastCtx {
                code: &*code,
                env: &cenv,
                this,
                func: f,
                nt: std::ptr::null(),
            };
            let mut out = std::mem::MaybeUninit::<Value>::uninit();
            let st = unsafe { ff(vm, &ctx, args.as_ptr(), args.len() as u32, out.as_mut_ptr()) };
            let v = unsafe { out.assume_init() };
            return if st == 0 { Ok(v) } else { Err(v) };
        }
    }
    if nt.is_none() {
        if let Some(rf) = code.resume.get() {
            match code.kind {
                ClosureKind::Generator => return crate::generator::start_native(vm, f, code, cenv, this, rf, args),
                ClosureKind::AsyncGenerator => return crate::asyncgen::start_native(vm, f, code, cenv, this, rf, args),
                ClosureKind::Async | ClosureKind::AsyncArrow => {
                    let direct = crate::fast::await_marked(vm, f);
                    return crate::asyncfn::start_native(vm, f, code, cenv, this, rf, args, direct);
                }
                _ => {}
            }
        }
    }
    let frame = vm.new_frame(&code, f, cenv, home, this, nt, args)?;
    match code.kind {
        ClosureKind::Generator => crate::generator::start_generator(vm, f, frame),
        ClosureKind::Async | ClosureKind::AsyncArrow => {
            vm.await_callee = 0;
            crate::generator::start_async(vm, frame)
        }
        ClosureKind::AsyncGenerator => crate::generator::start_async_generator(vm, f, frame),
        _ => run_to_value(vm, frame),
    }
}

fn plain_closure(f: &Value) -> Option<(Obj, Rc<FuncCode>, Option<Env>, Option<Obj>, u32)> {
    let View::Obj(o) = f.view() else { return None };
    match &o.borrow().class {
        Class::Function(k) => match &**k {
            FuncKind::Closure(c)
                if matches!(c.code.kind, ClosureKind::Normal | ClosureKind::Arrow | ClosureKind::Method) =>
            {
                Some((o.clone(), c.code.clone(), c.env.clone(), c.home.clone(), c.realm))
            }
            _ => None,
        },
        _ => None,
    }
}

fn run_to_value(vm: &mut Vm, mut frame: Frame) -> JsResult<Value> {
    loop {
        match run(vm, &mut frame)? {
            Flow::Return(v) => return Ok(v),
            Flow::TailCall(call) => {
                let (func, this, args) = *call;
                match plain_closure(&func) {
                    Some((fo, code, cenv, home, realm)) => {
                        vm.realm_switch(realm);
                        frame = vm.new_frame(&code, &fo, cenv, home, &this, None, &args)?;
                    }
                    None => return vm.call(&func, &this, &args),
                }
            }
            _ => return Ok(Value::Undefined),
        }
    }
}

pub fn construct_closure(vm: &mut Vm, f: &Obj, args: &[Value], nt: &Obj, caller: u32) -> JsResult<Value> {
    let (code, cenv, home) = match &f.borrow().class {
        Class::Function(k) => match &**k {
            FuncKind::Closure(c) => (c.code.clone(), c.env.clone(), c.home.clone()),
            _ => unreachable!("closure expected"),
        },
        _ => unreachable!("function expected"),
    };
    let derived = code.kind == ClosureKind::DerivedConstructor;
    let mut this = Value::Undefined;
    if !derived {
        let default = vm.intr.object_proto.clone();
        let proto = vm.proto_from_constructor(nt, &default)?;
        let cap = code.ctor_cap.get() as usize;
        let obj = Obj::with_inline(Some(proto), Class::Ordinary, if cap > 0 { cap } else { 4 });
        if code.has_fields {
            vm.initialize_fields(&obj, f)?;
        }
        this = Value::Obj(obj);
    }
    if !derived {
        if let Some(ff) = code.fast.get() {
            let ctx = crate::fast::FastCtx { code: &*code, env: &cenv, this: &this, func: f, nt };
            let mut out = std::mem::MaybeUninit::<Value>::uninit();
            let st = unsafe { ff(vm, &ctx, args.as_ptr(), args.len() as u32, out.as_mut_ptr()) };
            let v = unsafe { out.assume_init() };
            if st != 0 {
                return Err(v);
            }
            if let View::Obj(o) = (&this).view() {
                let n = o.borrow().props.named_count();
                if n > code.ctor_cap.get() as usize && n < 64 {
                    code.ctor_cap.set(n as u8);
                }
            }
            return Ok(if v.is_object() { v } else { this });
        }
    }
    if derived {
        if let Some(ff) = code.fast.get() {
            let empty = Value::Empty;
            let ctx = crate::fast::FastCtx { code: &*code, env: &cenv, this: &empty, func: f, nt };
            let mut out = std::mem::MaybeUninit::<Value>::uninit();
            let st = unsafe { ff(vm, &ctx, args.as_ptr(), args.len() as u32, out.as_mut_ptr()) };
            let v = unsafe { out.assume_init() };
            if st != 0 {
                return Err(v);
            }
            return Ok(v);
        }
    }
    let mut frame = vm.new_frame(&code, f, cenv, home, &this, Some(nt), args)?;
    let result = match run(vm, &mut frame)? {
        Flow::Return(v) => v,
        Flow::TailCall(call) => {
            let (func, this, args) = *call;
            vm.call(&func, &this, &args)?
        }
        _ => Value::Undefined,
    };
    if result.is_object() {
        return Ok(result);
    }
    if derived {
        if !result.is_undefined() {
            vm.realm_switch(caller);
            return vm.type_error("Derived constructors may only return object or undefined");
        }
        let bound = match code.this_slot {
            Some(slot) => frame.fn_env.as_ref().map(|e| e.get(slot as usize)).unwrap_or(Value::Empty),
            None => Value::Empty,
        };
        if bound.is_empty() {
            vm.realm_switch(caller);
            return vm.reference_error("Must call super constructor in derived class before accessing 'this' or returning from derived constructor");
        }
        return Ok(bound);
    }
    Ok(this)
}
