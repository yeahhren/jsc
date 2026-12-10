use crate::fast::FastCtx;
use crate::object::{Class, FuncKind, Obj};
use crate::property::PropKey;
use crate::value::{JsResult, Value, View};
use crate::vm::Vm;

pub const INTR_APPLY: u8 = 220;

unsafe fn take(p: *mut Value) -> Value {
    std::mem::replace(&mut *p, Value::Undefined)
}

unsafe fn done(r: JsResult<Value>, dst: *mut Value, exc: *mut Value) -> u32 {
    match r {
        Ok(v) => {
            std::ptr::write(dst, v);
            0
        }
        Err(e) => {
            std::ptr::write(exc, e);
            1
        }
    }
}

unsafe fn frame<'a>(args: *const Value, argc: u32, from: u32) -> &'a [Value] {
    if argc <= from {
        &[]
    } else {
        std::slice::from_raw_parts(args.add(from as usize), (argc - from) as usize)
    }
}

fn own_data(o: &Obj, key: &PropKey) -> Option<Value> {
    let d = o.borrow();
    let i = d.props.find_named(key)?;
    d.props.val_at(i)?.val().cloned()
}

fn same(v: Option<Value>, o: Option<&Obj>) -> bool {
    match (v, o) {
        (Some(v), Some(o)) => matches!(v.view(), View::Obj(x) if x.ptr_eq(o)),
        _ => false,
    }
}

fn spread_intact(vm: &Vm, rest: bool) -> bool {
    let values = vm.intr.protos.get("Array.prototype.values");
    let next = vm.intr.protos.get("ArrayIterator.next");
    let Some(aip) = vm.intr.protos.get("ArrayIterator.prototype") else { return false };
    let iter_ok = !rest || same(own_data(&vm.intr.array_proto, &PropKey::Sym(vm.sym.iterator.clone())), values);
    iter_ok && values.is_some() && same(own_data(aip, &PropKey::name("next")), next)
}

unsafe fn materialize(vm: &mut Vm, ctx: *const FastCtx, list: &[Value], rest: bool) -> Value {
    if rest {
        return Value::Obj(vm.new_array(list.to_vec()));
    }
    let c = &*(*ctx).code;
    Value::Obj(vm.create_arguments(list, Some((*(*ctx).func).clone()), c.strict || !c.simple_params))
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_call_frame(vm: *mut Vm, ctx: *const FastCtx, base: *mut Value, args: *const Value, argc: u32, from: u32, rest: u32, exc: *mut Value) -> u32 {
    let vm = &mut *vm;
    let func = take(base);
    let this = take(base.add(1));
    drop(take(base.add(2)));
    let list = frame(args, argc, from);
    let rest = rest != 0;
    let r = (|| {
        let owned;
        let vals: &[Value] = if spread_intact(vm, rest) {
            list
        } else {
            let src = materialize(vm, ctx, list, rest);
            owned = vm.iterate_to_vec(&src)?;
            &owned
        };
        if !func.is_callable() {
            return vm.type_error(&format!("{} is not a function", crate::exec::describe(&func)));
        }
        vm.call(&func, &this, vals)
    })();
    done(r, base, exc)
}

fn intr_apply(vm: &Vm, f: &Value) -> bool {
    let View::Obj(o) = f.view() else { return false };
    let d = o.borrow();
    match &d.class {
        Class::Function(k) => matches!(&**k, FuncKind::Native(n) if n.intr.get() == INTR_APPLY && n.realm == vm.realm),
        _ => false,
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_apply_frame(vm: *mut Vm, ctx: *const FastCtx, base: *mut Value, args: *const Value, argc: u32, exc: *mut Value) -> u32 {
    let vm = &mut *vm;
    let apply = take(base);
    let f = take(base.add(1));
    let t = take(base.add(2));
    drop(take(base.add(3)));
    let list = frame(args, argc, 0);
    let r = if intr_apply(vm, &apply) && vm.depth < vm.max_depth {
        vm.depth += 1;
        let r = match f.view() {
            View::Obj(o) if o.is_callable() => vm.call_obj(o, &t, list),
            _ => vm.type_error("Function.prototype method called on incompatible receiver"),
        };
        vm.depth -= 1;
        r
    } else {
        let a = materialize(vm, ctx, list, false);
        if apply.is_callable() {
            vm.call(&apply, &f, &[t, a])
        } else {
            vm.type_error(&format!("{} is not a function", crate::exec::describe(&apply)))
        }
    };
    done(r, base, exc)
}

pub fn symbols() -> Vec<(&'static str, usize)> {
    vec![
        ("ov_f_call_frame", ov_f_call_frame as *const () as usize),
        ("ov_f_apply_frame", ov_f_apply_frame as *const () as usize),
    ]
}
