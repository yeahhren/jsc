use super::{mkdecl, finish, lower as l, Decl, Eff, Entry, Generic, Holder, Ty};
use crate::builtins::array::{define_index, get_index, has_index, index_key, length_of, species_create_ex};
use crate::convert::same_value_zero;
use crate::native::arg;
use crate::object::{Class, FuncKind, Obj};
use crate::property::{PropKey, Slot, CONFIGURABLE, HIDDEN};
use crate::value::{JsResult, Value, View};
use crate::vm::Vm;

pub const SELFHOST_ORIGIN: &str = "overture:selfhost";

pub fn source() -> &'static str {
    include_str!("../builtins/selfhost/array.js")
}

const P: Eff = Eff::PURE;
const R: Eff = Eff::READS;
const J: Eff = Eff::CALLS_JS;
const T: Eff = Eff(Eff::THROWS.0 | Eff::ALLOCS.0);
const W: Eff = Eff(Eff::WRITES.0 | Eff::ALLOCS.0);

fn obj_of(vm: &mut Vm, v: &Value) -> JsResult<Obj> {
    match v.view() {
        View::Obj(o) => Ok(*o),
        _ => vm.type_error("internal: object expected"),
    }
}

fn num_of(v: &Value) -> f64 {
    v.as_num().unwrap_or(f64::NAN)
}

fn to_object(vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let v = arg(a, 0);
    if v.is_object() {
        return Ok(v);
    }
    Ok(Value::Obj(vm.to_object(&v)?))
}

fn len_of(vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let o = obj_of(vm, &arg(a, 0))?;
    Ok(super::number(length_of(vm, &o)?))
}

fn is_callable(_: &mut Vm, a: &[Value]) -> JsResult<Value> {
    Ok(Value::Bool(arg(a, 0).is_callable()))
}

fn cb_arity(_: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let f = arg(a, 0);
    let max = num_of(&arg(a, 1));
    if let View::Obj(o) = f.view() {
        if let Class::Function(k) = &o.borrow().class {
            if let FuncKind::Closure(c) = &**k {
                if c.code.simple_params && c.code.args_slot.is_none() {
                    return Ok(super::number((c.code.param_count as f64).min(max)));
                }
            }
        }
    }
    Ok(super::number(max))
}

fn throw_type_error(vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let msg = match arg(a, 0).view() {
        View::Str(s) => s.to_rust(),
        _ => String::new(),
    };
    vm.type_error(&msg)
}

pub fn dense_at(o: &Value, k: &Value) -> Option<Value> {
    let o = o.as_object()?;
    let k = k.as_num()?;
    if !(k >= 0.0 && k < 4294967295.0) {
        return None;
    }
    let d = o.borrow();
    if !matches!(d.class, Class::Array) || d.props.is_sparse() {
        return None;
    }
    d.props.elems().get(k as usize)
}

fn has_dense(_: &mut Vm, a: &[Value]) -> JsResult<Value> {
    Ok(Value::Bool(dense_at(&arg(a, 0), &arg(a, 1)).is_some()))
}

fn dense_get(_: &mut Vm, a: &[Value]) -> JsResult<Value> {
    Ok(dense_at(&arg(a, 0), &arg(a, 1)).unwrap_or(Value::Undefined))
}

fn dense_read(_: &mut Vm, a: &[Value]) -> JsResult<Value> {
    Ok(dense_at(&arg(a, 0), &arg(a, 1)).unwrap_or(Value::Empty))
}

fn is_empty(_: &mut Vm, a: &[Value]) -> JsResult<Value> {
    Ok(Value::Bool(a.first().is_some_and(|v| v.is_empty())))
}

fn key_of(vm: &mut Vm, k: &Value) -> JsResult<PropKey> {
    match k.as_num() {
        Some(n) => Ok(index_key(n)),
        None => vm.to_property_key(k),
    }
}

fn has_property(vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let o = obj_of(vm, &arg(a, 0))?;
    if let Some(n) = arg(a, 1).as_num() {
        return Ok(Value::Bool(has_index(vm, &o, n)?));
    }
    let key = key_of(vm, &arg(a, 1))?;
    Ok(Value::Bool(vm.has_property(&o, &key)?))
}

fn get(vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let o = obj_of(vm, &arg(a, 0))?;
    if let Some(n) = arg(a, 1).as_num() {
        return get_index(vm, &o, n);
    }
    let key = key_of(vm, &arg(a, 1))?;
    vm.get(&o, &key)
}

pub fn define_fast(o: &Obj, k: f64, v: Value) -> Result<(), Value> {
    if !(k >= 0.0 && k < 4294967295.0) {
        return Err(v);
    }
    let mut d = o.borrow_mut();
    if !matches!(d.class, Class::Array) || !d.props.extensible {
        return Err(v);
    }
    let i = k as usize;
    if i as f64 != k {
        return Err(v);
    }
    if d.props.array_len().is_some_and(|n| n as usize == i) {
        if d.props.array_push(v.clone()) {
            return Ok(());
        }
        return Err(v);
    }
    if d.props.array_len().is_some_and(|n| (n as usize) > i) {
        return d.props.array_store_hole(i, v);
    }
    d.props.array_store_hole(i, v)
}

fn create_data_prop(vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let o = obj_of(vm, &arg(a, 0))?;
    let v = arg(a, 2);
    match arg(a, 1).as_num() {
        Some(k) => {
            if let Err(v) = define_fast(&o, k, v) {
                define_index(vm, &o, k, v)?;
            }
        }
        None => {
            let key = key_of(vm, &arg(a, 1))?;
            if !vm.create_data_property(&o, &key, v)? {
                return vm.type_error("Cannot add property to array");
            }
        }
    }
    Ok(Value::Undefined)
}

fn species_create(vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let o = obj_of(vm, &arg(a, 0))?;
    let len = num_of(&arg(a, 1));
    let (r, fresh) = species_create_ex(vm, &o, len)?;
    if fresh && len > 0.0 && len <= (1u32 << 24) as f64 {
        r.borrow_mut().props.elems_mut().reserve_total(len as usize);
    }
    Ok(Value::Obj(r))
}

fn new_array(vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let len = num_of(&arg(a, 0));
    if !(len >= 0.0) || len.fract() != 0.0 || len > 4294967295.0 {
        return vm.range_error("Invalid array length");
    }
    Ok(Value::Obj(crate::builtins::array::array_with_length(vm, len)?))
}

fn to_integer(vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
    Ok(super::number(vm.to_integer_or_infinity(&arg(a, 0))?))
}

fn svz(_: &mut Vm, a: &[Value]) -> JsResult<Value> {
    Ok(Value::Bool(same_value_zero(&arg(a, 0), &arg(a, 1))))
}

fn str_len(_: &mut Vm, a: &[Value]) -> JsResult<Value> {
    Ok(super::number(arg(a, 0).as_str().map_or(0.0, |s| s.len() as f64)))
}

fn str_unit(_: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let s = arg(a, 0);
    let k = num_of(&arg(a, 1));
    let r = match s.as_str() {
        Some(s) if k >= 0.0 && k < s.len() as f64 => s.units()[k as usize] as f64,
        _ => f64::NAN,
    };
    Ok(super::number(r))
}

fn own_get(vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let o = obj_of(vm, &arg(a, 0))?;
    let key = key_of(vm, &arg(a, 1))?;
    if let Some(p) = o.get_own(&key) {
        if let Slot::Data(v) = p.into_slot() {
            return Ok(v);
        }
    }
    vm.get(&o, &key)
}

fn hof_key(name: &str) -> Option<&'static str> {
    Some(match name {
        "map" => "Array.prototype.map",
        "filter" => "Array.prototype.filter",
        "forEach" => "Array.prototype.forEach",
        "reduce" => "Array.prototype.reduce",
        "some" => "Array.prototype.some",
        "every" => "Array.prototype.every",
        "find" => "Array.prototype.find",
        "findIndex" => "Array.prototype.findIndex",
        _ => return None,
    })
}

fn install(vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let holder = match num_of(&arg(a, 0)) as i32 {
        0 => vm.intr.array_proto.clone(),
        _ => return Ok(Value::Undefined),
    };
    let name = match arg(a, 1).view() {
        View::Str(s) => s.to_rust(),
        _ => return Ok(Value::Undefined),
    };
    let f = obj_of(vm, &arg(a, 2))?;
    let len = num_of(&arg(a, 3));
    f.set_raw("length", super::number(len), CONFIGURABLE);
    f.set_raw("name", Value::str(&name), CONFIGURABLE);
    holder.set_raw(name.as_str(), Value::Obj(f), HIDDEN);
    if let Some(k) = hof_key(&name) {
        vm.intr.protos.insert(k, f);
    }
    Ok(Value::Undefined)
}

struct Hof {
    o: Obj,
    len: f64,
    cb: Value,
    this: Value,
}

impl Hof {
    fn new(vm: &mut Vm, a: &[Value]) -> JsResult<Hof> {
        let o = obj_of(vm, &arg(a, 0))?;
        Ok(Hof { o, len: num_of(&arg(a, 1)), cb: arg(a, 2), this: arg(a, 3) })
    }

    fn present(&self, vm: &mut Vm, k: f64) -> JsResult<Option<Value>> {
        if let Some(v) = dense_at(&Value::Obj(self.o), &Value::Num(k)) {
            return Ok(Some(v));
        }
        let key = index_key(k);
        if vm.has_property(&self.o, &key)? {
            Ok(Some(vm.get(&self.o, &key)?))
        } else {
            Ok(None)
        }
    }

    fn call(&self, vm: &mut Vm, v: Value, k: f64) -> JsResult<Value> {
        vm.call(&self.cb, &self.this, &[v, super::number(k), Value::Obj(self.o)])
    }
}

fn for_each_from(vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let h = Hof::new(vm, a)?;
    let mut k = num_of(&arg(a, 4));
    while k < h.len {
        if let Some(v) = h.present(vm, k)? {
            h.call(vm, v, k)?;
        }
        k += 1.0;
    }
    Ok(Value::Undefined)
}

fn map_from(vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let h = Hof::new(vm, a)?;
    let out = obj_of(vm, &arg(a, 4))?;
    let mut k = num_of(&arg(a, 5));
    while k < h.len {
        if let Some(v) = h.present(vm, k)? {
            let r = h.call(vm, v, k)?;
            if let Err(r) = define_fast(&out, k, r) {
                define_index(vm, &out, k, r)?;
            }
        }
        k += 1.0;
    }
    Ok(Value::Obj(out))
}

fn filter_from(vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let h = Hof::new(vm, a)?;
    let out = obj_of(vm, &arg(a, 4))?;
    let mut k = num_of(&arg(a, 5));
    let mut to = num_of(&arg(a, 6));
    while k < h.len {
        if let Some(v) = h.present(vm, k)? {
            if h.call(vm, v.clone(), k)?.to_boolean() {
                if let Err(v) = define_fast(&out, to, v) {
                    define_index(vm, &out, to, v)?;
                }
                to += 1.0;
            }
        }
        k += 1.0;
    }
    Ok(Value::Obj(out))
}

fn some_from(vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let h = Hof::new(vm, a)?;
    let want = arg(a, 5).to_boolean();
    let mut k = num_of(&arg(a, 4));
    while k < h.len {
        if let Some(v) = h.present(vm, k)? {
            if h.call(vm, v, k)?.to_boolean() == want {
                return Ok(Value::Bool(want));
            }
        }
        k += 1.0;
    }
    Ok(Value::Bool(!want))
}

fn find_from(vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let h = Hof::new(vm, a)?;
    let index = arg(a, 5).to_boolean();
    let mut k = num_of(&arg(a, 4));
    while k < h.len {
        let v = get_index(vm, &h.o, k)?;
        if h.call(vm, v.clone(), k)?.to_boolean() {
            return Ok(if index { super::number(k) } else { v });
        }
        k += 1.0;
    }
    Ok(if index { Value::int(-1) } else { Value::Undefined })
}

fn reduce_from(vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let o = obj_of(vm, &arg(a, 0))?;
    let len = num_of(&arg(a, 1));
    let cb = arg(a, 2);
    let mut acc = arg(a, 3);
    let mut k = num_of(&arg(a, 4));
    let h = Hof { o, len, cb: cb.clone(), this: Value::Undefined };
    while k < len {
        if let Some(v) = h.present(vm, k)? {
            acc = vm.call(&cb, &Value::Undefined, &[acc, v, super::number(k), Value::Obj(o)])?;
        }
        k += 1.0;
    }
    Ok(acc)
}

fn reduce_start(vm: &mut Vm, a: &[Value]) -> JsResult<Value> {
    let o = obj_of(vm, &arg(a, 0))?;
    let len = num_of(&arg(a, 1));
    let h = Hof { o, len, cb: Value::Undefined, this: Value::Undefined };
    let mut k = 0.0;
    while k < len {
        if let Some(v) = h.present(vm, k)? {
            let pair = vm.new_array(vec![v, super::number(k + 1.0)]);
            return Ok(Value::Obj(pair));
        }
        k += 1.0;
    }
    vm.type_error("Reduce of empty array with no initial value")
}

macro_rules! wrappers {
    ($($sym:ident = $g:path, [$($a:ident),*];)*) => {
        $(
            #[no_mangle]
            pub unsafe extern "C" fn $sym(vm: *mut Vm $(, $a: u64)*) -> u64 {
                let args = std::mem::ManuallyDrop::new([$(Value::from_bits($a)),*]);
                let g: Generic = $g;
                finish(vm, g(&mut *vm, &*args))
            }
        )*
    };
}

wrappers! {
    ov_tni_p_to_object = to_object, [a];
    ov_tni_p_length_of = len_of, [a];
    ov_tni_p_is_callable = is_callable, [a];
    ov_tni_p_cb_arity = cb_arity, [a, b];
    ov_tni_p_throw_type_error = throw_type_error, [a];
    ov_tni_p_has_dense = has_dense, [a, b];
    ov_tni_p_dense_get = dense_get, [a, b];
    ov_tni_p_dense_read = dense_read, [a, b];
    ov_tni_p_is_empty = is_empty, [a];
    ov_tni_p_has_property = has_property, [a, b];
    ov_tni_p_get = get, [a, b];
    ov_tni_p_create_data_prop = create_data_prop, [a, b, c];
    ov_tni_p_species_create = species_create, [a, b];
    ov_tni_p_new_array = new_array, [a];
    ov_tni_p_to_integer = to_integer, [a];
    ov_tni_p_same_value_zero = svz, [a, b];
    ov_tni_p_str_len = str_len, [a];
    ov_tni_p_str_unit = str_unit, [a, b];
    ov_tni_p_own_get = own_get, [a, b];
    ov_tni_p_install = install, [a, b, c, d];
    ov_tni_p_for_each_from = for_each_from, [a, b, c, d, e];
    ov_tni_p_map_from = map_from, [a, b, c, d, e, f];
    ov_tni_p_filter_from = filter_from, [a, b, c, d, e, f, g];
    ov_tni_p_some_from = some_from, [a, b, c, d, e, f];
    ov_tni_p_find_from = find_from, [a, b, c, d, e, f];
    ov_tni_p_reduce_from = reduce_from, [a, b, c, d, e];
    ov_tni_p_reduce_start = reduce_start, [a, b];
}

macro_rules! table {
    ($($sym:ident, $name:literal, $g:path, [$($p:ident),*], $ret:ident, $eff:expr, $lower:expr;)*) => {
        pub static TABLE: &[Decl] = &[$(mkdecl!($sym, Private, $name, Void, [$($p),*], $ret, $eff, $lower, $sym, Some($g as Generic))),*];
    };
}

table! {
    ov_tni_p_to_object, "__ov_toObject", to_object, [Any], Any, T, l::NONE;
    ov_tni_p_length_of, "__ov_lengthOf", len_of, [Any], Any, J, l::NONE;
    ov_tni_p_is_callable, "__ov_isCallable", is_callable, [Any], Any, P, l::IS_CALLABLE;
    ov_tni_p_cb_arity, "__ov_cbArity", cb_arity, [Any, Any], Any, P, l::NONE;
    ov_tni_p_throw_type_error, "__ov_throwTypeError", throw_type_error, [Any], Any, T, l::NONE;
    ov_tni_p_has_dense, "__ov_hasDense", has_dense, [Any, Any], Any, R, l::HAS_DENSE;
    ov_tni_p_dense_get, "__ov_denseGet", dense_get, [Any, Any], Any, R, l::DENSE_GET;
    ov_tni_p_dense_read, "__ov_denseRead", dense_read, [Any, Any], Any, R, l::DENSE_READ;
    ov_tni_p_is_empty, "__ov_isEmpty", is_empty, [Any], Any, P, l::IS_EMPTY;
    ov_tni_p_has_property, "__ov_hasProperty", has_property, [Any, Any], Any, J, l::NONE;
    ov_tni_p_get, "__ov_get", get, [Any, Any], Any, J, l::NONE;
    ov_tni_p_create_data_prop, "__ov_createDataProp", create_data_prop, [Any, Any, Any], Any, J, l::CREATE_DATA_PROP;
    ov_tni_p_species_create, "__ov_speciesCreate", species_create, [Any, Any], Any, J, l::NONE;
    ov_tni_p_new_array, "__ov_newArray", new_array, [Any], Any, T, l::NONE;
    ov_tni_p_to_integer, "__ov_toIntegerOrInfinity", to_integer, [Any], Any, J, l::NONE;
    ov_tni_p_same_value_zero, "__ov_sameValueZero", svz, [Any, Any], Any, P, l::SAME_VALUE_ZERO;
    ov_tni_p_str_len, "__ov_strLen", str_len, [Any], Any, P, l::STR_LEN;
    ov_tni_p_str_unit, "__ov_strUnit", str_unit, [Any, Any], Any, P, l::STR_UNIT;
    ov_tni_p_own_get, "__ov_ownGet", own_get, [Any, Any], Any, J, l::NONE;
    ov_tni_p_install, "__ov_install", install, [Any, Any, Any, Any], Any, W, l::NONE;
    ov_tni_p_for_each_from, "__ov_forEachFrom", for_each_from, [Any, Any, Any, Any, Any], Any, J, l::NONE;
    ov_tni_p_map_from, "__ov_mapFrom", map_from, [Any, Any, Any, Any, Any, Any], Any, J, l::NONE;
    ov_tni_p_filter_from, "__ov_filterFrom", filter_from, [Any, Any, Any, Any, Any, Any, Any], Any, J, l::NONE;
    ov_tni_p_some_from, "__ov_someFrom", some_from, [Any, Any, Any, Any, Any, Any], Any, J, l::NONE;
    ov_tni_p_find_from, "__ov_findFrom", find_from, [Any, Any, Any, Any, Any, Any], Any, J, l::NONE;
    ov_tni_p_reduce_from, "__ov_reduceFrom", reduce_from, [Any, Any, Any, Any, Any], Any, J, l::NONE;
    ov_tni_p_reduce_start, "__ov_reduceStart", reduce_start, [Any, Any], Any, J, l::NONE;
}
