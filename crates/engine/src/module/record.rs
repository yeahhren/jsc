use crate::value::View;
use super::code::ModuleCode;
use crate::env::Env;
use crate::interp::Frame;
use crate::object::{Class, Obj};
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::gc::trace::{Trace, Tracer};
use crate::vm::Vm;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Unlinked,
    Linking,
    Linked,
    Evaluating,
    Evaluated,
}

#[derive(Clone)]
pub enum Outcome {
    Done,
    Pending(Obj),
    Failed(Value),
}

pub struct Module {
    pub key: Rc<str>,
    pub code: ModuleCode,
    pub status: Cell<Status>,
    pub env: RefCell<Option<Env>>,
    pub frame: RefCell<Option<Frame>>,
    pub deps: RefCell<Vec<Rc<Module>>>,
    pub namespace: RefCell<Option<Obj>>,
    pub deferred_namespace: RefCell<Option<Obj>>,
    pub meta: RefCell<Option<Obj>>,
    pub outcome: RefCell<Option<Outcome>>,
}

#[derive(Clone)]
pub enum Target {
    Slot(Env, usize),
    Namespace(Rc<Module>),
    DeferredNamespace(Rc<Module>),
}

pub struct ImportHost(pub Vec<Target>);

#[derive(Clone)]
pub enum Resolved {
    Binding(Rc<Module>, JsStr),
    Namespace(Rc<Module>),
    Ambiguous,
    NotFound,
}

impl Module {
    pub fn new(key: Rc<str>, code: ModuleCode) -> Rc<Module> {
        Rc::new(Module {
            key,
            code,
            status: Cell::new(Status::Unlinked),
            env: RefCell::new(None),
            frame: RefCell::new(None),
            deps: RefCell::new(Vec::new()),
            namespace: RefCell::new(None),
            deferred_namespace: RefCell::new(None),
            meta: RefCell::new(None),
            outcome: RefCell::new(None),
        })
    }

    pub fn slot_of(&self, name: &JsStr) -> Option<usize> {
        self.code.code.fn_layout.names.iter().rposition(|n| n == name)
    }

    pub fn dep(&self, request: usize) -> Rc<Module> {
        self.deps.borrow()[request].clone()
    }

    pub fn id(self: &Rc<Module>) -> usize {
        Rc::as_ptr(self) as usize
    }
}

impl Resolved {
    pub fn target(&self) -> Option<Target> {
        match self {
            Resolved::Binding(m, local) => {
                let env = m.env.borrow().clone()?;
                let slot = m.slot_of(local)?;
                Some(Target::Slot(env, slot))
            }
            Resolved::Namespace(m) => Some(Target::Namespace(m.clone())),
            _ => None,
        }
    }

    pub fn same(&self, other: &Resolved) -> bool {
        match (self, other) {
            (Resolved::Binding(a, x), Resolved::Binding(b, y)) => Rc::ptr_eq(a, b) && x == y,
            (Resolved::Namespace(a), Resolved::Namespace(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

pub fn read_target(vm: &mut Vm, t: &Target) -> JsResult<Value> {
    match t {
        Target::Slot(env, slot) => {
            let v = env.get(*slot);
            if v.is_empty() {
                return vm.reference_error("Cannot access binding before initialization");
            }
            Ok(v)
        }
        Target::Namespace(m) => Ok(Value::Obj(super::namespace::get(vm, m))),
        Target::DeferredNamespace(m) => Ok(Value::Obj(super::namespace::get_deferred(vm, m))),
    }
}

pub fn read_import(vm: &mut Vm, host: &Value, idx: usize) -> JsResult<Value> {
    let target = match host.view() {
        View::Obj(o) => match &o.borrow().class {
            Class::Host(h) => h.downcast_ref::<ImportHost>().and_then(|h| h.0.get(idx).cloned()),
            _ => None,
        },
        _ => None,
    };
    match target {
        Some(t) => read_target(vm, &t),
        None => vm.reference_error("Cannot access import binding before initialization"),
    }
}

impl Trace for Outcome {
    fn trace(&self, t: &mut dyn Tracer) {
        match self {
            Outcome::Done => {}
            Outcome::Pending(o) => o.trace(t),
            Outcome::Failed(v) => v.trace(t),
        }
    }
}

impl Trace for Module {
    fn trace(&self, t: &mut dyn Tracer) {
        self.env.trace(t);
        self.frame.trace(t);
        self.namespace.trace(t);
        self.deferred_namespace.trace(t);
        self.meta.trace(t);
        self.outcome.trace(t);
    }
}

impl Trace for Target {
    fn trace(&self, t: &mut dyn Tracer) {
        match self {
            Target::Slot(e, _) => e.trace(t),
            Target::Namespace(m) | Target::DeferredNamespace(m) => m.trace(t),
        }
    }
}

impl Trace for ImportHost {
    fn trace(&self, t: &mut dyn Tracer) {
        self.0.trace(t);
    }
}

crate::host_traced!(ImportHost);
