use crate::object::{Class, FuncKind, NativeFunc, Obj};
use crate::realm::RealmState;
use crate::property::{PropKey, HIDDEN};
use crate::string::JsStr;
use crate::symbol::Symbol;
use crate::value::{JsResult, Value};
use rustc_hash::FxHashMap;
use std::collections::VecDeque;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ErrorKind {
    Error,
    Type,
    Range,
    Reference,
    Syntax,
    Eval,
    Uri,
}

pub struct Intrinsics {
    pub object_proto: Obj,
    pub function_proto: Obj,
    pub array_proto: Obj,
    pub string_proto: Obj,
    pub number_proto: Obj,
    pub boolean_proto: Obj,
    pub symbol_proto: Obj,
    pub error_protos: FxHashMap<u8, Obj>,
    pub protos: FxHashMap<&'static str, Obj>,
    pub buffer_proto: Option<Obj>,
    pub abuf_proto: Option<Obj>,
    pub ctors: FxHashMap<&'static str, Obj>,
    pub legacy_regexp: crate::builtins::LegacyRegExp,
    pub regexp_proto: Option<Obj>,
    pub regexp_exec: Option<Obj>,
    pub collection_next: Vec<Obj>,
    pub iter_fast: Option<[Obj; 4]>,
    pub promise: crate::promise::PromiseIntr,
    pub error_stack: Option<(Obj, Obj, Symbol, Symbol)>,
    pub args_cache: Option<(Obj, Obj, &'static crate::shape::Shape)>,
}

pub struct WellKnown {
    pub iterator: Symbol,
    pub async_iterator: Symbol,
    pub has_instance: Symbol,
    pub to_primitive: Symbol,
    pub to_string_tag: Symbol,
    pub species: Symbol,
    pub is_concat_spreadable: Symbol,
    pub unscopables: Symbol,
    pub match_: Symbol,
    pub match_all: Symbol,
    pub replace: Symbol,
    pub search: Symbol,
    pub split: Symbol,
    pub dispose: Symbol,
    pub async_dispose: Symbol,
}

impl WellKnown {
    fn new() -> WellKnown {
        let s = |n: &str| Symbol::new(Some(JsStr::from(format!("Symbol.{n}"))));
        WellKnown {
            iterator: s("iterator"),
            async_iterator: s("asyncIterator"),
            has_instance: s("hasInstance"),
            to_primitive: s("toPrimitive"),
            to_string_tag: s("toStringTag"),
            species: s("species"),
            is_concat_spreadable: s("isConcatSpreadable"),
            unscopables: s("unscopables"),
            match_: s("match"),
            match_all: s("matchAll"),
            replace: s("replace"),
            search: s("search"),
            split: s("split"),
            dispose: s("dispose"),
            async_dispose: s("asyncDispose"),
        }
    }
}

pub struct LexBinding {
    pub value: Value,
    pub mutable: bool,
}

pub use crate::gc::capture::Job;

#[repr(C)]
pub struct Vm {
    pub depth: usize,
    pub max_depth: usize,
    pub stack_limit: usize,
    pub ap_word: u64,
    pub op_word: u64,
    pub nret: Value,
    pub ta_epoch: *const u64,
    pub nflag: u8,
    pub singles: *const Value,
    pub tni: *const u64,
    pub typeofs: *const Value,
    pub realm: u32,
    pub lex_epoch: u32,
    pub global: Obj,
    pub intr: Intrinsics,
    pub sym: WellKnown,
    pub global_lex: FxHashMap<JsStr, LexBinding>,
    pub realms: Vec<Option<RealmState>>,
    pub symbol_registry: FxHashMap<JsStr, Symbol>,
    pub jobs: VecDeque<(Value, crate::promise::Micro)>,
    pub jobs_old: std::cell::Cell<usize>,
    pub async_ctx: Value,
    pub template_cache: FxHashMap<(usize, u32), Obj>,
    pub cycle_guard: Vec<usize>,
    pub timers: crate::timers::Timers,
    pub host: crate::host::HostLoop,
    pub deadline: Option<std::time::Instant>,
    pub ticks: u32,
    pub aborted: bool,
    pub modules: FxHashMap<Rc<str>, Rc<crate::module::Module>>,
    pub script_origin: Rc<str>,
    pub frames: Vec<(*const crate::interp::Frame, usize)>,
    pub temp_roots: Vec<Rc<dyn crate::gc::capture::HandlerFn>>,
    pub native_depth: u32,
    pub forin_hint: crate::objops::ForInHint,
    pub words: usize,
    pub inst: usize,
    pub await_callee: u64,
    pub await_realm: u32,
    pub await_serial: u32,
    pub inline_rec: usize,
    pub co_cur: usize,
    pub gen_next: u64,
    pub arr_next: u64,
    pub iter_pool: Vec<crate::object::Obj>,
    pub forin_pool: Vec<crate::object::Obj>,
}

#[inline(never)]
fn stack_probe() -> usize {
    let x = 0u8;
    std::hint::black_box(&x) as *const u8 as usize
}

pub fn pure_stack_limit() -> usize {
    stack_probe().saturating_sub(1 << 20)
}

pub fn blank_realm() -> RealmState {
    let object_proto = Obj::new(None, Class::Ordinary);
    let function_proto = Obj::new_function(
        Some(object_proto.clone()),
        FuncKind::Native(NativeFunc {
            call: Rc::new(|_, _, _, _| Ok(Value::Undefined)),
            constructor: false,
            realm: 0,
            html_dda: false,
            intr: Default::default(),
            fast: Default::default(),
            roots: None,
        }),
    );
    let make = |class: Class| Obj::new(Some(object_proto.clone()), class);
    let intr = Intrinsics {
        array_proto: make(Class::Array),
        string_proto: make(Class::String(JsStr::empty())),
        number_proto: make(Class::Number(0.0)),
        boolean_proto: make(Class::Boolean(false)),
        symbol_proto: make(Class::Ordinary),
        error_protos: FxHashMap::default(),
        buffer_proto: None,
        abuf_proto: None,
        protos: FxHashMap::default(),
        ctors: FxHashMap::default(),
        legacy_regexp: Default::default(),
        regexp_proto: None,
        regexp_exec: None,
        collection_next: Vec::new(),
        iter_fast: None,
        promise: Default::default(),
        error_stack: None,
        args_cache: None,
        object_proto: object_proto.clone(),
        function_proto,
    };
    let global = Obj::new(Some(object_proto), Class::Ordinary);
    global.borrow_mut().props.force_dict();
    RealmState { global, intr, global_lex: FxHashMap::default() }
}

impl Vm {
    pub fn new() -> Vm {
        #[cfg(test)]
        crate::features::register_all();
        let RealmState { global, intr, global_lex } = blank_realm();
        let mut vm = Vm {
            global,
            intr,
            realm: 0,
            realms: vec![None],
            sym: WellKnown::new(),
            global_lex,
            symbol_registry: FxHashMap::default(),
            jobs: VecDeque::new(),
            jobs_old: std::cell::Cell::new(0),
            async_ctx: Value::Undefined,
            lex_epoch: 0,
            depth: 0,
            max_depth: 600,
            stack_limit: crate::vm::pure_stack_limit(),
            ap_word: 0,
            op_word: 0,
            nret: Value::Undefined,
            ta_epoch: crate::builtins::typedarray::direct::epoch_ptr(),
            nflag: 0,
            singles: crate::string::single_table(),
            tni: crate::tni::empty_table(),
            typeofs: crate::convert::typeof_table(),
            template_cache: FxHashMap::default(),
            cycle_guard: Vec::new(),
            timers: Default::default(),
            host: Default::default(),
            deadline: None,
            ticks: 0,
            aborted: false,
            modules: FxHashMap::default(),
            script_origin: Rc::from(""),
            frames: Vec::new(),
            temp_roots: Vec::new(),
            native_depth: 0,
            forin_hint: Default::default(),
            words: 0,
            inst: 0,
            await_callee: 0,
            await_realm: 0,
            await_serial: 0,
            inline_rec: 0,
            co_cur: 0,
            gen_next: 0,
            arr_next: 0,
            iter_pool: Vec::new(),
            forin_pool: Vec::new(),
        };
        vm.sync_proto_words();
        vm.intr.array_proto.set_raw("length", Value::Num(0.0), crate::property::WRITABLE);
        crate::builtins::init(&mut vm);
        vm
    }

    pub fn deadline_exceeded(&mut self) -> bool {
        if self.aborted {
            return true;
        }
        if self.deadline.is_some_and(|d| std::time::Instant::now() >= d) {
            self.aborted = true;
        }
        self.aborted
    }

    pub fn error_proto(&self, kind: ErrorKind) -> Obj {
        self.intr.error_protos.get(&(kind as u8)).cloned().unwrap_or_else(|| self.intr.object_proto.clone())
    }

    pub fn make_error(&mut self, kind: ErrorKind, msg: &str) -> Value {
        let proto = self.error_proto(kind);
        let e = Obj::new(Some(proto), Class::Error(crate::stackmap::capture_for_error(self)));
        crate::builtins::install_stack(self, &e);
        e.set_raw("message", Value::str(msg), HIDDEN);
        Value::Obj(e)
    }

    pub fn throw<T>(&mut self, kind: ErrorKind, msg: &str) -> JsResult<T> {
        Err(self.make_error(kind, msg))
    }

    pub fn type_error<T>(&mut self, msg: &str) -> JsResult<T> {
        self.throw(ErrorKind::Type, msg)
    }

    pub fn range_error<T>(&mut self, msg: &str) -> JsResult<T> {
        self.throw(ErrorKind::Range, msg)
    }

    pub fn reference_error<T>(&mut self, msg: &str) -> JsResult<T> {
        self.throw(ErrorKind::Reference, msg)
    }

    pub fn syntax_error<T>(&mut self, msg: &str) -> JsResult<T> {
        self.throw(ErrorKind::Syntax, msg)
    }

    pub fn sync_proto_words(&mut self) {
        self.ap_word = self.intr.array_proto.0.word();
        self.op_word = self.intr.object_proto.0.word();
    }

    pub fn set_stack_budget(&mut self, bytes: usize) {
        self.stack_limit = stack_probe().saturating_sub(bytes);
    }

    pub fn new_object(&self) -> Obj {
        Obj::new(Some(self.intr.object_proto.clone()), Class::Ordinary)
    }

    pub fn new_array_with(&self, n: usize, mut f: impl FnMut(usize) -> Value) -> Obj {
        if n == 0 || n > crate::elems::INLINE_MAX {
            return self.new_array((0..n).map(f).collect());
        }
        let arr = Obj::array_inline(Some(self.intr.array_proto.clone()), 1, n);
        let d = unsafe { &mut *arr.0.data.as_ptr() };
        d.props.init_array_keep(n as f64);
        for i in 0..n {
            d.props.elems_mut().push(f(i));
        }
        arr
    }

    pub fn new_pair(&self, a: Value, b: Value) -> Obj {
        let mut it = [a, b].into_iter();
        self.new_array_with(2, |_| it.next().unwrap_or(Value::Undefined))
    }

    pub fn new_array(&self, items: Vec<Value>) -> Obj {
        let arr = Obj::new(Some(self.intr.array_proto.clone()), Class::Array);
        let len = items.len() as f64;
        arr.borrow_mut().props.init_array(items, len);
        arr
    }

    pub fn run_jobs(&mut self) {
        loop {
            if !self.timers.ticks.is_empty() && !self.run_ticks() {
                return;
            }
            while let Some((ctx, m)) = self.jobs.pop_front() {
                self.jobs_old.set(self.jobs_old.get().saturating_sub(1));
                let prev = std::mem::replace(&mut self.async_ctx, ctx);
                let _ = self.run_micro(m);
                self.async_ctx = prev;
            }
            if self.timers.ticks.is_empty() {
                return;
            }
        }
    }

    pub fn enqueue(&mut self, job: Job) {
        let ctx = self.async_ctx.clone();
        self.jobs.push_back((ctx, crate::promise::Micro::Boxed(job)));
    }

    pub fn enqueue_in(&mut self, ctx: Value, job: Job) {
        self.jobs.push_back((ctx, crate::promise::Micro::Boxed(job)));
    }

    pub fn enqueue_micro(&mut self, m: crate::promise::Micro) {
        let ctx = self.async_ctx.clone();
        self.jobs.push_back((ctx, m));
    }
}

impl Default for Vm {
    fn default() -> Self {
        Vm::new()
    }
}
