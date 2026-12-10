use crate::value::View;
use crate::interp::{CallKind, Delegate, DelegateInput, Flow, Frame, Resume};
use crate::iter::IterRecord;
use crate::object::ClosureKind;
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn start(vm: &mut Vm, f: &mut Frame, is_async: bool) -> JsResult<()> {
    let iterable = f.pop();
    let rec = if is_async { crate::asyncfn::get_async_iterator(vm, &iterable)? } else { vm.get_iterator(&iterable)? };
    f.push(rec.iter);
    f.push(rec.next);
    Ok(())
}

fn forward(vm: &mut Vm, f: &mut Frame, mode: Resume) -> JsResult<(CallKind, Value)> {
    let n = f.stack.len();
    let iter = f.stack[n - 2].clone();
    let next = f.stack[n - 1].clone();
    match mode {
        Resume::Next(v) => Ok((CallKind::Next, vm.call(&next, &iter, &[v])?)),
        Resume::Throw(e) => match vm.get_method(&iter, &PropKey::name("throw"))? {
            Some(m) => Ok((CallKind::Throw, vm.call(&m, &iter, &[e])?)),
            None => {
                f.pop();
                f.pop();
                vm.iterator_close(&iter)?;
                vm.type_error("The iterator does not provide a 'throw' method")
            }
        },
        Resume::Return(v) => match vm.get_method(&iter, &PropKey::name("return"))? {
            Some(m) => Ok((CallKind::Return, vm.call(&m, &iter, &[v])?)),
            None => {
                f.pop();
                f.pop();
                f.retval = v;
                Err(Value::Empty)
            }
        },
    }
}

#[no_mangle]
pub unsafe extern "C" fn ov_f_forawait_result(vm: *mut Vm, base: *mut Value, exc: *mut Value) -> u32 {
    let vm = &mut *vm;
    let result = std::mem::replace(&mut *base.add(2), Value::Undefined);
    let r = match (&result).view() {
        View::Obj(ro) => match vm.get_str(ro, "done") {
            Ok(d) if d.to_boolean() => Ok(None),
            Ok(_) => vm.get_str(ro, "value").map(Some),
            Err(e) => Err(e),
        },
        _ => vm.type_error("Iterator result is not an object"),
    };
    match r {
        Ok(Some(v)) => {
            *base.add(2) = v;
            0
        }
        Ok(None) => {
            *base = Value::Undefined;
            *base.add(1) = Value::Undefined;
            2
        }
        Err(e) => {
            std::ptr::write(exc, e);
            1
        }
    }
}

pub enum Delegated {
    Done(Value),
    Return(Value),
    Yield(Value),
}

pub fn step_native(vm: &mut Vm, iter_slot: &mut Value, next_slot: &mut Value, mode: Resume) -> JsResult<Delegated> {
    let iter = iter_slot.clone();
    let (kind, result) = match mode {
        Resume::Next(v) => {
            let next = next_slot.clone();
            (CallKind::Next, vm.call(&next, &iter, &[v])?)
        }
        Resume::Throw(e) => match vm.get_method(&iter, &PropKey::name("throw"))? {
            Some(m) => (CallKind::Throw, vm.call(&m, &iter, &[e])?),
            None => {
                *iter_slot = Value::Undefined;
                *next_slot = Value::Undefined;
                vm.iterator_close(&iter)?;
                return vm.type_error("The iterator does not provide a 'throw' method");
            }
        },
        Resume::Return(v) => match vm.get_method(&iter, &PropKey::name("return"))? {
            Some(m) => (CallKind::Return, vm.call(&m, &iter, &[v])?),
            None => {
                *iter_slot = Value::Undefined;
                *next_slot = Value::Undefined;
                return Ok(Delegated::Return(v));
            }
        },
    };
    let View::Obj(ro) = (&result).view() else {
        return vm.type_error("Iterator result is not an object");
    };
    if vm.get_str(ro, "done")?.to_boolean() {
        let value = vm.get_str(ro, "value")?;
        *iter_slot = Value::Undefined;
        *next_slot = Value::Undefined;
        return Ok(if kind == CallKind::Return { Delegated::Return(value) } else { Delegated::Done(value) });
    }
    Ok(Delegated::Yield(result))
}

pub fn yield_delegate(vm: &mut Vm, f: &mut Frame) -> JsResult<Flow> {
    let is_async = f.code.kind == ClosureKind::AsyncGenerator;
    let input = match std::mem::replace(&mut f.delegate, Delegate::Idle) {
        Delegate::Input(i) => i,
        _ => {
            start(vm, f, is_async)?;
            DelegateInput::Incoming(Resume::Next(Value::Undefined))
        }
    };
    let (kind, result) = match input {
        DelegateInput::Settled(kind, v) => (kind, v),
        DelegateInput::Incoming(mode) => {
            let (kind, r) = forward(vm, f, mode)?;
            if is_async {
                f.delegate = Delegate::Awaiting(kind);
                f.pc -= 1;
                return Ok(Flow::Await(r));
            }
            (kind, r)
        }
    };
    let View::Obj(ro) = (&result).view() else {
        return vm.type_error("Iterator result is not an object");
    };
    if vm.get_str(ro, "done")?.to_boolean() {
        let value = vm.get_str(ro, "value")?;
        f.pop();
        f.pop();
        if kind == CallKind::Return {
            f.retval = value;
            return Err(Value::Empty);
        }
        f.push(value);
        return Ok(Flow::Next);
    }
    let yielded = if is_async { Some(vm.get_str(ro, "value")?) } else { None };
    f.delegate = Delegate::Yielded;
    f.pc -= 1;
    match yielded {
        Some(v) => Ok(Flow::Yield(v)),
        None => Ok(Flow::YieldResult(result)),
    }
}

pub fn for_await_next(vm: &mut Vm, f: &mut Frame) -> JsResult<()> {
    let n = f.stack.len();
    let rec = IterRecord { iter: f.stack[n - 2].clone(), next: f.stack[n - 1].clone() };
    let r = vm.call(&rec.next, &rec.iter, &[])?;
    f.push(r);
    Ok(())
}

pub fn for_await_result(vm: &mut Vm, f: &mut Frame, target: u32) -> JsResult<()> {
    let result = f.pop();
    let View::Obj(ro) = (&result).view() else {
        return vm.type_error("Iterator result is not an object");
    };
    if vm.get_str(ro, "done")?.to_boolean() {
        f.pop();
        f.pop();
        f.pc = target as usize;
        return Ok(());
    }
    let v = vm.get_str(ro, "value")?;
    f.push(v);
    Ok(())
}
