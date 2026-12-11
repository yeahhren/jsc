use crate::string::JsStr;
use crate::value::{PTR_MASK, TAG_SHIFT, T_SYM};
use std::hash::{Hash, Hasher};
use std::ops::Deref;

pub struct SymbolData {
    pub description: Option<JsStr>,
    pub registered: bool,
    pub private: bool,
}

#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Symbol(u64);

impl Symbol {
    fn make(d: SymbolData) -> Self {
        let p = crate::gc::leaf::alloc(crate::gc::handle::K_SYM, d);
        Self(p as u64 | (T_SYM << TAG_SHIFT))
    }

    #[inline(always)]
    fn raw(&self) -> *const SymbolData {
        ((self.0 & PTR_MASK) + crate::value::BIG_OFF) as *const SymbolData
    }

    #[inline(always)]
    pub fn word(&self) -> u64 {
        self.0
    }

    pub fn new(description: Option<JsStr>) -> Self {
        Self::make(SymbolData { description, registered: false, private: false })
    }

    pub fn private(description: JsStr) -> Self {
        Self::make(SymbolData { description: Some(description), registered: false, private: true })
    }

    pub fn is_private(&self) -> bool {
        self.private
    }

    pub fn registered(description: JsStr) -> Self {
        Self::make(SymbolData { description: Some(description), registered: true, private: false })
    }

    pub fn description(&self) -> Option<&JsStr> {
        self.description.as_ref()
    }
}

pub(crate) unsafe fn trace_cell(p: usize, t: &mut dyn crate::gc::trace::Tracer) {
    let d = &*((p + crate::value::BIG_OFF as usize) as *const SymbolData);
    crate::gc::trace::Trace::trace(&d.description, t);
}

pub(crate) unsafe fn finalize_cell(p: usize) {
    crate::gc::leaf::finalize::<SymbolData>(p);
}

impl Deref for Symbol {
    type Target = SymbolData;

    #[inline(always)]
    fn deref(&self) -> &SymbolData {
        unsafe { &*self.raw() }
    }
}

impl PartialEq for Symbol {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Eq for Symbol {}

impl Hash for Symbol {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.0 & PTR_MASK).hash(state);
    }
}
