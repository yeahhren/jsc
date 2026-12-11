pub(crate) mod accessors;
pub mod legacy;
mod symbols;
pub use symbols::step_fast;

use crate::value::View;
use super::link_constructor;
use super::string::get_substitution;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::{PropKey, ALL, WRITABLE};
use crate::regexp::{compile_cached, Flags, Program, RegExpData, UNSET};
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

pub struct Compiled {
    pub program: Rc<Program>,
    pub flags: Flags,
    pub source: JsStr,
}

pub fn regexp_parts(o: &Obj) -> Option<Compiled> {
    match &o.borrow().class {
        Class::RegExp(d) => Some(Compiled { program: d.program.clone(), flags: d.flags, source: d.source.clone() }),
        _ => None,
    }
}

#[inline]
pub fn regexp_flags(o: &Obj) -> Option<Flags> {
    match &o.borrow().class {
        Class::RegExp(d) => Some(d.flags),
        _ => None,
    }
}

pub fn pristine_flags(vm: &Vm, o: &Obj) -> Option<Flags> {
    if !crate::regexp::pristine_protos() {
        return None;
    }
    let proto = vm.intr.regexp_proto.as_ref()?;
    let b = o.borrow();
    let Class::RegExp(d) = &b.class else { return None };
    (b.props.named_count() == 1 && b.proto.as_ref().is_some_and(|p| p.ptr_eq(proto))).then_some(d.flags)
}

fn this_regexp(vm: &mut Vm, this: &Value) -> JsResult<(Obj, Compiled)> {
    if let View::Obj(o) = this.view() {
        if let Some(c) = regexp_parts(o) {
            return Ok((o.clone(), c));
        }
    }
    vm.type_error("Receiver is not a RegExp object")
}

pub fn initialize(vm: &mut Vm, o: &Obj, pattern: &Value, flags: &Value, legacy: bool) -> JsResult<()> {
    let p = if pattern.is_undefined() { JsStr::empty() } else { vm.to_string(pattern)? };
    let f = if flags.is_undefined() { JsStr::empty() } else { vm.to_string(flags)? };
    let flag_text = f.to_rust();
    let Some(parsed) = Flags::parse(&flag_text) else {
        return vm.syntax_error(&format!("Invalid flags supplied to RegExp constructor '{flag_text}'"));
    };
    let program = match compile_cached(&p, &parsed) {
        Ok(prog) => prog,
        Err(msg) => {
            let pattern_text = String::from_utf16_lossy(&p.units());
            return vm.syntax_error(&format!("Invalid regular expression: /{pattern_text}/{flag_text}: {msg}"));
        }
    };
    o.borrow_mut().set_class(Class::RegExp(Box::new(RegExpData { source: p, flags: parsed, program, legacy, realm: vm.realm })));
    vm.put(o, "lastIndex", Value::Num(0.0))
}

fn construct(vm: &mut Vm, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let pattern = arg(args, 0);
    let flags = arg(args, 1);
    let pattern_is_regexp = super::string::is_regexp(vm, &pattern)?;
    let ctor = vm.intr.ctors.get("RegExp").cloned();
    if nt.is_none() && pattern_is_regexp && flags.is_undefined() {
        if let View::Obj(po) = (&pattern).view() {
            let pc = vm.get_str(po, "constructor")?;
            if let (View::Obj(pc), Some(c)) = ((&pc).view(), &ctor) {
                if pc.ptr_eq(c) {
                    return Ok(pattern);
                }
            }
        }
    }
    let (p, f) = match (&pattern).view() {
        View::Obj(po) if regexp_parts(po).is_some() => {
            let parts = regexp_parts(po).expect("regexp data");
            let f = if flags.is_undefined() { Value::Str(flag_string(&parts.flags)) } else { flags.clone() };
            (Value::Str(parts.source), f)
        }
        View::Obj(po) if pattern_is_regexp => {
            let src = vm.get_str(po, "source")?;
            let f = if flags.is_undefined() { vm.get_str(po, "flags")? } else { flags.clone() };
            (src, f)
        }
        _ => (pattern.clone(), flags.clone()),
    };
    let default = vm.intr.protos.get("RegExp.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    let proto = match nt {
        Some(nt) => vm.proto_from_constructor(nt, &default)?,
        None => match &ctor {
            Some(c) => vm.proto_from_constructor(c, &default)?,
            None => default,
        },
    };
    let o = Obj::new(Some(proto), Class::Ordinary);
    o.set_raw("lastIndex", Value::Num(0.0), WRITABLE);
    let legacy = match (nt, &ctor) {
        (Some(nt), Some(c)) => nt.ptr_eq(c),
        _ => true,
    };
    initialize(vm, &o, &p, &f, legacy)?;
    Ok(Value::Obj(o))
}

type LiteralKey = (usize, usize);

thread_local! {
    static LITERALS: std::cell::RefCell<rustc_hash::FxHashMap<LiteralKey, (JsStr, JsStr, Rc<Program>, Flags)>> =
        std::cell::RefCell::new(rustc_hash::FxHashMap::default());
}

pub fn literal(vm: &mut Vm, p: JsStr, f: JsStr) -> JsResult<Value> {
    let key = (p.data_addr(), f.data_addr());
    let hit = LITERALS.with(|l| {
        l.borrow().get(&key).filter(|e| e.0.ptr_eq(&p) && e.1.ptr_eq(&f)).map(|e| (e.2.clone(), e.3))
    });
    if let (Some((program, flags)), Some(proto)) = (hit, vm.intr.regexp_proto.clone()) {
        let o = Obj::new(Some(proto), Class::RegExp(Box::new(RegExpData { source: p, flags, program, legacy: true, realm: vm.realm })));
        o.set_raw(last_index_key(), Value::Num(0.0), WRITABLE);
        return Ok(Value::Obj(o));
    }
    let ctor = vm.intr_ctor("RegExp");
    let r = vm.construct(&ctor, &[Value::Str(p.clone()), Value::Str(f.clone())], None)?;
    if let View::Obj(o) = r.view() {
        if let Some(c) = regexp_parts(o) {
            LITERALS.with(|l| {
                let mut l = l.borrow_mut();
                if l.len() >= 1024 {
                    l.clear();
                }
                l.insert(key, (p.perm(), f.perm(), c.program, c.flags));
            });
        }
    }
    Ok(r)
}

pub fn flag_string(f: &Flags) -> JsStr {
    let mut s = String::new();
    for (on, c) in [
        (f.has_indices, 'd'),
        (f.global, 'g'),
        (f.ignore_case, 'i'),
        (f.multiline, 'm'),
        (f.dot_all, 's'),
        (f.unicode, 'u'),
        (f.unicode_sets, 'v'),
        (f.sticky, 'y'),
    ] {
        if on {
            s.push(c);
        }
    }
    JsStr::from(s)
}

thread_local! {
    static LAST_INDEX: PropKey = PropKey::name("lastIndex");
    static EXEC: PropKey = PropKey::name("exec");
}

pub fn last_index_key() -> PropKey {
    LAST_INDEX.with(|k| k.clone())
}

fn last_index(vm: &mut Vm, o: &Obj) -> JsResult<f64> {
    if let Some(n) = raw_last_index(o) {
        return Ok(if n.is_nan() || n <= 0.0 { 0.0 } else { n.min(9007199254740991.0).floor() });
    }
    let v = vm.get(o, &last_index_key())?;
    vm.to_length(&v)
}

pub(super) fn raw_last_index(o: &Obj) -> Option<f64> {
    let b = o.borrow();
    LAST_INDEX.with(|k| match b.props.get(k)? {
        crate::property::PropRef::Stored(p) => p.num(),
        _ => None,
    })
}

pub fn set_last_index(vm: &mut Vm, o: &Obj, n: f64) -> JsResult<()> {
    let done = LAST_INDEX.with(|k| {
        let mut b = o.borrow_mut();
        match b.props.get_mut(k) {
            Some(p) if p.flags & WRITABLE != 0 => p.num_mut().map(|slot| *slot = n).is_some(),
            _ => false,
        }
    });
    if done {
        return Ok(());
    }
    vm.put(o, last_index_key(), Value::Num(n))
}

fn capture_value(input: &JsStr, caps: &[usize], g: usize) -> Value {
    let (s, e) = (caps[2 * g], caps[2 * g + 1]);
    if s == UNSET || e == UNSET {
        Value::Undefined
    } else {
        Value::Str(input.slice(s, e))
    }
}

#[inline]
fn is_lead(u: u16) -> bool {
    (0xD800..0xDC00).contains(&u)
}

#[inline]
fn is_trail(u: u16) -> bool {
    (0xDC00..0xE000).contains(&u)
}

pub fn unicode_start_r(r: crate::string::Repr<'_>, start: usize) -> usize {
    match r {
        crate::string::Repr::L(_) => start,
        crate::string::Repr::W(w) => unicode_start(w, start),
    }
}

pub fn unicode_start(units: &[u16], start: usize) -> usize {
    if start > 0 && start < units.len() && is_trail(units[start]) && is_lead(units[start - 1]) {
        start - 1
    } else {
        start
    }
}

fn exec_raw(vm: &mut Vm, o: &Obj, c: &Compiled, input: &JsStr, caps: &mut Vec<usize>) -> JsResult<bool> {
    let mut index = last_index(vm, o)?;
    let use_last = c.flags.global || c.flags.sticky;
    if !use_last {
        index = 0.0;
    }
    if index > input.len() as f64 {
        if use_last {
            set_last_index(vm, o, 0.0)?;
        }
        return Ok(false);
    }
    let mut start = index as usize;
    if use_last && c.flags.is_unicode() {
        start = unicode_start_r(input.repr(), start);
    }
    if !c.program.exec_repr(input.repr(), start, c.flags.sticky, caps) {
        if use_last {
            set_last_index(vm, o, 0.0)?;
        }
        return Ok(false);
    }
    if use_last {
        set_last_index(vm, o, caps[1] as f64)?;
    }
    legacy::record(vm, o, input, caps);
    Ok(true)
}

thread_local! {
    static CAPS_POOL: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn take_caps() -> Vec<usize> {
    CAPS_POOL.with(|p| std::mem::take(&mut *p.borrow_mut()))
}

pub fn recycle_caps(caps: Vec<usize>) {
    CAPS_POOL.with(|p| {
        let mut p = p.borrow_mut();
        if p.capacity() < caps.capacity() {
            *p = caps;
        }
    });
}

fn builtin_exec(vm: &mut Vm, o: &Obj, c: &Compiled, input: &JsStr) -> JsResult<Value> {
    let mut caps = take_caps();
    if !exec_raw(vm, o, c, input, &mut caps)? {
        recycle_caps(caps);
        return Ok(Value::Null);
    }
    let r = build_match(vm, c, input, &caps);
    recycle_caps(caps);
    r
}

fn build_match(vm: &mut Vm, c: &Compiled, input: &JsStr, caps: &[usize]) -> JsResult<Value> {
    build_match_parts(vm, &c.program, &c.flags, input, caps)
}

pub(super) fn build_match_parts(vm: &mut Vm, program: &Program, flags: &Flags, input: &JsStr, caps: &[usize]) -> JsResult<Value> {
    let count = program.group_count;
    if !flags.has_indices && program.names.is_empty() && count > 0 && count <= crate::elems::INLINE_MAX {
        let a = Obj::array_inline(Some(vm.intr.array_proto.clone()), 4, count);
        let d = unsafe { &mut *a.0.data.as_ptr() };
        d.props.init_match_keep(count, Value::Num(caps[0] as f64), Value::Str(input.clone()), Value::Undefined);
        for g in 0..count {
            d.props.elems_mut().push(capture_value(input, caps, g));
        }
        return Ok(Value::Obj(a));
    }
    let mut items: Vec<Value> = Vec::with_capacity(count);
    for g in 0..count {
        items.push(capture_value(input, caps, g));
    }
    let groups = named_groups_of(program, &items);
    let a = Obj::with_inline(Some(vm.intr.array_proto.clone()), Class::Array, 4);
    a.borrow_mut().props.init_match(items, Value::Num(caps[0] as f64), Value::Str(input.clone()), groups);
    if flags.has_indices {
        let pairs: Vec<Value> = (0..count)
            .map(|g| {
                if caps[2 * g] == UNSET || caps[2 * g + 1] == UNSET {
                    Value::Undefined
                } else {
                    Value::Obj(vm.new_array(vec![Value::Num(caps[2 * g] as f64), Value::Num(caps[2 * g + 1] as f64)]))
                }
            })
            .collect();
        let indices = vm.new_array(pairs.clone());
        let index_groups = if program.names.is_empty() {
            Value::Undefined
        } else {
            let og = Obj::new(None, Class::Ordinary);
            for (name, g) in &program.names {
                let key = PropKey::name(name);
                if matches!(pairs[*g].view(), View::Obj(_)) || !og.borrow().props.contains_key(&key) {
                    og.set_raw(key, pairs[*g].clone(), ALL);
                }
            }
            Value::Obj(og)
        };
        indices.set_raw("groups", index_groups, ALL);
        a.set_raw("indices", Value::Obj(indices), ALL);
    }
    Ok(Value::Obj(a))
}

fn named_groups(_vm: &mut Vm, c: &Compiled, items: &[Value]) -> Value {
    named_groups_of(&c.program, items)
}

fn named_groups_of(program: &Program, items: &[Value]) -> Value {
    if program.names.is_empty() {
        return Value::Undefined;
    }
    let groups = Obj::new(None, Class::Ordinary);
    for (name, g) in &program.names {
        let key = PropKey::name(name);
        let defined = !items[*g].is_undefined();
        if defined || !groups.borrow().props.contains_key(&key) {
            groups.set_raw(key, items[*g].clone(), ALL);
        }
    }
    Value::Obj(groups)
}

pub fn groups_value(vm: &mut Vm, c: &Compiled, input: &JsStr, caps: &[usize]) -> Value {
    if c.program.names.is_empty() {
        return Value::Undefined;
    }
    let items: Vec<Value> = (0..c.program.group_count).map(|g| capture_value(input, caps, g)).collect();
    named_groups(vm, c, &items)
}

pub fn captures_of(input: &JsStr, caps: &[usize]) -> Vec<Value> {
    (1..caps.len() / 2).map(|g| capture_value(input, caps, g)).collect()
}

fn is_builtin_exec(vm: &Vm, v: &Value) -> bool {
    match (v.view(), &vm.intr.regexp_exec) {
        (View::Obj(f), Some(e)) => f.ptr_eq(e),
        _ => false,
    }
}

pub fn pristine(vm: &Vm, o: &Obj) -> Option<Compiled> {
    if !crate::regexp::pristine_protos() {
        return None;
    }
    let proto = vm.intr.regexp_proto.as_ref()?;
    let b = o.borrow();
    let Class::RegExp(d) = &b.class else { return None };
    if !b.proto.as_ref().is_some_and(|p| p.ptr_eq(proto)) || b.props.named_count() != 1 {
        return None;
    }
    let key = last_index_key();
    match b.props.get(&key)? {
        crate::property::PropRef::Stored(p) if p.flags & WRITABLE != 0 && p.num().is_some() => {}
        _ => return None,
    }
    Some(Compiled { program: d.program.clone(), flags: d.flags, source: d.source.clone() })
}

pub enum Step {
    Null,
    Raw(Compiled, Vec<usize>),
    Obj(Value),
}

pub fn exec_step(vm: &mut Vm, r: &Obj, s: &JsStr) -> JsResult<Step> {
    let c = match pristine(vm, r) {
        Some(c) => c,
        None => {
            let exec = vm.get(r, &EXEC.with(|k| k.clone()))?;
            if !is_builtin_exec(vm, &exec) && exec.is_callable() {
                let result = vm.call(&exec, &Value::Obj(r.clone()), &[Value::Str(s.clone())])?;
                if !result.is_object() && !result.is_null() {
                    return vm.type_error("object null is not a function");
                }
                return Ok(if result.is_null() { Step::Null } else { Step::Obj(result) });
            }
            match regexp_parts(r) {
                Some(c) => c,
                None => return vm.type_error("RegExp exec method called on incompatible receiver"),
            }
        }
    };
    let mut caps = take_caps();
    if exec_raw(vm, r, &c, s, &mut caps)? {
        Ok(Step::Raw(c, caps))
    } else {
        recycle_caps(caps);
        Ok(Step::Null)
    }
}

const INLINE_CAPS: usize = 24;

#[inline(always)]
pub(super) fn fast_run<R>(vm: &mut Vm, o: &Obj, input: &JsStr, on_hit: impl FnOnce(&mut Vm, &Program, &Flags, &[usize]) -> R) -> Option<Option<R>> {
    if !crate::regexp::pristine_protos() {
        return None;
    }
    let proto = vm.intr.regexp_proto.as_ref()?;
    let (program, flags, legacy, start) = {
        let d = unsafe { &mut *o.0.data.as_ptr() };
        if !d.proto.as_ref().is_some_and(|p| p.ptr_eq(proto)) || d.props.has_dict() || d.props.named_count() != 1 {
            return None;
        }
        let Class::RegExp(r) = &d.class else { return None };
        let (flags, legacy) = (r.flags, r.legacy && r.realm == vm.realm);
        let program: *const Program = Rc::as_ptr(&r.program);
        let p0 = d.props.val_at(0)?;
        if p0.flags & WRITABLE == 0 {
            return None;
        }
        let li = p0.num()?;
        let mut start = 0usize;
        if flags.global || flags.sticky {
            let n = if li.is_nan() || li <= 0.0 { 0.0 } else { li.floor() };
            if n > input.len() as f64 {
                *d.props.val_at_mut(0)?.num_mut()? = 0.0;
                return Some(None);
            }
            start = n as usize;
        }
        (program, flags, legacy, start)
    };
    let program: &Program = unsafe { &*program };
    let use_last = flags.global || flags.sticky;
    let r = input.repr();
    let start = if use_last && flags.is_unicode() { unicode_start_r(r, start) } else { start };
    let n = program.group_count * 2;
    let mut buf = [UNSET; INLINE_CAPS];
    let mut heap = Vec::new();
    let caps: &mut [usize] = if n <= INLINE_CAPS {
        &mut buf[..n]
    } else {
        heap.resize(n, UNSET);
        &mut heap[..]
    };
    let hit = program.exec_repr_in(r, start, flags.sticky, caps);
    if use_last {
        let d = unsafe { &mut *o.0.data.as_ptr() };
        *d.props.val_at_mut(0)?.num_mut()? = if hit { caps[1] as f64 } else { 0.0 };
    }
    if !hit {
        return Some(None);
    }
    if legacy {
        legacy::record_enabled(vm, input, caps);
    } else {
        vm.intr.legacy_regexp = crate::builtins::LegacyRegExp::Invalid;
    }
    Some(Some(on_hit(vm, program, &flags, caps)))
}

fn fast_exec_value(vm: &mut Vm, o: &Obj, s: &JsStr) -> Option<JsResult<Value>> {
    match fast_run(vm, o, s, |vm, p, f, caps| build_match_parts(vm, p, f, s, caps))? {
        None => Some(Ok(Value::Null)),
        Some(r) => Some(r),
    }
}

unsafe extern "C" fn fast_test(vm: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let View::Obj(o) = (&*this).view() else { return 2 };
    if argc == 0 {
        return 2;
    }
    let View::Str(s) = (&*args).view() else { return 2 };
    match fast_run(&mut *vm, o, s, |_, _, _, _| ()) {
        Some(b) => {
            std::ptr::write(out, Value::Bool(b.is_some()));
            0
        }
        None => 2,
    }
}

unsafe extern "C" fn fast_exec(vm: *mut Vm, this: *const Value, args: *const Value, argc: u32, out: *mut Value) -> u32 {
    let View::Obj(o) = (&*this).view() else { return 2 };
    if argc == 0 {
        return 2;
    }
    let View::Str(s) = (&*args).view() else { return 2 };
    match fast_exec_value(&mut *vm, o, s) {
        None => 2,
        Some(Ok(v)) => {
            std::ptr::write(out, v);
            0
        }
        Some(Err(e)) => {
            std::ptr::write(out, e);
            1
        }
    }
}

pub type FastFn = unsafe extern "C" fn(*mut Vm, *const Value, *const Value, u32, *mut Value) -> u32;

pub fn fast_entries() -> [(&'static str, FastFn); 2] {
    [("test", fast_test as FastFn), ("exec", fast_exec as FastFn)]
}

pub fn regexp_exec(vm: &mut Vm, r: &Obj, s: &JsStr) -> JsResult<Value> {
    if let Some(v) = fast_exec_value(vm, r, s) {
        return v;
    }
    match exec_step(vm, r, s)? {
        Step::Null => Ok(Value::Null),
        Step::Obj(v) => Ok(v),
        Step::Raw(c, caps) => {
            let r = build_match(vm, &c, s, &caps);
            recycle_caps(caps);
            r
        }
    }
}

pub fn advance_index(s: &JsStr, index: f64, unicode: bool) -> f64 {
    let i = index as usize;
    if unicode
        && i + 1 < s.len()
        && (0xD800..0xDC00).contains(&s.at(i))
        && (0xDC00..0xE000).contains(&s.at(i + 1))
    {
        index + 2.0
    } else {
        index + 1.0
    }
}

pub fn expand_replacement(
    vm: &mut Vm,
    matched: &JsStr,
    input: &JsStr,
    position: usize,
    captures: &[Value],
    named: &Value,
    replace: &Value,
    template: &JsStr,
) -> JsResult<Vec<u16>> {
    if replace.is_callable() {
        let mut args = vec![Value::Str(matched.clone())];
        args.extend_from_slice(captures);
        args.push(Value::Num(position as f64));
        args.push(Value::Str(input.clone()));
        if !named.is_undefined() {
            args.push(named.clone());
        }
        let r = vm.call(replace, &Value::Undefined, &args)?;
        return Ok(vm.to_string(&r)?.units().to_vec());
    }
    let named = if named.is_undefined() { Value::Undefined } else { Value::Obj(vm.to_object(named)?) };
    get_substitution(vm, &matched.units(), input.repr(), position, captures, &named, &template.units())
}

pub fn init(vm: &mut Vm) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor("RegExp", 2, |vm, _, args, nt| construct(vm, args, nt));
    link_constructor(vm, "RegExp", "RegExp.prototype", &ctor, &proto);
    gate!("RegExp_prototype__exec", vm, proto, vm.def_fn(&proto, "exec", 1, |vm, this, args, _| {
        let (o, c) = this_regexp(vm, this)?;
        let s = vm.to_string(&arg(args, 0))?;
        if let Some(v) = fast_exec_value(vm, &o, &s) {
            return v;
        }
        builtin_exec(vm, &o, &c, &s)
    }));
    gate!("RegExp_prototype__test", vm, proto, vm.def_fn(&proto, "test", 1, |vm, this, args, _| {
        let View::Obj(o) = this.view() else {
            return vm.type_error("RegExp.prototype.test called on incompatible receiver");
        };
        let s = vm.to_string(&arg(args, 0))?;
        if let Some(hit) = fast_run(vm, o, &s, |_, _, _, _| ()) {
            return Ok(Value::Bool(hit.is_some()));
        }
        Ok(Value::Bool(match exec_step(vm, o, &s)? {
            Step::Null => false,
            Step::Obj(_) => true,
            Step::Raw(_, caps) => {
                recycle_caps(caps);
                true
            }
        }))
    }));
    gate!("RegExp_prototype__toString", vm, proto, vm.def_fn(&proto, "toString", 0, |vm, this, _, _| {
        let View::Obj(o) = this.view() else {
            return vm.type_error("RegExp.prototype.toString called on incompatible receiver");
        };
        let source = vm.get_str(o, "source")?;
        let s = vm.to_string(&source)?;
        let flags = vm.get_str(o, "flags")?;
        let f = vm.to_string(&flags)?;
        Ok(Value::str(&format!("/{s}/{f}")))
    }));
    gate!("RegExp_prototype__compile", vm, proto, vm.def_fn(&proto, "compile", 2, |vm, this, args, _| {
        let (o, _) = this_regexp(vm, this)?;
        let allowed = matches!(&o.borrow().class, Class::RegExp(d) if d.legacy && d.realm == vm.realm);
        if !allowed {
            return vm.type_error("RegExp.prototype.compile cannot be used on this receiver");
        }
        let (p, f) = match (&arg(args, 0)).view() {
            View::Obj(po) if regexp_parts(po).is_some() => {
                if !arg(args, 1).is_undefined() {
                    return vm.type_error("flags must be undefined when pattern is a RegExp");
                }
                let parts = regexp_parts(po).expect("regexp data");
                (Value::Str(parts.source), Value::Str(flag_string(&parts.flags)))
            }
            other => (other.to_value(), arg(args, 1)),
        };
        initialize(vm, &o, &p, &f, true)?;
        Ok(this.clone())
    }));
    accessors::init(vm, &ctor, &proto);
    legacy::init(vm, &ctor);
    symbols::init(vm, &proto);
    vm.intr.regexp_exec = match proto.get_own(&PropKey::name("exec")).map(|p| p.into_slot()) {
        Some(crate::property::Slot::Data(v)) => match v.view() {
            View::Obj(f) => Some(*f),
            _ => None,
        },
        _ => None,
    };
    vm.intr.regexp_proto = Some(proto);
}

const OBSERVED: [&str; 13] = ["exec", "flags", "global", "ignoreCase", "multiline", "dotAll", "unicode", "unicodeSets", "sticky", "hasIndices", "source", "constructor", "lastIndex"];

pub fn protect(vm: &mut Vm) {
    use crate::watch::Cond;
    let ctor = vm.intr.ctors.get("RegExp").cloned();
    let Some(proto) = vm.intr.regexp_proto else { return };
    let mut conds = Vec::new();
    for o in std::iter::once(proto).chain(ctor) {
        let keys: Vec<PropKey> = o.borrow().props.named_keys().cloned().collect();
        for k in keys {
            if let Some(c) = crate::watch::equals_now(&o, &k) {
                conds.push((o, c));
            }
        }
        conds.push((o, Cond::Proto(crate::watch::proto_word(&o.borrow()))));
    }
    let syms = [&vm.sym.match_, &vm.sym.match_all, &vm.sym.replace, &vm.sym.search, &vm.sym.split, &vm.sym.species];
    let extra = OBSERVED.iter().map(|n| PropKey::name(n)).chain(syms.into_iter().map(|s| PropKey::Sym(s.clone())));
    for k in extra {
        if proto.borrow().props.get(&k).is_none() {
            conds.push((proto, Cond::Absent(k)));
        }
    }
    crate::watch::arm(crate::watch::P_REGEXP, conds);
}
