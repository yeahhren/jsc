use super::support::{direct, require_callable, this_object};
use crate::iter::IterRecord;
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn prepare(vm: &mut Vm, this: &Value, f: &Value, what: &str) -> JsResult<(Obj, IterRecord)> {
    let o = this_object(vm, this)?;
    require_callable::<()>(vm, &o, f, what)?;
    let rec = direct(vm, &o)?;
    Ok((o, rec))
}

fn call_closing(vm: &mut Vm, rec: &IterRecord, f: &Value, args: &[Value]) -> JsResult<Value> {
    match vm.call(f, &Value::Undefined, args) {
        Ok(v) => Ok(v),
        Err(e) => {
            vm.iterator_close_silent(&rec.iter);
            Err(e)
        }
    }
}

fn for_each(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let f = arg(args, 0);
    let (_, rec) = prepare(vm, this, &f, "callback")?;
    let mut i = 0.0;
    while let Some(v) = vm.iterator_step(&rec)? {
        call_closing(vm, &rec, &f, &[v, Value::Num(i)])?;
        i += 1.0;
    }
    Ok(Value::Undefined)
}

fn search(vm: &mut Vm, this: &Value, args: &[Value], mode: u8) -> JsResult<Value> {
    let f = arg(args, 0);
    let (_, rec) = prepare(vm, this, &f, "predicate")?;
    let mut i = 0.0;
    while let Some(v) = vm.iterator_step(&rec)? {
        let r = call_closing(vm, &rec, &f, &[v.clone(), Value::Num(i)])?.to_boolean();
        i += 1.0;
        match (mode, r) {
            (0, true) => {
                vm.iterator_close(&rec.iter)?;
                return Ok(Value::Bool(true));
            }
            (1, false) => {
                vm.iterator_close(&rec.iter)?;
                return Ok(Value::Bool(false));
            }
            (2, true) => {
                vm.iterator_close(&rec.iter)?;
                return Ok(v);
            }
            _ => {}
        }
    }
    Ok(match mode {
        0 => Value::Bool(false),
        1 => Value::Bool(true),
        _ => Value::Undefined,
    })
}

fn reduce(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let f = arg(args, 0);
    let (_, rec) = prepare(vm, this, &f, "reducer")?;
    let (mut acc, mut i) = if args.len() >= 2 {
        (args[1].clone(), 0.0)
    } else {
        match vm.iterator_step(&rec)? {
            Some(v) => (v, 1.0),
            None => return vm.type_error("Reduce of empty iterator with no initial value"),
        }
    };
    while let Some(v) = vm.iterator_step(&rec)? {
        acc = call_closing(vm, &rec, &f, &[acc, v, Value::Num(i)])?;
        i += 1.0;
    }
    Ok(acc)
}

fn to_array(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let o = this_object(vm, this)?;
    let rec = direct(vm, &o)?;
    let mut items = crate::gc::root::Rooted::new(Vec::new());
    while let Some(v) = vm.iterator_step(&rec)? {
        items.push(v);
    }
    Ok(Value::Obj(vm.new_array(items.into_inner())))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    gate!("Iterator_prototype__reduce", vm, proto, vm.def_fn(proto, "reduce", 1, |vm, this, args, _| reduce(vm, this, args)));
    gate!("Iterator_prototype__toArray", vm, proto, vm.def_fn(proto, "toArray", 0, |vm, this, _, _| to_array(vm, this)));
    gate!("Iterator_prototype__forEach", vm, proto, vm.def_fn(proto, "forEach", 1, |vm, this, args, _| for_each(vm, this, args)));
    gate!("Iterator_prototype__some", vm, proto, vm.def_fn(proto, "some", 1, |vm, this, args, _| search(vm, this, args, 0)));
    gate!("Iterator_prototype__every", vm, proto, vm.def_fn(proto, "every", 1, |vm, this, args, _| search(vm, this, args, 1)));
    gate!("Iterator_prototype__find", vm, proto, vm.def_fn(proto, "find", 1, |vm, this, args, _| search(vm, this, args, 2)));
}
