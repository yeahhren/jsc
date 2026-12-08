use crate::interp::{resume, run, Flow, Frame, Resume};
use crate::iter::IterRecord;
use crate::object::Obj;
use crate::gc::capture::{handler, job};
use crate::promise::{Handler, NativeHandler};
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::cell::RefCell;
use std::rc::Rc;

type FrameCell = Rc<RefCell<Option<Frame>>>;

pub fn await_value(vm: &mut Vm, v: Value, on_ok: NativeHandler, on_err: NativeHandler) {
    let promise = match vm.intrinsic_promise_ctor() {
        Some(ctor) => vm.promise_resolve(&ctor, v),
        None => {
            let p = vm.new_promise();
            vm.resolve_promise(&p, v);
            Ok(Value::Obj(p))
        }
    };
    match promise {
        Ok(p) if p.is_object() => vm.perform_then(p.as_object().unwrap(), Handler::Native(on_ok), Handler::Native(on_err), None),
        Ok(_) => {}
        Err(e) => vm.enqueue(job((on_err, e), |vm, (on_err, e)| on_err.call(vm, e).map(|_| ()))),
    }
}

fn drive(vm: &mut Vm, cell: FrameCell, promise: Obj, mode: Option<Resume>) {
    let Some(mut frame) = cell.borrow_mut().take() else {
        return;
    };
    let mut outcome = match mode {
        None => run(vm, &mut frame),
        Some(m) => resume(vm, &mut frame, m, true),
    };
    if matches!(outcome, Ok(Flow::Start)) {
        outcome = run(vm, &mut frame);
    }
    match outcome {
        Ok(Flow::Await(v)) => {
            *cell.borrow_mut() = Some(frame);
            let on_ok: NativeHandler = handler((cell.clone(), promise.clone()), |vm, (c, p), v| {
                drive(vm, c.clone(), p.clone(), Some(Resume::Next(v)));
                Ok(Value::Undefined)
            });
            let on_err: NativeHandler = handler((cell, promise), |vm, (c, p), e| {
                drive(vm, c.clone(), p.clone(), Some(Resume::Throw(e)));
                Ok(Value::Undefined)
            });
            await_value(vm, v, on_ok, on_err);
        }
        Ok(Flow::Return(v)) => vm.resolve_promise(&promise, v),
        Ok(_) => {
            let e = vm.make_error(crate::vm::ErrorKind::Type, "unexpected suspension in async function");
            vm.reject_promise(&promise, e);
        }
        Err(e) => vm.reject_promise(&promise, e),
    }
}

pub fn start_async(vm: &mut Vm, frame: Frame) -> JsResult<Value> {
    let promise = vm.new_promise();
    let cell: FrameCell = Rc::new(RefCell::new(Some(frame)));
    drive(vm, cell, promise.clone(), None);
    Ok(Value::Obj(promise))
}

pub fn get_async_iterator(vm: &mut Vm, v: &Value) -> JsResult<IterRecord> {
    let key = PropKey::Sym(vm.sym.async_iterator.clone());
    match vm.get_method(v, &key)? {
        Some(method) => vm.iterator_from_method(v, &method),
        None => {
            let rec = vm.get_iterator(v)?;
            Ok(crate::builtins::async_from_sync::wrap(vm, rec))
        }
    }
}
