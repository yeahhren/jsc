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

    #[inline(always)]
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

    #[inline(always)]
    pub fn read_at(&self, hops: usize, slot: usize) -> Value {
        if hops == 0 {
            return self.get(slot);
        }
        self.ancestor(hops).get(slot)
    }

    pub fn write_at(&self, hops: usize, slot: usize, v: Value) -> bool {
        if hops == 0 {
            return self.write_initialized(slot, v);
        }
        self.ancestor(hops).write_initialized(slot, v)
    }

    fn write_initialized(&self, slot: usize, v: Value) -> bool {
        let mut d = self.borrow_mut();
        let cell = &mut d.vars[slot];
        if cell.is_empty() {
            return false;
        }
        *cell = v;
        true
    }

    #[inline(always)]
    pub fn get(&self, slot: usize) -> Value {
        match &self.borrow().vars[slot] {
            Value::Num(n) => Value::Num(*n),
            other => other.clone(),
        }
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
