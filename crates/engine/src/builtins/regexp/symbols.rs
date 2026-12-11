use crate::value::View;
use super::{
    advance_index, captures_of, expand_replacement, groups_value, last_index_key, legacy, pristine, recycle_caps, regexp_exec,
    set_last_index, take_caps, unicode_start_r, Compiled,
};
use crate::builtins::string::get_substitution;
use crate::regexp::UNSET;
use crate::builtins::iterator::{define_iterator_proto, host_state};
use crate::builtins::species_constructor;
use crate::convert::same_value;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, HIDDEN};
use crate::string::{JsStr, StrBuf};
use crate::value::{JsResult, Value};
use crate::gc::trace::{Trace, Tracer};
use crate::vm::Vm;

struct MatchIter {
    matcher: Obj,
    input: JsStr,
    global: bool,
    unicode: bool,
    done: bool,
}

fn receiver(vm: &mut Vm, this: &Value) -> JsResult<Obj> {
    match this.view() {
        View::Obj(o) => Ok(o.clone()),
        _ => vm.type_error("RegExp method called on incompatible receiver"),
    }
}

fn flags_of(vm: &mut Vm, rx: &Obj) -> JsResult<String> {
    let f = vm.get_str(rx, "flags")?;
    Ok(vm.to_string(&f)?.to_rust())
}

fn last_index_of(vm: &mut Vm, rx: &Obj) -> JsResult<f64> {
    let v = vm.get_str(rx, "lastIndex")?;
    vm.to_length(&v)
}

fn match_string(vm: &mut Vm, result: &Value) -> JsResult<JsStr> {
    let first = vm.get_v(result, &PropKey::Index(0))?;
    vm.to_string(&first)
}

fn bump_last_index(vm: &mut Vm, rx: &Obj, input: &JsStr, unicode: bool) -> JsResult<()> {
    let this_index = last_index_of(vm, rx)?;
    vm.put(rx, "lastIndex", Value::Num(advance_index(input, this_index, unicode)))
}

fn symbol_match(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let rx = receiver(vm, this)?;
    let s = vm.to_string(&arg(args, 0))?;
    if let Some(c) = pristine(vm, &rx) {
        if c.flags.global {
            return fast_match(vm, &rx, &s, &c);
        }
        return regexp_exec(vm, &rx, &s);
    }
    let flags = flags_of(vm, &rx)?;
    if !flags.contains('g') {
        return regexp_exec(vm, &rx, &s);
    }
    let unicode = flags.contains('u') || flags.contains('v');
    vm.put(&rx, "lastIndex", Value::Num(0.0))?;
    let mut matches = Vec::new();
    loop {
        let result = regexp_exec(vm, &rx, &s)?;
        if result.is_null() {
            break;
        }
        let m = match_string(vm, &result)?;
        let empty = m.is_empty();
        matches.push(Value::Str(m));
        if empty {
            bump_last_index(vm, &rx, &s, unicode)?;
        }
    }
    if matches.is_empty() {
        return Ok(Value::Null);
    }
    Ok(Value::Obj(vm.new_array(matches)))
}

fn symbol_match_all(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let rx = receiver(vm, this)?;
    let s = vm.to_string(&arg(args, 0))?;
    if let (Some(c), Some(proto)) = (pristine(vm, &rx), vm.intr.regexp_proto.clone()) {
        let li = super::raw_last_index(&rx).unwrap_or(0.0);
        let li = if li.is_nan() || li <= 0.0 { 0.0 } else { li.min(9007199254740991.0).floor() };
        let matcher = Obj::new(
            Some(proto),
            Class::RegExp(Box::new(crate::regexp::RegExpData {
                source: c.source.clone(),
                flags: c.flags,
                program: c.program.clone(),
                legacy: true,
                realm: vm.realm,
            })),
        );
        matcher.set_raw(last_index_key(), Value::Num(li), crate::property::WRITABLE);
        let state = MatchIter { matcher, input: s, global: c.flags.global, unicode: c.flags.is_unicode(), done: false };
        let it_proto =
            vm.intr.protos.get("RegExpStringIterator.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
        return Ok(Value::Obj(Obj::new(Some(it_proto), Class::Host(Box::new(state)))));
    }
    let default = vm.intr_ctor("RegExp");
    let c = species_constructor(vm, &rx, &default)?;
    let flags = flags_of(vm, &rx)?;
    let matcher = vm.construct(&c, &[this.clone(), Value::str(&flags)], None)?;
    let View::Obj(matcher) = matcher.view() else {
        return vm.type_error("species constructor did not return an object");
    };
    let li = last_index_of(vm, &rx)?;
    vm.put(&matcher, "lastIndex", Value::Num(li))?;
    let state = MatchIter {
        matcher: *matcher,
        input: s,
        global: flags.contains('g'),
        unicode: flags.contains('u') || flags.contains('v'),
        done: false,
    };
    let proto =
        vm.intr.protos.get("RegExpStringIterator.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    Ok(Value::Obj(Obj::new(Some(proto), Class::Host(Box::new(state)))))
}

thread_local! {
    static MATCH_NEXT: std::cell::Cell<Option<Obj>> = const { std::cell::Cell::new(None) };
}

fn match_step(vm: &mut Vm, this: &Value) -> Option<JsResult<Option<Value>>> {
    let (matcher, input, global, unicode, done) =
        host_state::<MatchIter, _>(this, |s| (s.matcher, s.input.clone(), s.global, s.unicode, s.done))?;
    if done {
        return Some(Ok(None));
    }
    let finish = |this: &Value| {
        host_state::<MatchIter, _>(this, |s| s.done = true);
    };
    let step = (|| {
        let fast = super::fast_run(vm, &matcher, &input, |vm, p, f, caps| (super::build_match_parts(vm, p, f, &input, caps), caps[0] == caps[1]));
        let (result, empty) = match fast {
            Some(None) => {
                finish(this);
                return Ok(None);
            }
            Some(Some((r, empty))) => (r?, Some(empty)),
            None => {
                let r = regexp_exec(vm, &matcher, &input)?;
                if r.is_null() {
                    finish(this);
                    return Ok(None);
                }
                (r, None)
            }
        };
        if !global {
            finish(this);
            return Ok(Some(result));
        }
        let empty = match empty {
            Some(e) => e,
            None => match_string(vm, &result)?.is_empty(),
        };
        if empty {
            bump_last_index(vm, &matcher, &input, unicode)?;
        }
        Ok(Some(result))
    })();
    Some(step)
}

pub fn step_fast(vm: &mut Vm, iter: &Value, next_fn: &Value) -> Option<JsResult<Option<Value>>> {
    let View::Obj(nf) = next_fn.view() else { return None };
    if !MATCH_NEXT.with(|c| c.get()).is_some_and(|g| g.ptr_eq(nf)) {
        return None;
    }
    match_step(vm, iter)
}

fn match_iter_next(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    match match_step(vm, this) {
        None => vm.type_error("next method called on incompatible receiver"),
        Some(Ok(None)) => Ok(vm.create_iter_result(Value::Undefined, true)),
        Some(Ok(Some(v))) => Ok(vm.create_iter_result(v, false)),
        Some(Err(e)) => Err(e),
    }
}

fn symbol_replace(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let rx = receiver(vm, this)?;
    let s = vm.to_string(&arg(args, 0))?;
    let replace = arg(args, 1);
    let template = if replace.is_callable() { JsStr::empty() } else { vm.to_string(&replace)? };
    if let Some(c) = pristine(vm, &rx) {
        return fast_replace(vm, &rx, &s, &c, &replace, &template);
    }
    let global = vm.get_str(&rx, "global")?.to_boolean();
    let unicode = global && {
        let u = vm.get_str(&rx, "unicode")?.to_boolean();
        u || matches!(&rx.borrow().class, crate::object::Class::RegExp(d) if d.flags.unicode_sets)
    };
    if global {
        vm.put(&rx, "lastIndex", Value::Num(0.0))?;
    }
    let mut results = crate::gc::root::Rooted::new(Vec::new());
    loop {
        let result = regexp_exec(vm, &rx, &s)?;
        if result.is_null() {
            break;
        }
        results.push(result.clone());
        if !global {
            break;
        }
        if match_string(vm, &result)?.is_empty() {
            bump_last_index(vm, &rx, &s, unicode)?;
        }
    }
    let mut out = StrBuf::new();
    let mut next = 0usize;
    for result in results.iter().cloned() {
        let View::Obj(ro) = (&result).view() else { continue };
        let len_v = vm.get_str(ro, "length")?;
        let n_captures = (vm.to_length(&len_v)? as usize).saturating_sub(1);
        let matched = match_string(vm, &result)?;
        let idx_v = vm.get_str(ro, "index")?;
        let position = vm.to_integer_or_infinity(&idx_v)?.clamp(0.0, s.len() as f64) as usize;
        let mut captures = Vec::with_capacity(n_captures);
        for n in 1..=n_captures {
            let c = vm.get(ro, &PropKey::Index(n as u32))?;
            captures.push(if c.is_undefined() { c } else { Value::Str(vm.to_string(&c)?) });
        }
        let named = vm.get_str(ro, "groups")?;
        let replacement = expand_replacement(vm, &matched, &s, position, &captures, &named, &replace, &template)?;
        if position >= next {
            out.push_repr(s.repr().sub(next, position));
            out.push_units(&replacement);
            if out.len() > crate::builtins::string::MAX_STRING_LENGTH {
                return vm.range_error("Invalid string length");
            }
            next = position + matched.len();
        }
    }
    if next < s.len() {
        out.push_repr(s.repr().sub(next, s.len()));
    }
    Ok(Value::Str(out.finish()))
}

fn symbol_search(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let rx = receiver(vm, this)?;
    let s = vm.to_string(&arg(args, 0))?;
    if let Some(c) = pristine(vm, &rx) {
        let mut caps = take_caps();
        let r = if c.program.exec_repr(s.repr(), 0, c.flags.sticky, &mut caps) {
            legacy::record(vm, &rx, &s, &caps);
            caps[0] as f64
        } else {
            -1.0
        };
        recycle_caps(caps);
        return Ok(Value::Num(r));
    }
    let previous = vm.get_str(&rx, "lastIndex")?;
    if !same_value(&previous, &Value::Num(0.0)) {
        vm.put(&rx, "lastIndex", Value::Num(0.0))?;
    }
    let result = regexp_exec(vm, &rx, &s)?;
    let current = vm.get_str(&rx, "lastIndex")?;
    if !same_value(&current, &previous) {
        vm.put(&rx, "lastIndex", previous)?;
    }
    match result.view() {
        View::Obj(r) => vm.get_str(&r, "index"),
        _ => Ok(Value::Num(-1.0)),
    }
}

fn symbol_split(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let rx = receiver(vm, this)?;
    let s = vm.to_string(&arg(args, 0))?;
    if let Some(c) = pristine(vm, &rx) {
        let lim = match arg(args, 1).view() {
            View::Undefined => Some(u32::MAX),
            View::Num(_) => Some(vm.to_uint32(&arg(args, 1))?),
            _ => None,
        };
        if let Some(lim) = lim {
            return fast_split(vm, &s, &c, lim);
        }
    }
    let default = vm.intr_ctor("RegExp");
    let c = species_constructor(vm, &rx, &default)?;
    let flags = flags_of(vm, &rx)?;
    let unicode = flags.contains('u') || flags.contains('v');
    let new_flags = if flags.contains('y') { flags } else { format!("{flags}y") };
    let splitter = vm.construct(&c, &[this.clone(), Value::str(&new_flags)], None)?;
    let View::Obj(splitter) = splitter.view() else {
        return vm.type_error("species constructor did not return an object");
    };
    let lim = match arg(args, 1).view() {
        View::Undefined => u32::MAX,
        v => vm.to_uint32(&v.to_value())?,
    };
    let mut parts = crate::gc::root::Rooted::new(Vec::<Value>::new());
    if lim == 0 {
        return Ok(Value::Obj(vm.new_array(parts.into_inner())));
    }
    let size = s.len();
    if size == 0 {
        if regexp_exec(vm, &splitter, &s)?.is_null() {
            parts.push(Value::Str(s));
        }
        return Ok(Value::Obj(vm.new_array(parts.into_inner())));
    }
    let (mut p, mut q) = (0usize, 0usize);
    while q < size {
        vm.put(&splitter, "lastIndex", Value::Num(q as f64))?;
        let z = regexp_exec(vm, &splitter, &s)?;
        let View::Obj(zo) = (&z).view() else {
            q = advance_index(&s, q as f64, unicode) as usize;
            continue;
        };
        let e = (last_index_of(vm, &splitter)? as usize).min(size);
        if e == p {
            q = advance_index(&s, q as f64, unicode) as usize;
            continue;
        }
        parts.push(Value::Str(s.slice(p, q)));
        if parts.len() as u32 == lim {
            return Ok(Value::Obj(vm.new_array(parts.into_inner())));
        }
        p = e;
        let len_v = vm.get_str(zo, "length")?;
        let captures = (vm.to_length(&len_v)? as usize).saturating_sub(1);
        for i in 1..=captures {
            parts.push(vm.get(zo, &PropKey::Index(i as u32))?);
            if parts.len() as u32 == lim {
                return Ok(Value::Obj(vm.new_array(parts.into_inner())));
            }
        }
        q = p;
    }
    parts.push(Value::Str(s.slice(p, size)));
    Ok(Value::Obj(vm.new_array(parts.into_inner())))
}

fn fast_match(vm: &mut Vm, rx: &Obj, s: &JsStr, c: &Compiled) -> JsResult<Value> {
    set_last_index(vm, rx, 0.0)?;
    let units = s.repr();
    let unicode = c.flags.is_unicode();
    let n = c.program.group_count * 2;
    let mut caps = take_caps();
    caps.clear();
    caps.resize(n, UNSET);
    let mut last = vec![UNSET; n];
    let mut matches = Vec::new();
    c.program.exec_each_repr(units, 0, c.flags.sticky, &mut caps, |m| {
        matches.push(Value::Str(s.slice(m[0], m[1])));
        last.copy_from_slice(m);
        let mut li = m[1];
        if m[0] == m[1] {
            li = advance_index(s, li as f64, unicode) as usize;
        }
        Some(if unicode { unicode_start_r(units, li) } else { li })
    });
    recycle_caps(caps);
    set_last_index(vm, rx, 0.0)?;
    if matches.is_empty() {
        return Ok(Value::Null);
    }
    legacy::record(vm, rx, s, &last);
    Ok(Value::Obj(vm.new_array(matches)))
}

fn fast_replace(vm: &mut Vm, rx: &Obj, s: &JsStr, c: &Compiled, replace: &Value, template: &JsStr) -> JsResult<Value> {
    let units = s.repr();
    let len = units.len();
    let global = c.flags.global;
    let sticky = c.flags.sticky;
    let unicode = c.flags.is_unicode();
    let use_last = global || sticky;
    let mut li = 0usize;
    if global {
        set_last_index(vm, rx, 0.0)?;
    } else if sticky {
        let v = vm.get(rx, &last_index_key())?;
        let n = vm.to_length(&v)?;
        if n > len as f64 {
            set_last_index(vm, rx, 0.0)?;
            return Ok(Value::Str(s.clone()));
        }
        li = n as usize;
    }
    let stride = c.program.group_count * 2;
    let mut found: Vec<usize> = Vec::new();
    let mut caps = take_caps();
    caps.clear();
    caps.resize(stride, UNSET);
    let start = if use_last && unicode { unicode_start_r(units, li) } else { li };
    c.program.exec_each_repr(units, start, sticky, &mut caps, |m| {
        found.extend_from_slice(m);
        if !global {
            return None;
        }
        let mut next = m[1];
        if m[0] == m[1] {
            next = advance_index(s, next as f64, unicode) as usize;
        }
        Some(if unicode { unicode_start_r(units, next) } else { next })
    });
    recycle_caps(caps);
    if use_last {
        let end = if global { 0 } else { found.get(1).copied().unwrap_or(0) };
        set_last_index(vm, rx, end as f64)?;
    }
    if found.is_empty() {
        return Ok(Value::Str(s.clone()));
    }
    legacy::record(vm, rx, s, &found[found.len() - stride..]);
    let functional = replace.is_callable();
    let dollar = template.repr().iter().any(|u| u == b'$' as u16);
    let tpl = if dollar && !functional { Some(template.units()) } else { None };
    let mut out = StrBuf::with_capacity(len);
    let mut next = 0usize;
    for m in found.chunks(stride) {
        let (position, end) = (m[0], m[1]);
        if functional {
            let mut args = Vec::with_capacity(stride / 2 + 3);
            args.push(Value::Str(s.slice(position, end)));
            args.extend(captures_of(s, m));
            args.push(Value::Num(position as f64));
            args.push(Value::Str(s.clone()));
            let groups = groups_value(vm, c, s, m);
            if !groups.is_undefined() {
                args.push(groups);
            }
            let r = vm.call(replace, &Value::Undefined, &args)?;
            let r = vm.to_string(&r)?;
            if position >= next {
                out.push_repr(units.sub(next, position));
                out.push_str(&r);
            }
        } else if position >= next {
            out.push_repr(units.sub(next, position));
            if let (Some(t), true) = (&tpl, c.program.names.is_empty()) {
                expand_plain(&mut out, t, units, m);
            } else if let Some(t) = &tpl {
                let captures = captures_of(s, m);
                let groups = groups_value(vm, c, s, m);
                let named = if groups.is_undefined() { groups } else { Value::Obj(vm.to_object(&groups)?) };
                let matched: Vec<u16> = units.sub(position, end).iter().collect();
                let r = get_substitution(vm, &matched, units, position, &captures, &named, t)?;
                out.push_units(&r);
            } else {
                out.push_str(template);
            }
        }
        if out.len() > crate::builtins::string::MAX_STRING_LENGTH {
            return vm.range_error("Invalid string length");
        }
        if position >= next {
            next = end;
        }
    }
    if next < len {
        out.push_repr(units.sub(next, len));
    }
    Ok(Value::Str(out.finish()))
}

fn expand_plain(out: &mut StrBuf, t: &[u16], subject: crate::string::Repr<'_>, m: &[usize]) {
    let ncap = m.len() / 2 - 1;
    let (position, end) = (m[0], m[1]);
    let digit = |u: u16| (b'0' as u16..=b'9' as u16).contains(&u);
    let mut i = 0;
    let mut lit = 0;
    while i < t.len() {
        if t[i] != b'$' as u16 || i + 1 >= t.len() {
            i += 1;
            continue;
        }
        let n = t[i + 1];
        let (consumed, group) = if n == b'$' as u16 {
            out.push_units(&t[lit..i + 1]);
            lit = i + 2;
            i += 2;
            continue;
        } else if n == b'&' as u16 {
            (2, Some(0))
        } else if n == b'`' as u16 {
            out.push_units(&t[lit..i]);
            out.push_repr(subject.sub(0, position.min(subject.len())));
            i += 2;
            lit = i;
            continue;
        } else if n == b'\'' as u16 {
            out.push_units(&t[lit..i]);
            out.push_repr(subject.sub(end.min(subject.len()), subject.len()));
            i += 2;
            lit = i;
            continue;
        } else if digit(n) {
            let d1 = (n - b'0' as u16) as usize;
            let two = t.get(i + 2).filter(|d| digit(**d)).map(|d| d1 * 10 + (*d - b'0' as u16) as usize);
            let (index, consumed) = match two {
                Some(v) if v >= 1 && v <= ncap => (v, 3),
                _ => (d1, 2),
            };
            if index >= 1 && index <= ncap {
                (consumed, Some(index))
            } else {
                (1, None)
            }
        } else {
            (1, None)
        };
        let Some(g) = group else {
            i += consumed;
            continue;
        };
        out.push_units(&t[lit..i]);
        let (a, b) = (m[2 * g], m[2 * g + 1]);
        if a != UNSET && b != UNSET {
            out.push_repr(subject.sub(a, b));
        }
        i += consumed;
        lit = i;
    }
    out.push_units(&t[lit..]);
}

fn fast_split(vm: &mut Vm, s: &JsStr, c: &Compiled, lim: u32) -> JsResult<Value> {
    let mut parts: Vec<Value> = Vec::new();
    if lim == 0 {
        return Ok(Value::Obj(vm.new_array(parts)));
    }
    let units = s.repr();
    let size = units.len();
    let unicode = c.flags.is_unicode();
    let n = c.program.group_count * 2;
    let mut caps = take_caps();
    caps.clear();
    caps.resize(n, UNSET);
    if size == 0 {
        if c.program.exec_repr_in(units, 0, true, &mut caps) {
            legacy::record_enabled(vm, s, &caps);
        } else {
            parts.push(Value::Str(s.clone()));
        }
        recycle_caps(caps);
        return Ok(Value::Obj(vm.new_array(parts)));
    }
    let mut last = vec![UNSET; n];
    let mut have_last = false;
    let mut p = 0usize;
    c.program.exec_each_repr(units, 0, false, &mut caps, |m| {
        if m[0] >= size {
            return None;
        }
        let q = m[0];
        let e = m[1].min(size);
        last.copy_from_slice(m);
        have_last = true;
        if e == p {
            let nq = advance_index(s, q as f64, unicode) as usize;
            return (nq < size).then_some(nq);
        }
        parts.push(Value::Str(s.slice(p, q)));
        if parts.len() as u32 == lim {
            return None;
        }
        p = e;
        for g in 1..m.len() / 2 {
            let (a, b) = (m[2 * g], m[2 * g + 1]);
            parts.push(if a == UNSET || b == UNSET { Value::Undefined } else { Value::Str(s.slice(a, b)) });
            if parts.len() as u32 == lim {
                return None;
            }
        }
        (p < size).then_some(p)
    });
    recycle_caps(caps);
    if have_last {
        legacy::record_enabled(vm, s, &last);
    }
    if (parts.len() as u32) < lim {
        parts.push(Value::Str(s.slice(p, size)));
    }
    Ok(Value::Obj(vm.new_array(parts)))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    let it_proto = define_iterator_proto(vm, "RegExpStringIterator.prototype", "RegExp String Iterator", match_iter_next);
    if let Some(crate::property::Slot::Data(v)) = it_proto.get_own(&PropKey::name("next")).map(|p| p.into_slot()) {
        if let View::Obj(f) = v.view() {
            MATCH_NEXT.with(|c| c.set(Some(*f)));
        }
    }
    let methods: [(&str, PropKey, u32, fn(&mut Vm, &Value, &[Value]) -> JsResult<Value>); 5] = [
        ("[Symbol.match]", PropKey::Sym(vm.sym.match_.clone()), 1, symbol_match),
        ("[Symbol.matchAll]", PropKey::Sym(vm.sym.match_all.clone()), 1, symbol_match_all),
        ("[Symbol.replace]", PropKey::Sym(vm.sym.replace.clone()), 2, symbol_replace),
        ("[Symbol.search]", PropKey::Sym(vm.sym.search.clone()), 1, symbol_search),
        ("[Symbol.split]", PropKey::Sym(vm.sym.split.clone()), 2, symbol_split),
    ];
    for (name, key, length, f) in methods {
        let func = vm.native_fn(name, length, move |vm, this, args, _| f(vm, this, args));
        proto.borrow_mut().props.insert(key, Prop::data(Value::Obj(func), HIDDEN));
    }
}

impl Trace for MatchIter {
    fn trace(&self, t: &mut dyn Tracer) {
        self.matcher.trace(t);
        self.input.trace(t);
    }
}

crate::host_traced!(MatchIter);
