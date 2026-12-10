use crate::value::View;
use crate::iter::IterRecord;
use crate::native::arg;
use crate::property::{PropKey, HIDDEN};
use crate::value::Value;
use crate::vm::Vm;

const SOURCE: (&str, &str) = ("prelude.js", include_str!("prelude.js"));
const LIB: (&str, &str) = ("js/lib.js", include_str!("js/lib.js"));
const FEATURES: &[(&str, &str)] = &[
    ("js/promise.js", include_str!("js/promise.js")),
    ("js/disposable.js", include_str!("js/disposable.js")),
    ("js/iterator.js", include_str!("js/iterator.js")),
    ("js/math.js", include_str!("js/math.js")),
    ("js/regexp.js", include_str!("js/regexp.js")),
    ("js/atomics.js", include_str!("js/atomics.js")),
    ("js/object.js", include_str!("js/object.js")),
    ("js/date.js", include_str!("js/date.js")),
];

pub fn named_sources() -> Vec<(&'static str, &'static str)> {
    let mut v = vec![LIB];
    v.extend_from_slice(FEATURES);
    v.push(SOURCE);
    v
}

pub fn sources() -> Vec<&'static str> {
    named_sources().into_iter().map(|(_, s)| s).collect()
}

fn fail(vm: &mut Vm, name: &str, stage: &str, err: &Value) -> ! {
    let msg = match vm.to_string(err) {
        Ok(s) => s.to_rust(),
        Err(_) => String::from("unknown error"),
    };
    eprintln!("overture: built-in prelude script {name} failed to {stage}: {msg}");
    std::process::exit(70)
}

fn load(vm: &mut Vm, (name, src): (&str, &'static str)) -> Value {
    match vm.run_script(src) {
        Ok(v) => v,
        Err(e) => fail(vm, name, "load", &e),
    }
}

pub const ORIGIN: &str = "native:prelude";

fn install_features(vm: &mut Vm, is_constructor: Value) {
    let natives = vm.new_object();
    natives.set_raw("isConstructor", is_constructor, HIDDEN);
    vm.def_fn(&natives, "helper", 3, |vm, _, args, _| {
        Ok(super::iterator_helpers::create_scripted(vm, arg(args, 0), arg(args, 1), arg(args, 2)))
    });
    vm.def_fn(&natives, "register", 2, |vm, _, args, _| {
        let name = vm.to_string(&arg(args, 0))?.to_rust();
        if let View::Obj(f) = arg(args, 1).view() {
            let key: &'static str = Box::leak(name.into_boxed_str());
            vm.intr.protos.insert(key, *f);
        }
        Ok(Value::Undefined)
    });
    vm.def_fn(&natives, "protoFor", 3, |vm, _, args, _| {
        let binding = arg(args, 0);
        let View::Obj(nt) = binding.view() else {
            return Ok(arg(args, 2));
        };
        if let View::Obj(p) = vm.get_str(&nt, "prototype")?.view() {
            return Ok(Value::Obj(*p));
        }
        let key = vm.to_string(&arg(args, 1))?.to_rust();
        let Some(realm) = vm.checked_function_realm(&nt) else {
            return vm.type_error("Cannot get the realm of a revoked proxy");
        };
        if realm == vm.realm {
            return Ok(arg(args, 2));
        }
        let found = vm.realms.get(realm as usize).and_then(|r| r.as_ref()).and_then(|r| r.intr.protos.get(key.as_str()).cloned());
        Ok(found.map_or_else(|| arg(args, 2), Value::Obj))
    });
    let factory = load(vm, LIB);
    let lib = match vm.call(&factory, &Value::Undefined, &[Value::Obj(natives)]) {
        Ok(v) => v,
        Err(e) => fail(vm, LIB.0, "initialise", &e),
    };
    for source in FEATURES {
        let feature = load(vm, *source);
        if let Err(e) = vm.call(&feature, &Value::Undefined, &[lib.clone()]) {
            fail(vm, source.0, "initialise", &e);
        }
    }
}

pub fn init(vm: &mut Vm) {
    let saved = std::mem::replace(&mut vm.script_origin, std::rc::Rc::from("native:prelude"));
    install_all(vm);
    vm.script_origin = saved;
}

fn install_all(vm: &mut Vm) {
    let is_constructor = vm.native_fn("isConstructor", 1, |_, _, args, _| {
        Ok(Value::Bool(matches!(arg(args, 0).view(), View::Obj(o) if o.is_constructor())))
    });
    let from_sync = vm.native_fn("asyncFromSync", 1, |vm, _, args, _| {
        let iter = arg(args, 0);
        let next = vm.get_v(&iter, &PropKey::name("next"))?;
        Ok(super::async_from_sync::wrap(vm, IterRecord { iter, next }).iter)
    });
    install_features(vm, Value::Obj(is_constructor.clone()));
    let factory = load(vm, SOURCE);
    let from_async = match vm.call(&factory, &Value::Undefined, &[Value::Obj(is_constructor), Value::Obj(from_sync)]) {
        Ok(v) => v,
        Err(e) => fail(vm, SOURCE.0, "initialise", &e),
    };
    if let (View::Obj(f), View::Obj(array)) = ((&from_async).view(), (&vm.intr_ctor("Array")).view()) {
        f.borrow_mut().proto = Some(vm.intr.function_proto.clone());
        array.set_raw("fromAsync", from_async.clone(), HIDDEN);
    }
}
