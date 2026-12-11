pub(crate) mod array;
mod base64;
pub mod stdnative;
pub(crate) mod arraybuffer;
pub(crate) mod async_from_sync;
mod async_generator;
pub(crate) mod bigint;
mod boolean;
pub(crate) mod collections;
mod console;
mod dataview;
mod date;
mod error;
pub(crate) mod fastnative;
mod function;
mod generator;
mod global;
mod inspect;
#[cfg(feature = "intl")]
mod intl;
#[path = "lean/mod.rs"]
pub(crate) mod lean;
mod iterator;
mod iterator_helpers;
pub(crate) mod json;
pub mod math;
pub(crate) mod number;
pub(crate) mod object;
pub mod prelude;
pub(crate) mod promise;
mod proxy;
mod reflect;
mod regexp;
mod abstract_module_source;
mod shadow_realm;
mod simd;
pub(crate) mod string;
mod symbol;
#[cfg(feature = "intl")]
mod temporal;
pub mod timers;
pub(crate) mod typedarray;
mod uri;

use crate::value::View;
use crate::object::{Class, FuncKind, Obj};
use crate::property::HIDDEN;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub use arraybuffer::detach as detach_array_buffer;
pub use inspect::{inspect, inspect_with, util_format, util_inspect_hidden, util_inspect_prim};
pub use inspect::format_args as format_log;
pub use regexp::legacy::LegacyRegExp;
pub use regexp::literal as regexp_literal;
pub use regexp::step_fast as regexp_step_fast;
pub use error::install_stack;

pub type NativeCall = dyn Fn(&mut Vm, &Value, &[Value], Option<&Obj>) -> JsResult<Value>;

pub fn install_global(vm: &mut Vm, name: &str, value: Value) {
    vm.global.set_raw(name, value, HIDDEN);
}

pub fn link_constructor(vm: &mut Vm, name: &'static str, proto_key: &'static str, ctor: &Obj, proto: &Obj) {
    ctor.set_raw("prototype", Value::Obj(proto.clone()), 0);
    proto.set_raw("constructor", Value::Obj(ctor.clone()), HIDDEN);
    vm.intr.ctors.insert(name, ctor.clone());
    vm.intr.protos.insert(proto_key, proto.clone());
    install_global(vm, name, Value::Obj(ctor.clone()));
}

impl Vm {
    pub fn intr_ctor(&self, name: &str) -> Value {
        self.intr.ctors.get(name).map_or(Value::Undefined, |c| Value::Obj(c.clone()))
    }
}

pub fn species_constructor(vm: &mut Vm, o: &Obj, default: &Value) -> JsResult<Value> {
    let c = vm.get_str(o, "constructor")?;
    if c.is_undefined() {
        return Ok(default.clone());
    }
    let View::Obj(co) = (&c).view() else {
        return vm.type_error("object.constructor is not an object");
    };
    let species = vm.get(co, &crate::property::PropKey::Sym(vm.sym.species.clone()))?;
    if species.is_nullish() {
        return Ok(default.clone());
    }
    if matches!((&species).view(), View::Obj(s) if s.is_constructor()) {
        return Ok(species);
    }
    vm.type_error("object.constructor[Symbol.species] is not a constructor")
}

pub fn function_name(f: &Obj) -> String {
    match f.get_own(&crate::property::PropKey::name("name")).map(|p| p.into_slot()) {
        Some(crate::property::Slot::Data(v)) if v.is_str() => v.as_str().unwrap().to_rust(),
        _ => String::new(),
    }
}

pub fn is_class_constructor(f: &Obj) -> bool {
    match &f.borrow().class {
        Class::Function(k) => match &**k {
            FuncKind::Closure(c) => c.code.is_class_constructor,
            _ => false,
        },
        _ => false,
    }
}

pub fn init(vm: &mut Vm) {
    global::init(vm);
    function::init(vm);
    object::init(vm);
    error::init(vm);
    iterator::init(vm);
    iterator_helpers::init(vm);
    generator::init(vm);
    async_generator::init(vm);
    function::function_kind_ctor(vm, "GeneratorFunction", "GeneratorFunction.prototype", "function*");
    function::function_kind_ctor(vm, "AsyncFunction", "AsyncFunction.prototype", "async function");
    function::function_kind_ctor(vm, "AsyncGeneratorFunction", "AsyncGeneratorFunction.prototype", "async function*");
    array::init(vm);
    symbol::init(vm);
    boolean::init(vm);
    bigint::init(vm);
    number::init(vm);
    math::init(vm);
    json::init(vm);
    let g = vm.global.clone();
    gate!("global__Date", vm, g, date::init(vm));
    collections::init(vm);
    gate!("global__ShadowRealm", vm, g, shadow_realm::init(vm));
    gate!("global__AbstractModuleSource", vm, g, abstract_module_source::init(vm));
    arraybuffer::init(vm);
    typedarray::init(vm);
    gate!("global__SIMD", vm, g, simd::init(vm));
    gate!("global__DataView", vm, g, dataview::init(vm));
    crate::features::run_builtin_inits(vm);
    string::init(vm);
    regexp::init(vm);
    promise::init(vm);
    gate!("global__Proxy", vm, g, proxy::init(vm));
    reflect::init(vm);
    timers::init(vm);
    crate::host::install(vm);
    uri::init(vm);
    base64::init(vm);
    console::init(vm);
    prelude::init(vm);
    fastnative::install(vm);
    crate::tni::install(vm);
    regexp::protect(vm);
    promise::protect(vm);
    crate::watch::prime(vm);
}

#[cfg(feature = "intl")]
static LOCALE: crate::features::LocaleTable = crate::features::LocaleTable {
    number_to_locale_string: intl::hooks::number_to_locale_string,
    bigint_to_locale_string: intl::hooks::bigint_to_locale_string,
    locale_compare: intl::hooks::locale_compare,
    to_locale_case: intl::hooks::to_locale_case,
    date_to_locale_string: intl::hooks::date_to_locale_string,
};

#[cfg(feature = "intl")]
fn init_intl(vm: &mut Vm) {
    temporal::init(vm);
    intl::init(vm);
}

#[cfg(feature = "intl")]
pub fn register_intl() {
    crate::features::register_locale("intl", &LOCALE, init_intl);
}

#[cfg(feature = "intl")]
#[no_mangle]
pub extern "C" fn ov_feature_intl() {
    register_intl();
}
