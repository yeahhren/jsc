use crate::object::{Class, FuncKind, NativeFunc, Obj};
use crate::property::{CONFIGURABLE, HIDDEN};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

pub fn arg(args: &[Value], i: usize) -> Value {
    args.get(i).cloned().unwrap_or(Value::Undefined)
}

impl Vm {
    fn make_native(
        &mut self,
        name: &str,
        length: u32,
        constructor: bool,
        f: impl Fn(&mut Vm, &Value, &[Value], Option<&Obj>) -> JsResult<Value> + 'static,
    ) -> Obj {
        let kind = FuncKind::Native(NativeFunc { call: Rc::new(move |vm: &mut Vm, this: &Value, args: &[Value], nt: Option<&Obj>| {
            vm.native_depth += 1;
            let r = f(vm, this, args, nt);
            vm.native_depth -= 1;
            r
        }), constructor, realm: self.realm, html_dda: false, intr: Default::default(), fast: Default::default(), roots: None });
        let o = Obj::new_function(Some(self.intr.function_proto.clone()), kind);
        o.set_raw("length", Value::Num(length as f64), CONFIGURABLE);
        o.set_raw("name", Value::str(name), CONFIGURABLE);
        o
    }

    pub fn native_html_dda(
        &mut self,
        f: impl Fn(&mut Vm, &Value, &[Value], Option<&Obj>) -> JsResult<Value> + 'static,
    ) -> Obj {
        crate::object::DDA_SEEN.store(true, std::sync::atomic::Ordering::Relaxed);
        let kind = FuncKind::Native(NativeFunc { call: Rc::new(move |vm: &mut Vm, this: &Value, args: &[Value], nt: Option<&Obj>| {
            vm.native_depth += 1;
            let r = f(vm, this, args, nt);
            vm.native_depth -= 1;
            r
        }), constructor: false, realm: self.realm, html_dda: true, intr: Default::default(), fast: Default::default(), roots: None });
        Obj::new_function(Some(self.intr.function_proto.clone()), kind)
    }

    pub fn native_fn(
        &mut self,
        name: &str,
        length: u32,
        f: impl Fn(&mut Vm, &Value, &[Value], Option<&Obj>) -> JsResult<Value> + 'static,
    ) -> Obj {
        self.make_native(name, length, false, f)
    }

    pub fn native_fn_rooted(
        &mut self,
        name: &str,
        length: u32,
        roots: Rc<dyn crate::gc::trace::Trace>,
        f: impl Fn(&mut Vm, &Value, &[Value], Option<&Obj>) -> JsResult<Value> + 'static,
    ) -> Obj {
        let o = self.make_native(name, length, false, f);
        if let Class::Function(k) = &mut o.borrow_mut().class {
            if let FuncKind::Native(n) = &mut **k {
                n.roots = Some(roots);
            }
        }
        o
    }

    pub fn native_ctor(
        &mut self,
        name: &str,
        length: u32,
        f: impl Fn(&mut Vm, &Value, &[Value], Option<&Obj>) -> JsResult<Value> + 'static,
    ) -> Obj {
        self.make_native(name, length, true, f)
    }

    pub fn def_fn(
        &mut self,
        target: &Obj,
        name: &str,
        length: u32,
        f: impl Fn(&mut Vm, &Value, &[Value], Option<&Obj>) -> JsResult<Value> + 'static,
    ) {
        let func = self.native_fn(name, length, f);
        target.set_raw(name, Value::Obj(func), HIDDEN);
    }
}
