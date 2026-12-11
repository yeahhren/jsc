use crate::value::View;
use super::link_constructor;
use crate::native::arg;
use crate::object::Class;
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::string::JsStr;
use crate::symbol::Symbol;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn this_symbol(vm: &mut Vm, this: &Value) -> JsResult<Symbol> {
    let found = match this.view() {
        View::Sym(s) => Some(s.clone()),
        View::Obj(o) => match &o.borrow().class {
            Class::Symbol(s) => Some(s.clone()),
            _ => None,
        },
        _ => None,
    };
    match found {
        Some(s) => Ok(s),
        None => vm.type_error("not a symbol"),
    }
}

pub fn descriptive_string(s: &Symbol) -> JsStr {
    let d = s.description().map(|d| d.to_rust()).unwrap_or_default();
    JsStr::from(format!("Symbol({d})"))
}

pub fn init(vm: &mut Vm) {
    let proto = vm.intr.symbol_proto.clone();
    let ctor = vm.native_ctor("Symbol", 0, |vm, _, args, nt| {
        if nt.is_some() {
            return vm.type_error("Symbol is not a constructor");
        }
        let desc = match arg(args, 0).view() {
            View::Undefined => None,
            v => Some(vm.to_string(&v.to_value())?),
        };
        Ok(Value::Sym(Symbol::new(desc)))
    });
    link_constructor(vm, "Symbol", "Symbol.prototype", &ctor, &proto);

    let well_known = [
        ("iterator", vm.sym.iterator.clone()),
        ("asyncIterator", vm.sym.async_iterator.clone()),
        ("hasInstance", vm.sym.has_instance.clone()),
        ("toPrimitive", vm.sym.to_primitive.clone()),
        ("toStringTag", vm.sym.to_string_tag.clone()),
        ("species", vm.sym.species.clone()),
        ("isConcatSpreadable", vm.sym.is_concat_spreadable.clone()),
        ("unscopables", vm.sym.unscopables.clone()),
        ("match", vm.sym.match_.clone()),
        ("matchAll", vm.sym.match_all.clone()),
        ("replace", vm.sym.replace.clone()),
        ("search", vm.sym.search.clone()),
        ("split", vm.sym.split.clone()),
        ("dispose", vm.sym.dispose.clone()),
        ("asyncDispose", vm.sym.async_dispose.clone()),
    ];
    for (name, sym) in well_known {
        ctor.set_raw(name, Value::Sym(sym), 0);
    }

    gate!("Symbol__for", vm, ctor, vm.def_fn(&ctor, "for", 1, |vm, _, args, _| {
        let key = vm.to_string(&arg(args, 0))?;
        if let Some(s) = vm.symbol_registry.get(&key) {
            return Ok(Value::Sym(s.clone()));
        }
        let s = Symbol::registered(key.clone());
        vm.symbol_registry.insert(key, s.clone());
        Ok(Value::Sym(s))
    }));
    gate!("Symbol__keyFor", vm, ctor, vm.def_fn(&ctor, "keyFor", 1, |vm, _, args, _| match arg(args, 0).view() {
        View::Sym(s) if s.registered => Ok(s.description().map_or(Value::Undefined, |d| Value::Str(d.clone()))),
        View::Sym(_) => Ok(Value::Undefined),
        _ => vm.type_error("not a symbol"),
    }));

    vm.def_fn(&proto, "toString", 0, |vm, this, _, _| {
        let s = this_symbol(vm, this)?;
        Ok(Value::Str(descriptive_string(&s)))
    });
    vm.def_fn(&proto, "valueOf", 0, |vm, this, _, _| Ok(Value::Sym(this_symbol(vm, this)?)));
    let description = vm.native_fn("get description", 0, |vm, this, _, _| {
        let s = this_symbol(vm, this)?;
        Ok(s.description().map_or(Value::Undefined, |d| Value::Str(d.clone())))
    });
    proto
        .borrow_mut()
        .props
        .insert(PropKey::name("description"), Prop::accessor(Some(description), None, CONFIGURABLE));
    let to_prim = vm.native_fn("[Symbol.toPrimitive]", 1, |vm, this, _, _| Ok(Value::Sym(this_symbol(vm, this)?)));
    let key = PropKey::Sym(vm.sym.to_primitive.clone());
    proto.borrow_mut().props.insert(key, Prop::data(Value::Obj(to_prim), CONFIGURABLE));
    let tag = PropKey::Sym(vm.sym.to_string_tag.clone());
    proto.borrow_mut().props.insert(tag, Prop::data(Value::str("Symbol"), CONFIGURABLE));
}
