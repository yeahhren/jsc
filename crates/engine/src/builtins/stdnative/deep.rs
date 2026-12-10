use super::*;
use crate::convert::same_value;
use crate::property::{PropKey, PropRef, SlotRef};

pub fn plain(name: &str) -> Option<(Native, u32, &'static str)> {
    Some(match name {
        "deep.strict" => (strict, 2, "isDeepStrictEqual"),
        _ => return None,
    })
}

enum Kind {
    Plain,
    Array,
}

struct Ctx {
    stack: Vec<(Obj, Obj)>,
    error_proto: Option<Obj>,
    tag: PropKey,
}

fn chain_ok(c: &Ctx, o: &Obj) -> Option<Kind> {
    let d = o.borrow();
    let kind = match d.class {
        Class::Ordinary => Kind::Plain,
        Class::Array => Kind::Array,
        _ => return None,
    };
    if d.props.get(&c.tag).is_some() {
        return None;
    }
    let mut cur = d.proto.clone();
    drop(d);
    let mut n = 0;
    while let Some(p) = cur {
        if p.is_proxy() || c.error_proto.as_ref().is_some_and(|e| e.ptr_eq(&p)) {
            return None;
        }
        let pd = p.borrow();
        if pd.props.get(&c.tag).is_some() {
            return None;
        }
        cur = pd.proto.clone();
        n += 1;
        if n > 64 {
            return None;
        }
    }
    Some(kind)
}

fn own_entries(o: &Obj, symbols: bool) -> Option<Vec<(PropKey, Value)>> {
    let d = o.borrow();
    if d.props.is_sparse() {
        return None;
    }
    let mut out = Vec::new();
    let e = d.props.elems();
    for i in 0..e.len() {
        if let Some(v) = e.get(i) {
            out.push((PropKey::Index(i as u32), v));
        }
    }
    let mut syms = Vec::new();
    for k in d.props.named_keys() {
        let Some(PropRef::Stored(p)) = d.props.get(k) else { return None };
        let v = match p.slot() {
            SlotRef::Data(v) => v.clone(),
            SlotRef::Accessor(_) => return None,
        };
        if !p.enumerable() {
            continue;
        }
        match k {
            PropKey::Sym(_) => {
                if symbols {
                    syms.push((k.clone(), v));
                }
            }
            PropKey::Index(_) => return None,
            PropKey::Str(_) => out.push((k.clone(), v)),
        }
    }
    if symbols {
        return Some(syms);
    }
    Some(out)
}

fn eq(vm: &mut Vm, c: &mut Ctx, a: &Value, b: &Value) -> Option<bool> {
    if same_value(a, b) {
        return Some(true);
    }
    let (Some(oa), Some(ob)) = (a.as_object(), b.as_object()) else { return Some(false) };
    if a.is_callable() || b.is_callable() {
        return Some(false);
    }
    let (oa, ob) = (oa.clone(), ob.clone());
    if oa.is_proxy() || ob.is_proxy() {
        return None;
    }
    let pa = oa.borrow().proto.clone();
    let pb = ob.borrow().proto.clone();
    match (&pa, &pb) {
        (Some(x), Some(y)) if x.ptr_eq(y) => {}
        (None, None) => {}
        _ => return Some(false),
    }
    let ka = chain_ok(c, &oa)?;
    let kb = chain_ok(c, &ob)?;
    if matches!(ka, Kind::Array) != matches!(kb, Kind::Array) {
        return Some(false);
    }
    if let Some((_, sb)) = c.stack.iter().find(|(sa, _)| sa.ptr_eq(&oa)) {
        if sb.ptr_eq(&ob) {
            return Some(true);
        }
    }
    let ea = own_entries(&oa, false)?;
    let eb = own_entries(&ob, false)?;
    if ea.len() != eb.len() {
        return Some(false);
    }
    let sa = own_entries(&oa, true)?;
    let sb = own_entries(&ob, true)?;
    c.stack.push((oa.clone(), ob.clone()));
    let r = (|| {
        let lookup = |list: &[(PropKey, Value)], i: usize, k: &PropKey| -> Option<Value> {
            if let Some((kk, v)) = list.get(i) {
                if kk == k {
                    return Some(v.clone());
                }
            }
            list.iter().find(|(kk, _)| kk == k).map(|(_, v)| v.clone())
        };
        for (i, (k, va)) in ea.iter().enumerate() {
            let Some(vb) = lookup(&eb, i, k) else { return Some(false) };
            if !eq(vm, c, va, &vb)? {
                return Some(false);
            }
        }
        if sa.len() != sb.len() {
            return Some(false);
        }
        for (i, (k, va)) in sa.iter().enumerate() {
            let vb = lookup(&sb, i, k).unwrap_or(Value::Undefined);
            if !eq(vm, c, va, &vb)? {
                return Some(false);
            }
        }
        Some(true)
    })();
    c.stack.pop();
    r
}

fn strict(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let a = args.first().cloned().unwrap_or(Value::Undefined);
    let b = args.get(1).cloned().unwrap_or(Value::Undefined);
    let mut c = Ctx {
        stack: Vec::new(),
        error_proto: vm.intr.error_protos.get(&(ErrorKind::Error as u8)).cloned(),
        tag: PropKey::Sym(vm.sym.to_string_tag.clone()),
    };
    Ok(match eq(vm, &mut c, &a, &b) {
        Some(r) => Value::Bool(r),
        None => Value::Undefined,
    })
}
