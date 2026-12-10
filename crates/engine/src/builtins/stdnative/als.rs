use super::*;
use std::cell::Cell;

thread_local! {
    static ANY_DISABLED: Cell<bool> = const { Cell::new(false) };
}

fn disabled(vm: &mut Vm, this: &Value) -> JsResult<bool> {
    if !ANY_DISABLED.with(|c| c.get()) {
        return Ok(false);
    }
    match this.as_object() {
        Some(o) => Ok(vm.get_str(o, "_disabled")?.to_boolean()),
        None => Ok(false),
    }
}

pub fn plain(name: &str) -> Option<(Native, u32, &'static str)> {
    Some(match name {
        "als.run" => (run, 2, "run"),
        "als.exit" => (exit, 1, "exit"),
        "als.get" => (get, 0, "getStore"),
        "als.enter" => (enter, 1, "enterWith"),
        "als.disable" => (disable, 0, "disable"),
        _ => return None,
    })
}

fn pairs(ctx: &Value) -> Vec<Value> {
    let Some(o) = ctx.as_object() else { return Vec::new() };
    let d = unsafe { &*o.0.data.as_ptr() };
    let e = d.props.elems();
    (0..e.len()).map(|i| e.get(i).unwrap_or(Value::Undefined)).collect()
}

fn same(a: &Value, b: &Value) -> bool {
    match (a.as_object(), b.as_object()) {
        (Some(x), Some(y)) => x.ptr_eq(y),
        _ => false,
    }
}

fn without(ctx: &Value, key: &Value) -> Vec<Value> {
    let mut v = pairs(ctx);
    let mut i = 0;
    while i + 1 < v.len() {
        if same(&v[i], key) {
            v.drain(i..i + 2);
        } else {
            i += 2;
        }
    }
    v
}

fn with(vm: &mut Vm, key: &Value, store: Value) -> Value {
    let mut v = without(&vm.async_ctx, key);
    v.push(key.clone());
    v.push(store);
    Value::Obj(vm.new_array(v))
}

fn enable(vm: &mut Vm, this: &Value) -> JsResult<()> {
    if !disabled(vm, this)? {
        return Ok(());
    }
    if let Some(o) = this.as_object() {
        vm.set(o, &crate::property::PropKey::name("_disabled"), Value::Bool(false), this)?;
    }
    Ok(())
}

fn not_callable(vm: &mut Vm, f: &Value) -> JsResult<Value> {
    let (shown, kind) = match f.view() {
        View::Undefined | View::Empty => ("undefined".to_string(), "undefined"),
        View::Null => ("null".to_string(), "null"),
        View::Bool(b) => (b.to_string(), "a boolean"),
        View::Num(n) => (crate::convert::number_to_jsstr(*n).to_rust(), "a number"),
        View::BigInt(b) => (b.to_string(), "a bigint"),
        View::Str(s) => (s.to_rust(), "a string"),
        View::Sym(_) => ("Symbol()".to_string(), "a symbol"),
        View::Obj(o) => {
            let ctor = vm.get_str(o, "constructor").unwrap_or(Value::Undefined);
            let name = match ctor.as_object() {
                Some(c) => vm.get_str(c, "name").ok().and_then(|n| n.as_str().map(|s| s.to_rust())).unwrap_or_else(|| "Object".into()),
                None => "Object".into(),
            };
            (format!("#<{name}>"), "an object")
        }
    };
    let msg = format!("Function.prototype.apply was called on {shown}, which is {kind} and not a function");
    throw_code(vm, ErrorKind::Type, "", &msg)
}

fn call_in(vm: &mut Vm, next: Value, f: &Value, args: &[Value]) -> JsResult<Value> {
    if !f.is_callable() {
        return not_callable(vm, f);
    }
    let prev = std::mem::replace(&mut vm.async_ctx, next);
    let r = vm.call(f, &Value::Null, args);
    vm.async_ctx = prev;
    r
}

fn run(vm: &mut Vm, this: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let store = args.first().cloned().unwrap_or(Value::Undefined);
    let f = args.get(1).cloned().unwrap_or(Value::Undefined);
    enable(vm, this)?;
    let next = with(vm, this, store);
    call_in(vm, next, &f, args.get(2..).unwrap_or(&[]))
}

fn exit(vm: &mut Vm, this: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let f = args.first().cloned().unwrap_or(Value::Undefined);
    let rest = without(&vm.async_ctx, this);
    let next = Value::Obj(vm.new_array(rest));
    call_in(vm, next, &f, args.get(1..).unwrap_or(&[]))
}

fn get(vm: &mut Vm, this: &Value, _: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    if disabled(vm, this)? {
        return Ok(Value::Undefined);
    }
    if let Some(o) = vm.async_ctx.as_object() {
        let d = unsafe { &*o.0.data.as_ptr() };
        let e = d.props.elems();
        let mut i = 0;
        while i + 1 < e.len() {
            if e.get(i).is_some_and(|k| same(&k, this)) {
                return Ok(e.get(i + 1).unwrap_or(Value::Undefined));
            }
            i += 2;
        }
    }
    match this.as_object() {
        Some(o) => vm.get_str(o, "_default"),
        None => Ok(Value::Undefined),
    }
}

fn enter(vm: &mut Vm, this: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let store = args.first().cloned().unwrap_or(Value::Undefined);
    enable(vm, this)?;
    vm.async_ctx = with(vm, this, store);
    Ok(Value::Undefined)
}

fn disable(vm: &mut Vm, this: &Value, _: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    ANY_DISABLED.with(|c| c.set(true));
    if let Some(o) = this.as_object() {
        if !vm.get_str(o, "_disabled")?.to_boolean() {
            vm.set(o, &crate::property::PropKey::name("_disabled"), Value::Bool(true), this)?;
            let rest = without(&vm.async_ctx, this);
            vm.async_ctx = Value::Obj(vm.new_array(rest));
        }
    }
    Ok(Value::Undefined)
}
