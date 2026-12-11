mod array_buffer;
mod shared;

use crate::value::View;
use crate::builtins::typedarray::Kind;
use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, CONFIGURABLE};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub const MAX_BYTE_LENGTH: usize = 1 << 32;

pub struct BufferData {
    pub bytes: Vec<u8>,
    pub max: Option<usize>,
    pub detached: bool,
    pub shared: bool,
    pub immutable: bool,
    pub foreign: bool,
    pub untransferable: bool,
}

impl BufferData {
    pub fn release_bytes(&mut self) {
        let old = std::mem::take(&mut self.bytes);
        if self.foreign {
            std::mem::forget(old);
        }
    }
}

impl Drop for BufferData {
    fn drop(&mut self) {
        self.release_bytes();
    }
}

#[derive(Clone)]
#[repr(C)]
pub struct ViewData {
    pub kind: Kind,
    pub fast_w: bool,
    pub fast_epoch: u64,
    pub fast_ptr: usize,
    pub fast_len: usize,
    pub buffer: Obj,
    pub offset: usize,
    pub length: Option<usize>,
}

impl ViewData {
    pub fn new(kind: Kind, buffer: Obj, offset: usize, length: Option<usize>) -> ViewData {
        ViewData { kind, fast_w: false, fast_epoch: u64::MAX, fast_ptr: 0, fast_len: 0, buffer, offset, length }
    }

    pub fn length(&self) -> Option<usize> {
        let buf_len = byte_length(&self.buffer)?;
        let size = self.kind.size();
        match self.length {
            None if self.offset > buf_len => None,
            None => Some((buf_len - self.offset) / size),
            Some(n) if self.offset + n * size > buf_len => None,
            Some(n) => Some(n),
        }
    }

    pub fn length_or_zero(&self) -> usize {
        self.length().unwrap_or(0)
    }
}

pub fn with_buffer<R>(buf: &Obj, f: impl FnOnce(&mut BufferData) -> R) -> Option<R> {
    let mut d = buf.borrow_mut();
    match &mut d.class {
        Class::ArrayBuffer(b) => Some(f(b)),
        _ => None,
    }
}

pub fn is_buffer(v: &Value) -> bool {
    matches!(v.view(), View::Obj(o) if matches!(o.borrow().class, Class::ArrayBuffer(_)))
}

pub fn is_shared(buf: &Obj) -> bool {
    with_buffer(buf, |b| b.shared).unwrap_or(false)
}

pub fn is_immutable(buf: &Obj) -> bool {
    with_buffer(buf, |b| b.immutable).unwrap_or(false)
}

pub fn is_fixed_length(buf: &Obj) -> bool {
    with_buffer(buf, |b| b.max.is_none()).unwrap_or(true)
}

pub fn byte_length(buf: &Obj) -> Option<usize> {
    with_buffer(buf, |b| if b.detached { None } else { Some(b.bytes.len()) }).flatten()
}

pub fn read_bytes(buf: &Obj, start: usize, len: usize) -> Vec<u8> {
    with_buffer(buf, |b| b.bytes.get(start..start + len).map(|s| s.to_vec())).flatten().unwrap_or_default()
}

pub fn write_bytes(buf: &Obj, start: usize, data: &[u8]) {
    with_buffer(buf, |b| {
        if let Some(dst) = b.bytes.get_mut(start..start + data.len()) {
            dst.copy_from_slice(data);
        }
    });
}

pub fn to_index(vm: &mut Vm, v: &Value) -> JsResult<usize> {
    let n = vm.to_integer_or_infinity(v)?;
    if !(0.0..=9007199254740991.0).contains(&n) {
        return vm.range_error("Invalid index: must be a non-negative safe integer");
    }
    Ok(n as usize)
}

pub fn create_bytes(vm: &mut Vm, len: usize) -> JsResult<Vec<u8>> {
    if len > MAX_BYTE_LENGTH {
        return vm.range_error("Array buffer allocation failed");
    }
    let mut bytes = Vec::new();
    if bytes.try_reserve_exact(len).is_err() {
        return vm.range_error("Array buffer allocation failed");
    }
    bytes.resize(len, 0);
    Ok(bytes)
}

pub fn allocate(vm: &mut Vm, proto: Obj, len: usize, max: Option<usize>, shared: bool) -> JsResult<Obj> {
    let bytes = create_bytes(vm, len)?;
    let data = BufferData { bytes, max, detached: false, shared, immutable: false, foreign: false, untransferable: false };
    Ok(Obj::new(Some(proto), Class::ArrayBuffer(Box::new(data))))
}

pub fn allocate_default(vm: &mut Vm, len: usize) -> JsResult<Obj> {
    let proto = buffer_proto(vm);
    allocate(vm, proto, len, None, false)
}

pub fn buffer_proto(vm: &Vm) -> Obj {
    match &vm.intr.abuf_proto {
        Some(p) => p.clone(),
        None => vm.intr.protos.get("ArrayBuffer.prototype").cloned().unwrap_or_else(|| vm.intr.object_proto.clone()),
    }
}

pub fn clone_buffer(vm: &mut Vm, src: &Obj, offset: usize, len: usize) -> JsResult<Obj> {
    let target = allocate_default(vm, len)?;
    let data = read_bytes(src, offset, len);
    write_bytes(&target, 0, &data);
    Ok(target)
}

pub fn detach(vm: &mut Vm, v: &Value) -> JsResult<()> {
    let View::Obj(o) = v.view() else {
        return vm.type_error("not an ArrayBuffer");
    };
    let ok = with_buffer(o, |b| {
        if b.shared || b.immutable || b.foreign || b.untransferable {
            return false;
        }
        b.release_bytes();
        b.detached = true;
        crate::builtins::typedarray::direct::bump_epoch();
        true
    });
    match ok {
        Some(true) => Ok(()),
        _ => vm.type_error("not an ArrayBuffer"),
    }
}

pub fn wrap_foreign(vm: &Vm, ptr: *mut u8, len: usize) -> Obj {
    let bytes = unsafe { Vec::from_raw_parts(ptr, len, len) };
    let data = BufferData { bytes, max: None, detached: false, shared: false, immutable: false, foreign: true, untransferable: false };
    Obj::new(Some(buffer_proto(vm)), Class::ArrayBuffer(Box::new(data)))
}

pub fn detach_foreign(buf: &Obj) {
    with_buffer(buf, |b| {
        b.release_bytes();
        b.detached = true;
    });
    crate::builtins::typedarray::direct::bump_epoch();
}

pub fn def_getter(
    vm: &mut Vm,
    target: &Obj,
    key: PropKey,
    name: &str,
    f: impl Fn(&mut Vm, &Value) -> JsResult<Value> + 'static,
) {
    let getter = vm.native_fn(&format!("get {name}"), 0, move |vm, this, _, _| f(vm, this));
    target.borrow_mut().props.insert(key, Prop::accessor(Some(getter), None, CONFIGURABLE));
}

pub fn def_species(vm: &mut Vm, ctor: &Obj) {
    let key = PropKey::Sym(vm.sym.species.clone());
    def_getter(vm, ctor, key, "[Symbol.species]", |_, this| Ok(this.clone()));
}

pub fn def_tag(vm: &mut Vm, proto: &Obj, tag: &str) {
    let key = PropKey::Sym(vm.sym.to_string_tag.clone());
    proto.borrow_mut().props.insert(key, Prop::data(Value::str(tag), CONFIGURABLE));
}

pub fn init(vm: &mut Vm) {
    array_buffer::init(vm);
    shared::init(vm);
}
