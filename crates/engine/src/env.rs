use crate::bytecode::ScopeLayout;
use crate::object::Obj;
use crate::value::Value;
use std::cell::{Ref, RefCell, RefMut};
use std::rc::Rc;

pub enum EnvKind {
    Declarative,
    Object(Obj),
}

pub struct EnvData {
    pub vars: Vec<Value>,
    pub layout: Rc<ScopeLayout>,
    pub kind: EnvKind,
    pub parent: Option<Env>,
}

#[derive(Clone)]
pub struct Env(pub Rc<RefCell<EnvData>>);

impl Env {
    pub fn new(layout: Rc<ScopeLayout>, parent: Option<Env>) -> Env {
        let vars = layout.tdz.iter().map(|t| if *t { Value::Empty } else { Value::Undefined }).collect();
        Env(Rc::new(RefCell::new(EnvData { vars, layout, kind: EnvKind::Declarative, parent })))
    }

    pub fn with_object(obj: Obj, parent: Option<Env>) -> Env {
        Env(Rc::new(RefCell::new(EnvData {
            vars: Vec::new(),
            layout: ScopeLayout::empty(),
            kind: EnvKind::Object(obj),
            parent,
        })))
    }

    pub fn borrow(&self) -> Ref<'_, EnvData> {
        self.0.borrow()
    }

    pub fn borrow_mut(&self) -> RefMut<'_, EnvData> {
        self.0.borrow_mut()
    }

    pub fn parent(&self) -> Option<Env> {
        self.borrow().parent.clone()
    }

    pub fn ancestor(&self, hops: usize) -> Env {
        let mut env = self.clone();
        for _ in 0..hops {
            let next = env.parent().expect("scope chain shorter than compiled depth");
            env = next;
        }
        env
    }

    pub fn get(&self, slot: usize) -> Value {
        self.borrow().vars[slot].clone()
    }

    pub fn set(&self, slot: usize, v: Value) {
        self.borrow_mut().vars[slot] = v;
    }

    pub fn copy(&self) -> Env {
        let d = self.borrow();
        Env(Rc::new(RefCell::new(EnvData {
            vars: d.vars.clone(),
            layout: d.layout.clone(),
            kind: match &d.kind {
                EnvKind::Declarative => EnvKind::Declarative,
                EnvKind::Object(o) => EnvKind::Object(o.clone()),
            },
            parent: d.parent.clone(),
        })))
    }
}
