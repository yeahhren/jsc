use super::*;
use crate::object::{ClosureKind, FuncKind};

const NAMES: [&str; 41] = [
    "isDate",
    "isRegExp",
    "isMap",
    "isSet",
    "isWeakMap",
    "isWeakSet",
    "isPromise",
    "isTypedArray",
    "isUint8Array",
    "isUint8ClampedArray",
    "isUint16Array",
    "isUint32Array",
    "isInt8Array",
    "isInt16Array",
    "isInt32Array",
    "isFloat16Array",
    "isFloat32Array",
    "isFloat64Array",
    "isBigInt64Array",
    "isBigUint64Array",
    "isArrayBuffer",
    "isSharedArrayBuffer",
    "isAnyArrayBuffer",
    "isArrayBufferView",
    "isDataView",
    "isNativeError",
    "isBoxedPrimitive",
    "isNumberObject",
    "isStringObject",
    "isBooleanObject",
    "isBigIntObject",
    "isSymbolObject",
    "isGeneratorFunction",
    "isGeneratorObject",
    "isAsyncFunction",
    "isMapIterator",
    "isSetIterator",
    "isProxy",
    "isModuleNamespaceObject",
    "isWeakRef",
    "isArgumentsObject",
];

const FNS: [Native; 41] = [
    p::<0>,
    p::<1>,
    p::<2>,
    p::<3>,
    p::<4>,
    p::<5>,
    p::<6>,
    p::<7>,
    p::<8>,
    p::<9>,
    p::<10>,
    p::<11>,
    p::<12>,
    p::<13>,
    p::<14>,
    p::<15>,
    p::<16>,
    p::<17>,
    p::<18>,
    p::<19>,
    p::<20>,
    p::<21>,
    p::<22>,
    p::<23>,
    p::<24>,
    p::<25>,
    p::<26>,
    p::<27>,
    p::<28>,
    p::<29>,
    p::<30>,
    p::<31>,
    p::<32>,
    p::<33>,
    p::<34>,
    p::<35>,
    p::<36>,
    p::<37>,
    p::<38>,
    p::<39>,
    p::<40>,
];

pub fn plain(name: &str) -> Option<(Native, u32, &'static str)> {
    let n = name.strip_prefix("types.")?;
    let i = NAMES.iter().position(|x| *x == n)?;
    Some((FNS[i], 0, ""))
}

fn p<const K: usize>(_: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    Ok(Value::Bool(args.first().is_some_and(|v| check(v, K))))
}

fn ta(c: &Class, k: Kind) -> bool {
    matches!(c, Class::TypedArray(v) if v.kind == k)
}

fn check(v: &Value, k: usize) -> bool {
    let Some(o) = v.as_object() else { return false };
    let d = unsafe { &*o.0.data.as_ptr() };
    let c = &d.class;
    let host = |f: &dyn Fn(&dyn crate::gc::trace::HostData) -> bool| match c {
        Class::Host(h) => f(h.as_ref()),
        _ => false,
    };
    match k {
        0 => matches!(c, Class::Date(_)),
        1 => matches!(c, Class::RegExp(_)),
        2 => host(&|h| h.is::<crate::builtins::collections::MapData>()),
        3 => host(&|h| h.is::<crate::builtins::collections::SetData>()),
        4 => host(&|h| crate::builtins::collections::host_weak_kind(h) == 1),
        5 => host(&|h| crate::builtins::collections::host_weak_kind(h) == 2),
        39 => host(&|h| crate::builtins::collections::host_weak_kind(h) == 3),
        6 => host(&|h| h.is::<crate::promise::PromiseData>()),
        7 => matches!(c, Class::TypedArray(_)),
        8 => ta(c, Kind::Uint8),
        9 => ta(c, Kind::Uint8C),
        10 => ta(c, Kind::Uint16),
        11 => ta(c, Kind::Uint32),
        12 => ta(c, Kind::Int8),
        13 => ta(c, Kind::Int16),
        14 => ta(c, Kind::Int32),
        15 => ta(c, Kind::Float16),
        16 => ta(c, Kind::Float32),
        17 => ta(c, Kind::Float64),
        18 => ta(c, Kind::BigInt64),
        19 => ta(c, Kind::BigUint64),
        20 => matches!(c, Class::ArrayBuffer(b) if !b.shared),
        21 => matches!(c, Class::ArrayBuffer(b) if b.shared),
        22 => matches!(c, Class::ArrayBuffer(_)),
        23 => matches!(c, Class::TypedArray(_) | Class::DataView(_)),
        24 => matches!(c, Class::DataView(_)),
        25 => matches!(c, Class::Error(_)),
        26 => {
            matches!(c, Class::Number(_) | Class::String(_) | Class::Boolean(_) | Class::BigInt(_) | Class::Symbol(_))
        }
        27 => matches!(c, Class::Number(_)),
        28 => matches!(c, Class::String(_)),
        29 => matches!(c, Class::Boolean(_)),
        30 => matches!(c, Class::BigInt(_)),
        31 => matches!(c, Class::Symbol(_)),
        32 => matches!(c, Class::Function(f) if matches!(&**f, FuncKind::Closure(cl) if matches!(cl.kind, ClosureKind::Generator | ClosureKind::AsyncGenerator))),
        34 => matches!(c, Class::Function(f) if matches!(&**f, FuncKind::Closure(cl) if matches!(cl.kind, ClosureKind::Async | ClosureKind::AsyncArrow | ClosureKind::AsyncGenerator))),
        33 => host(&|h| h.is::<crate::generator::GenState>() || crate::asyncgen::is_async_gen(h)),
        35 => host(&|h| crate::builtins::collections::host_iter_kind(h) == 1),
        36 => host(&|h| crate::builtins::collections::host_iter_kind(h) == 2),
        37 => matches!(c, Class::Proxy(_)),
        38 => matches!(c, Class::Namespace(_)),
        40 => matches!(c, Class::Arguments | Class::MappedArguments(_)),
        _ => false,
    }
}
