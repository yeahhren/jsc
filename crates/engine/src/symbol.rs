use crate::string::JsStr;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

pub struct SymbolData {
    pub description: Option<JsStr>,
    pub registered: bool,
    pub private: bool,
}

#[derive(Clone)]
pub struct Symbol(pub Rc<SymbolData>);

impl Symbol {
    pub fn new(description: Option<JsStr>) -> Self {
        Self(Rc::new(SymbolData { description, registered: false, private: false }))
    }

    pub fn private(description: JsStr) -> Self {
        Self(Rc::new(SymbolData { description: Some(description), registered: false, private: true }))
    }

    pub fn is_private(&self) -> bool {
        self.0.private
    }

    pub fn registered(description: JsStr) -> Self {
        Self(Rc::new(SymbolData { description: Some(description), registered: true, private: false }))
    }

    pub fn description(&self) -> Option<&JsStr> {
        self.0.description.as_ref()
    }
}

impl PartialEq for Symbol {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Symbol {}

impl Hash for Symbol {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (Rc::as_ptr(&self.0) as usize).hash(state);
    }
}
