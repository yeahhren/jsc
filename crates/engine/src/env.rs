use crate::value::View;
use crate::bytecode::ScopeLayout;
use crate::object::Obj;
use crate::value::Value;
use crate::gc::handle::{self, Header, K_ENV, T_ENV};
use std::cell::{Ref, RefCell, RefMut};
use std::num::NonZeroU64;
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

#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Env(NonZeroU64);

#[repr(C)]
struct EnvBox {
    hdr: Header,
    cell: RefCell<EnvData>,
}

impl Env {
    fn alloc(data: EnvData) -> Env {
        unsafe {
            let (payload, idx) = crate::objref::alloc_cell(K_ENV, std::mem::size_of::<EnvBox>());
            (payload as *mut RefCell<EnvData>).write(RefCell::new(data));
            Env(NonZeroU64::new_unchecked(handle::word_of(T_ENV, idx)))
        }
    }

    #[inline(always)]
    pub fn idx(&self) -> u32 {
        self.0.get() as u32
    }

    #[inline(always)]
    pub fn word(&self) -> u64 {
        self.0.get()
    }

    #[inline(always)]
    pub fn from_idx(idx: u32) -> Env {
        Env(unsafe { NonZeroU64::new_unchecked(handle::word_of(T_ENV, idx)) })
    }

    #[inline(always)]
    pub fn cell_ptr(&self) -> *const RefCell<EnvData> {
        unsafe { *handle::base().add(self.idx() as usize) as *const RefCell<EnvData> }
    }

    #[inline(always)]
    pub fn ptr_eq(&self, other: &Env) -> bool {
        self.0 == other.0
    }

    pub fn new(layout: Rc<ScopeLayout>, parent: Option<Env>) -> Env {
        let vars = layout.tdz.iter().map(|t| if *t { Value::Empty } else { Value::Undefined }).collect();
        Env::alloc(EnvData { vars, layout, kind: EnvKind::Declarative, parent })
    }

    pub fn with_object(obj: Obj, parent: Option<Env>) -> Env {
        Env::alloc(EnvData { vars: Vec::new(), layout: ScopeLayout::empty(), kind: EnvKind::Object(obj), parent })
    }

    #[inline(always)]
    pub fn borrow(&self) -> Ref<'_, EnvData> {
        unsafe { (*self.cell_ptr()).borrow() }
    }

    #[inline(always)]
    pub fn borrow_mut(&self) -> RefMut<'_, EnvData> {
        crate::gc::collect::barrier(self.idx());
        unsafe { (*self.cell_ptr()).borrow_mut() }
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
        self.borrow().vars[slot].clone()
    }

    pub fn set(&self, slot: usize, v: Value) {
        self.borrow_mut().vars[slot] = v;

    }

    pub fn copy(&self) -> Env {
        let d = self.borrow();
        Env::alloc(EnvData {
            vars: d.vars.clone(),
            layout: d.layout.clone(),
            kind: match &d.kind {
                EnvKind::Declarative => EnvKind::Declarative,
                EnvKind::Object(o) => EnvKind::Object(*o),
            },
            parent: d.parent,
        })
    }
}
