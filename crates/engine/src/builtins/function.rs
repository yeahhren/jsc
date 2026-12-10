use crate::value::View;
use super::{function_name, is_class_constructor, link_constructor};
use crate::native::arg;
use crate::object::{BoundFunc, Class, ClosureKind, FuncKind, Obj};
use crate::property::{PropKey, CONFIGURABLE};
use crate::value::Value;
use crate::vm::Vm;

fn this_function(vm: &mut Vm, this: &Value) -> crate::value::JsResult<Obj> {
    match this.view() {
        View::Obj(o) if o.is_callable() => Ok(o.clone()),
        _ => vm.type_error("Function.prototype method called on incompatible receiver"),
    }
}

fn bound_length(vm: &mut Vm, target: &Obj, bound_args: usize) -> crate::value::JsResult<f64> {
    let key = PropKey::name("length");
    if !vm.has_own_property(target, &key)? {
        return Ok(0.0);
    }
    match vm.get(target, &key)?.view() {
        View::Num(n) if n == f64::INFINITY => Ok(f64::INFINITY),
        View::Num(n) if n == f64::NEG_INFINITY => Ok(0.0),
        View::Num(n) => Ok((n.trunc() - bound_args as f64).max(0.0)),
        _ => Ok(0.0),
    }
}

fn bind(vm: &mut Vm, this: &Value, args: &[Value]) -> crate::value::JsResult<Value> {
    let target = this_function(vm, this)?;
    let bound_this = arg(args, 0);
    let bound_args: Vec<Value> = args.iter().skip(1).cloned().collect();
    let length = bound_length(vm, &target, bound_args.len())?;
    let name = match vm.get_str(&target, "name")?.view() {
        View::Str(s) => s.to_rust(),
        _ => String::new(),
    };
    let proto = vm.get_prototype_of(&target)?;
    let kind = FuncKind::Bound(BoundFunc { target, this: bound_this, args: bound_args });
    let f = Obj::new_function(proto, kind);
    f.set_raw("length", Value::Num(length), CONFIGURABLE);
    f.set_raw("name", Value::str(&format!("bound {name}")), CONFIGURABLE);
    Ok(Value::Obj(f))
}

fn is_sloppy_function(f: &Obj) -> bool {
    let d = f.borrow();
    let Class::Function(k) = &d.class else {
        return false;
    };
    match &**k {
        FuncKind::Closure(c) => !c.code.strict && matches!(c.code.kind, ClosureKind::Normal) && !c.code.is_class_constructor,
        _ => false,
    }
}

fn source_text(f: &Obj) -> Option<String> {
    let d = f.borrow();
    let Class::Function(k) = &d.class else {
        return None;
    };
    let FuncKind::Closure(c) = &**k else {
        return None;
    };
    if c.code.origin.starts_with("native:") || c.code.selfhost {
        return None;
    }
    let (start, end) = c.code.span;
    if c.code.source.is_empty() {
        return crate::image::image_text(c.code.span).filter(|t| !t.is_empty()).map(str::to_string);
    }
    c.code.source.get(start as usize..end as usize).filter(|t| !t.is_empty()).map(str::to_string)
}

fn describe_function(f: &Obj) -> String {
    if let Some(text) = source_text(f) {
        return text;
    }
    let name = function_name(f);
    if is_class_constructor(f) {
        return format!("class {name} {{ }}");
    }
    let is_native = match &f.borrow().class {
        Class::Function(k) => match &**k {
            FuncKind::Closure(c) => c.code.origin.starts_with("native:") || c.code.source.is_empty() || c.code.selfhost,
            _ => true,
        },
        _ => true,
    };
    if is_native {
        let base = name.strip_prefix("get ").or_else(|| name.strip_prefix("set ")).unwrap_or(&name);
        let plain = !base.is_empty()
            && !base.chars().next().is_some_and(|c| c.is_ascii_digit())
            && base.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$');
        let shown = if plain || base.starts_with('[') { name.clone() } else { String::new() };
        format!("function {shown}() {{ [native code] }}")
    } else {
        format!("function {name}() {{ }}")
    }
}

pub fn dynamic_function(
    vm: &mut Vm,
    args: &[Value],
    prefix: &str,
    nt: Option<&Obj>,
    default: &Obj,
) -> crate::value::JsResult<Value> {
    let mut params = Vec::new();
    for a in args.iter().take(args.len().saturating_sub(1)) {
        params.push(vm.to_string(a)?.to_rust());
    }
    let body = match args.last() {
        Some(b) => vm.to_string(b)?.to_rust(),
        None => String::new(),
    };
    let source = format!(
        "({prefix} anonymous({}
) {{
{body}
}})",
        params.join(",")
    );
    let result = vm.run_script(&source)?;
    if let (Some(nt), View::Obj(f)) = (nt, (&result).view()) {
        let proto = vm.proto_from_constructor(nt, default)?;
        f.borrow_mut().proto = Some(proto);
    }
    Ok(result)
}

pub fn function_kind_ctor(vm: &mut Vm, name: &'static str, proto_key: &'static str, prefix: &'static str) {
    let ctor = vm.native_ctor(name, 1, move |vm, _, args, nt| {
        let default = vm.intr.protos.get(proto_key).cloned().unwrap_or_else(|| vm.intr.function_proto.clone());
        dynamic_function(vm, args, prefix, nt, &default)
    });
    if let Some(function_ctor) = vm.intr.ctors.get("Function").cloned() {
        ctor.borrow_mut().proto = Some(function_ctor);
    }
    if let Some(proto) = vm.intr.protos.get(proto_key).cloned() {
        ctor.set_raw("prototype", Value::Obj(proto.clone()), 0);
        proto.set_raw("constructor", Value::Obj(ctor.clone()), CONFIGURABLE);
    }
    vm.intr.ctors.insert(name, ctor);
}

pub fn init(vm: &mut Vm) {
    let proto = vm.intr.function_proto.clone();
    let ctor = vm.native_ctor("Function", 1, |vm, _, args, nt| {
        let default = vm.intr.function_proto.clone();
        dynamic_function(vm, args, "function", nt, &default)
    });
    link_constructor(vm, "Function", "Function.prototype", &ctor, &proto);
    proto.set_raw("length", Value::Num(0.0), CONFIGURABLE);
    proto.set_raw("name", Value::str(""), CONFIGURABLE);

    vm.def_fn(&proto, "call", 1, |vm, this, args, _| {
        let f = this_function(vm, this)?;
        vm.call_obj(&f, &arg(args, 0), args.get(1..).unwrap_or(&[]))
    });
    vm.def_fn(&proto, "apply", 2, |vm, this, args, _| {
        let f = this_function(vm, this)?;
        let list = match arg(args, 1).view() {
            View::Undefined | View::Null => Vec::new(),
            View::Obj(o) => vm.array_like_to_vec(&o)?,
            _ => return vm.type_error("CreateListFromArrayLike called on non-object"),
        };
        vm.call_obj(&f, &arg(args, 0), &list)
    });
    vm.def_fn(&proto, "bind", 1, |vm, this, args, _| bind(vm, this, args));
    if let Some(View::Obj(f)) = proto.get_own(&PropKey::name("apply")).and_then(|p| p.val().cloned()).as_ref().map(|v| v.view()) {
        if let Class::Function(k) = &f.borrow().class {
            if let FuncKind::Native(n) = &**k {
                n.intr.set(crate::fwd::INTR_APPLY);
            }
        }
    }
    vm.def_fn(&proto, "toString", 0, |vm, this, _, _| {
        let f = this_function(vm, this)?;
        Ok(Value::str(&describe_function(&f)))
    });

    let has_instance = vm.native_fn("[Symbol.hasInstance]", 1, |vm, this, args, _| {
        let r = vm.ordinary_has_instance(this, &arg(args, 0))?;
        Ok(Value::Bool(r))
    });
    let key = PropKey::Sym(vm.sym.has_instance.clone());
    proto.borrow_mut().props.insert(key, crate::property::Prop::data(Value::Obj(has_instance), 0));

    let thrower = vm.native_fn("", 0, |vm, this, args, _| match this.view() {
        View::Obj(o) if args.is_empty() && is_sloppy_function(o) => Ok(Value::Undefined),
        _ => vm.type_error("'caller', 'callee', and 'arguments' properties may not be accessed"),
    });
    {
        let mut d = thrower.borrow_mut();
        for p in d.props.values_mut() {
            p.flags = 0;
        }
        d.props.extensible = false;
    }
    for name in ["caller", "arguments"] {
        let acc = crate::property::Prop::accessor(Some(thrower.clone()), Some(thrower.clone()), crate::property::CONFIGURABLE);
        proto.borrow_mut().props.insert(PropKey::name(name), acc);
    }
    vm.intr.protos.insert("ThrowTypeError", thrower);
}
