use crate::property::{PropKey, ACCESSOR, ENUMERABLE};
use crate::shape::Shape;
use crate::string::JsStr;
use crate::value::Value;

#[repr(C)]
pub struct Enumerator {
    pub shape: usize,
    pub len: usize,
    pub keys_ptr: *const JsStr,
    pub slots_ptr: *const u32,
    pub direct: bool,
    pub data: bool,
    keys: Box<[JsStr]>,
    names: Box<[Value]>,
    slots: Box<[u32]>,
}

impl Enumerator {
    pub(crate) fn build(shape: &'static Shape) -> Option<Enumerator> {
        let mut keys = Vec::new();
        let mut slots = Vec::new();
        let mut data = true;
        for (i, (k, a)) in shape.keys().iter().zip(shape.attrs()).enumerate() {
            match k {
                PropKey::Index(_) => return None,
                PropKey::Sym(_) => {}
                PropKey::Str(s) => {
                    if a & ENUMERABLE != 0 {
                        keys.push(*s);
                        slots.push(i as u32);
                        if a & ACCESSOR != 0 {
                            data = false;
                        }
                    }
                }
            }
        }
        let direct = slots.len() == shape.len();
        let keys: Box<[JsStr]> = keys.into_boxed_slice();
        let slots: Box<[u32]> = slots.into_boxed_slice();
        let names: Box<[Value]> = keys.iter().map(|k| Value::Str(*k)).collect();
        Some(Enumerator {
            shape: shape.addr(),
            len: keys.len(),
            keys_ptr: keys.as_ptr(),
            slots_ptr: slots.as_ptr(),
            direct,
            data,
            keys,
            names,
            slots,
        })
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline(always)]
    pub fn keys(&self) -> &[JsStr] {
        &self.keys
    }

    #[inline(always)]
    pub fn names(&self) -> &[Value] {
        &self.names
    }

    #[inline(always)]
    pub fn slots(&self) -> &[u32] {
        &self.slots
    }
}
