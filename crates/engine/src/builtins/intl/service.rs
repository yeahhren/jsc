use super::available::supported_locales;
use super::locale_list::canonicalize_locale_list;
use crate::builtins::arraybuffer::def_tag;
use crate::native::arg;
use crate::object::Obj;
use crate::property::HIDDEN;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub fn ctor_key(name: &str) -> String {
    format!("Intl.{name}")
}

pub fn proto_key(name: &str) -> String {
    format!("Intl.{name}.prototype")
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

pub fn define_service(
    vm: &mut Vm,
    ns: &Obj,
    name: &'static str,
    length: u32,
    construct: impl Fn(&mut Vm, &Value, &[Value], Option<&Obj>) -> JsResult<Value> + 'static,
) -> (Obj, Obj) {
    let (ctor, proto) = define_class(vm, ns, name, length, construct);
    vm.def_fn(&ctor, "supportedLocalesOf", 1, |vm, _, args, _| {
        let requested = canonicalize_locale_list(vm, &arg(args, 0))?;
        supported_locales(vm, &requested, &arg(args, 1))
    });
    (ctor, proto)
}

pub fn define_class(
    vm: &mut Vm,
    ns: &Obj,
    name: &'static str,
    length: u32,
    construct: impl Fn(&mut Vm, &Value, &[Value], Option<&Obj>) -> JsResult<Value> + 'static,
) -> (Obj, Obj) {
    let proto = vm.new_object();
    let ctor = vm.native_ctor(name, length, move |vm, this, args, nt| construct(vm, this, args, nt));
    ctor.set_raw("prototype", Value::Obj(proto.clone()), 0);
    proto.set_raw("constructor", Value::Obj(ctor.clone()), HIDDEN);
    vm.intr.ctors.insert(leak(ctor_key(name)), ctor.clone());
    vm.intr.protos.insert(leak(proto_key(name)), proto.clone());
    ns.set_raw(name, Value::Obj(ctor.clone()), HIDDEN);
    def_tag(vm, &proto, &format!("Intl.{name}"));
    (ctor, proto)
}

pub fn new_target_or_ctor(vm: &Vm, name: &str, nt: Option<&Obj>) -> Obj {
    match nt {
        Some(nt) => nt.clone(),
        None => match vm.intr.ctors.get(ctor_key(name).as_str()) {
            Some(c) => c.clone(),
            None => vm.intr.object_proto.clone(),
        },
    }
}
