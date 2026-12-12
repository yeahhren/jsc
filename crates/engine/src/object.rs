use crate::bytecode::FuncCode;
use crate::env::Env;
use crate::property::{Prop, PropKey, PropMap};
use crate::string::JsStr;
use crate::symbol::Symbol;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use crate::datacell::{DataCell, DataMut, DataRef};

use std::hash::{Hash, Hasher};
use std::rc::Rc;

pub type NativeFn = Rc<dyn Fn(&mut Vm, &Value, &[Value], Option<&Obj>) -> JsResult<Value>>;

pub static DDA_SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub struct NativeFunc {
    pub call: NativeFn,
    pub constructor: bool,
    pub realm: u32,
    pub html_dda: bool,
    pub intr: std::cell::Cell<u8>,
    pub fast: std::cell::Cell<usize>,
    pub roots: Option<Rc<dyn crate::gc::trace::Trace>>,
}

pub struct BoundFunc {
    pub target: Obj,
    pub this: Value,
    pub args: Vec<Value>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum ClosureKind {
    Normal,
    Arrow,
    Method,
    ClassConstructor,
    DerivedConstructor,
    Generator,
    Async,
    AsyncGenerator,
    AsyncArrow,
}

pub struct Closure {
    pub code: Rc<FuncCode>,
    pub env: Option<Env>,
    pub home: Option<Obj>,
    pub kind: ClosureKind,
    pub fields: Vec<ClassField>,
    pub realm: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Field,
    Method,
    Getter,
    Setter,
}

#[derive(Clone)]
pub struct ClassField {
    pub key: PropKey,
    pub init: Option<Obj>,
    pub private: bool,
    pub kind: FieldKind,
}

#[repr(u8)]
pub enum FuncKind {
    Closure(Closure),
    Native(NativeFunc),
    Bound(BoundFunc),
}

pub struct FuncBox(std::ptr::NonNull<FuncKind>);

impl FuncBox {
    pub fn new(k: FuncKind) -> FuncBox {
        FuncBox(std::ptr::NonNull::from(Box::leak(Box::new(k))))
    }

    unsafe fn at(p: *mut FuncKind, k: FuncKind) -> FuncBox {
        p.write(k);
        FuncBox(std::ptr::NonNull::new_unchecked((p as usize | 1) as *mut FuncKind))
    }

    #[inline(always)]
    fn ptr(&self) -> *mut FuncKind {
        (self.0.as_ptr() as usize & !1) as *mut FuncKind
    }

    #[inline(always)]
    pub fn is_inline(&self) -> bool {
        self.0.as_ptr() as usize & 1 != 0
    }
}

impl std::ops::Deref for FuncBox {
    type Target = FuncKind;

    #[inline(always)]
    fn deref(&self) -> &FuncKind {
        unsafe { &*self.ptr() }
    }
}

impl std::ops::DerefMut for FuncBox {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut FuncKind {
        unsafe { &mut *self.ptr() }
    }
}

impl Drop for FuncBox {
    fn drop(&mut self) {
        unsafe {
            if self.is_inline() {
                std::ptr::drop_in_place(self.ptr());
            } else {
                drop(Box::from_raw(self.ptr()));
            }
        }
    }
}

pub struct MappedArgs {
    pub env: crate::env::Env,
    pub slots: Vec<Option<u32>>,
}

pub struct ProxyData {
    pub target: Option<Obj>,
    pub handler: Option<Obj>,
}

pub enum Class {
    Ordinary,
    Array,
    Error(Option<Box<crate::stackmap::Trace>>),
    Boolean(bool),
    Number(f64),
    BigInt(crate::bigint::BigRef),
    String(JsStr),
    Symbol(Symbol),
    Date(f64),
    Arguments,
    MappedArguments(Box<MappedArgs>),
    Function(FuncBox),
    Proxy(Box<ProxyData>),
    RegExp(Box<crate::regexp::RegExpData>),
    Namespace(Box<crate::module::namespace::NamespaceData>),
    ArrayBuffer(Box<crate::builtins::arraybuffer::BufferData>),
    TypedArray(Box<crate::builtins::arraybuffer::ViewData>),
    DataView(Box<crate::builtins::arraybuffer::ViewData>),
    Host(Box<dyn crate::gc::trace::HostData>),
    Promise(crate::promise::PromiseData),
}

#[repr(C)]
pub struct ObjData {
    pub proto: Option<Obj>,
    pub props: PropMap,
    pub class: Class,
}

fn default_inline(c: &Class) -> usize {
    match c {
        Class::Ordinary | Class::Arguments => 2,
        Class::Function(_) | Class::Error(_) => 3,
        Class::Array => 1,
        _ => 0,
    }
}

fn is_plain(c: &Class) -> bool {
    matches!(c, Class::Ordinary | Class::Array | Class::Error(_) | Class::Function(_))
}

pub fn named_class(c: &Class) -> bool {
    is_plain(c)
        || matches!(
            c,
            Class::TypedArray(_) | Class::RegExp(_) | Class::Host(_) | Class::Date(_) | Class::Boolean(_) | Class::Number(_) | Class::BigInt(_) | Class::Symbol(_)
        )
}

impl ObjData {
    pub fn set_class(&mut self, class: Class) {
        self.props.plain = is_plain(&class);
        self.props.named = named_class(&class);
        self.props.array = matches!(class, Class::Array);
        let owns = class_owns(&class);
        self.class = class;
        if owns {
            unsafe { crate::gc::mm::note_props(&self.props as *const crate::property::PropMap as usize) };
        }
    }
}

#[inline]
pub fn class_owns(c: &Class) -> bool {
    match c {
        Class::Ordinary | Class::Array | Class::Boolean(_) | Class::Number(_) | Class::Date(_) | Class::Arguments | Class::String(_) | Class::Symbol(_) | Class::BigInt(_) => false,
        Class::Error(t) => t.is_some(),
        _ => true,
    }
}

pub struct ObjCell {
    pub data: DataCell<ObjData>,
}

#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Obj(pub crate::objref::ObjRef);

impl Obj {
    #[inline]
    pub fn new(proto: Option<Obj>, class: Class) -> Obj {
        let n = default_inline(&class);
        Obj::with_inline(proto, class, n)
    }

    #[inline(always)]
    pub fn with_inline(proto: Option<Obj>, class: Class, n: usize) -> Obj {
        let mut props = PropMap::default();
        props.extensible = true;
        props.plain = is_plain(&class);
        props.named = named_class(&class);
        props.array = matches!(class, Class::Array);
        let cell = crate::objref::ObjRef::with_inline(ObjCell { data: DataCell::new(ObjData { proto, props, class }) }, n);
        Obj(cell)
    }

    pub fn array_inline(proto: Option<Obj>, props_n: usize, elems_n: usize) -> Obj {
        let mut props = PropMap::default();
        props.extensible = true;
        props.plain = true;
        props.named = true;
        props.array = true;
        let bytes = elems_n * 8;
        let (cell, extra) = crate::objref::ObjRef::with_inline_extra(ObjCell { data: DataCell::new(ObjData { proto, props, class: Class::Array }) }, props_n, bytes);
        unsafe {
            let d = &mut *cell.data.as_ptr();
            d.props.elems_mut().attach_inline(extra, bytes);
        }
        Obj(cell)
    }

    #[inline]
    pub fn new_function(proto: Option<Obj>, kind: FuncKind) -> Obj {
        Obj::new_function_inline(proto, kind, 3)
    }

    pub fn new_function_inline(proto: Option<Obj>, kind: FuncKind, inline: usize) -> Obj {
        let mut props = PropMap::default();
        props.extensible = true;
        props.plain = true;
        props.named = true;
        let (cell, extra) = crate::objref::ObjRef::with_inline_extra(
            ObjCell { data: DataCell::new(ObjData { proto, props, class: Class::Ordinary }) },
            inline,
            std::mem::size_of::<FuncKind>(),
        );
        unsafe {
            let d = &mut *cell.data.as_ptr();
            std::ptr::write(&mut d.class, Class::Function(FuncBox::at(extra as *mut FuncKind, kind)));
        }
        Obj(cell)
    }

    pub fn borrow(&self) -> DataRef<'_, ObjData> {
        self.0.data.borrow()
    }

    #[inline(always)]
    pub fn borrow_mut(&self) -> DataMut<'_, ObjData> {
        self.0.barrier();
        self.0.data.borrow_mut()
    }

    pub fn ptr_eq(&self, other: &Obj) -> bool {
        crate::objref::ObjRef::ptr_eq(&self.0, &other.0)
    }

    pub fn proto(&self) -> Option<Obj> {
        self.borrow().proto.clone()
    }

    pub fn is_callable(&self) -> bool {
        match &self.borrow().class {
            Class::Function(_) => true,
            Class::Proxy(p) => p.target.as_ref().is_some_and(|t| t.is_callable()),
            _ => false,
        }
    }

    pub fn is_constructor(&self) -> bool {
        match &self.borrow().class {
            Class::Function(f) => match &**f {
                FuncKind::Closure(c) => matches!(
                    c.kind,
                    ClosureKind::Normal | ClosureKind::ClassConstructor | ClosureKind::DerivedConstructor
                ),
                FuncKind::Native(n) => n.constructor,
                FuncKind::Bound(b) => b.target.is_constructor(),
            },
            Class::Proxy(p) => p.target.as_ref().is_some_and(|t| t.is_constructor()),
            _ => false,
        }
    }

    #[inline(always)]
    pub fn is_html_dda(&self) -> bool {
        if !DDA_SEEN.load(std::sync::atomic::Ordering::Relaxed) {
            return false;
        }
        match &self.borrow().class {
            Class::Function(f) => matches!(&**f, FuncKind::Native(n) if n.html_dda),
            _ => false,
        }
    }

    pub fn is_array(&self) -> bool {
        matches!(self.borrow().class, Class::Array)
    }

    pub fn is_proxy(&self) -> bool {
        matches!(self.borrow().class, Class::Proxy(_))
    }

    pub fn is_namespace(&self) -> bool {
        matches!(self.borrow().class, Class::Namespace(_))
    }

    pub fn is_regexp(&self) -> bool {
        matches!(self.borrow().class, Class::RegExp(_))
    }

    pub fn get_own(&self, key: &PropKey) -> Option<Prop> {
        self.borrow().props.get(key).map(|p| p.to_prop())
    }

    pub fn set_raw(&self, key: impl Into<PropKey>, value: Value, flags: u8) {
        self.borrow_mut().props.insert(key.into(), Prop::data(value, flags));
    }

    #[inline(always)]
    pub fn id(&self) -> usize {
        self.0.addr()
    }
}

impl PartialEq for Obj {
    fn eq(&self, other: &Self) -> bool {
        self.ptr_eq(other)
    }
}

impl Eq for Obj {}

impl Hash for Obj {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id().hash(state);
    }
}
