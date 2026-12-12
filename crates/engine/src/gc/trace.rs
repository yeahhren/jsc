use crate::env::{Env, EnvKind};
use crate::object::{BoundFunc, Class, Closure, ClassField, FuncKind, MappedArgs, NativeFunc, Obj, ObjData, ProxyData};
use crate::property::PropMap;
use crate::value::Value;
use std::any::Any;

pub trait Tracer {
    fn obj(&mut self, o: &Obj);
    fn env(&mut self, e: &Env);
    fn ephemeron(&mut self, key: &Obj, value: &Value);
    fn leaf(&mut self, p: usize);
}

#[inline(always)]
pub fn trace_word(t: &mut dyn Tracer, w: u64) {
    let tag = w >> crate::value::TAG_SHIFT;
    if tag == crate::value::T_OBJ {
        t.obj(unsafe { &*(&w as *const u64 as *const Obj) });
    } else if tag.wrapping_sub(crate::value::T_STR) < 3 {
        let p = (w & crate::value::PTR_MASK) as usize;
        if super::space::contains(p) {
            t.leaf(p);
        }
    }
}

pub trait Trace {
    fn trace(&self, t: &mut dyn Tracer);
}

pub trait HostData: Any {
    fn trace(&self, _t: &mut dyn Tracer) {}
    fn trace_minor(&self, t: &mut dyn Tracer) {
        self.trace(t)
    }
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

impl dyn HostData {
    pub fn is<T: Any>(&self) -> bool {
        self.as_any().is::<T>()
    }

    pub fn downcast_ref<T: Any>(&self) -> Option<&T> {
        self.as_any().downcast_ref::<T>()
    }

    pub fn downcast_mut<T: Any>(&mut self) -> Option<&mut T> {
        self.as_any_mut().downcast_mut::<T>()
    }
}

#[macro_export]
macro_rules! host_leaf {
    ($($t:ty),* $(,)?) => {
        $(impl $crate::gc::trace::HostData for $t {
            fn as_any(&self) -> &dyn std::any::Any { self }
            fn as_any_mut(&mut self) -> &mut dyn std::any::Any { self }
        })*
    };
}

#[macro_export]
macro_rules! host_traced {
    ($t:ty) => {
        impl $crate::gc::trace::HostData for $t {
            fn trace(&self, t: &mut dyn $crate::gc::trace::Tracer) {
                $crate::gc::trace::Trace::trace(self, t)
            }
            fn as_any(&self) -> &dyn std::any::Any { self }
            fn as_any_mut(&mut self) -> &mut dyn std::any::Any { self }
        }
    };
}

pub trait Slots: 'static {
    fn trace_slots(&self, _t: &mut dyn Tracer) {}
}

#[macro_export]
macro_rules! slots_leaf {
    ($($t:ty),* $(,)?) => {
        $(impl $crate::gc::trace::Slots for $t {})*
    };
}

impl<T: Slots> HostData for std::rc::Rc<T> {
    fn trace(&self, t: &mut dyn Tracer) {
        (**self).trace_slots(t)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl Trace for Value {
    #[inline]
    fn trace(&self, t: &mut dyn Tracer) {
        trace_word(t, self.to_bits());
    }
}

impl Trace for crate::symbol::Symbol {
    #[inline]
    fn trace(&self, t: &mut dyn Tracer) {
        trace_word(t, self.word());
    }
}

impl Trace for crate::bigint::BigRef {
    #[inline]
    fn trace(&self, t: &mut dyn Tracer) {
        trace_word(t, self.word());
    }
}

impl Trace for crate::property::PropKey {
    #[inline]
    fn trace(&self, t: &mut dyn Tracer) {
        match self {
            crate::property::PropKey::Index(_) => {}
            crate::property::PropKey::Str(s) => s.trace(t),
            crate::property::PropKey::Sym(s) => s.trace(t),
        }
    }
}

impl Trace for Obj {
    #[inline]
    fn trace(&self, t: &mut dyn Tracer) {
        t.obj(self);
    }
}

impl Trace for Env {
    #[inline]
    fn trace(&self, t: &mut dyn Tracer) {
        t.env(self);
    }
}

impl<T: Trace> Trace for Option<T> {
    #[inline]
    fn trace(&self, t: &mut dyn Tracer) {
        if let Some(x) = self {
            x.trace(t);
        }
    }
}

impl<T: Trace> Trace for Vec<T> {
    fn trace(&self, t: &mut dyn Tracer) {
        for x in self {
            x.trace(t);
        }
    }
}

impl<T: Trace> Trace for [T] {
    fn trace(&self, t: &mut dyn Tracer) {
        for x in self {
            x.trace(t);
        }
    }
}

impl<A: Trace, B: Trace> Trace for (A, B) {
    fn trace(&self, t: &mut dyn Tracer) {
        self.0.trace(t);
        self.1.trace(t);
    }
}

impl Trace for PropMap {
    fn trace(&self, t: &mut dyn Tracer) {
        self.gc_bufs(&mut |b| t.leaf(b));
        self.for_each_cell(&mut |w| trace_word(t, w));
    }
}

impl ObjData {
    pub fn trace_minor(&self, t: &mut dyn Tracer) {
        self.proto.trace(t);
        self.props.gc_bufs(&mut |b| t.leaf(b));
        self.props.for_each_cell_minor(&mut |w| trace_word(t, w));
        match &self.class {
            Class::Promise(p) => p.trace_minor(t),
            Class::Host(h) => HostData::trace_minor(&**h, t),
            c => c.trace(t),
        }
    }
}

impl Trace for ObjData {
    fn trace(&self, t: &mut dyn Tracer) {
        self.proto.trace(t);
        self.props.trace(t);
        self.class.trace(t);
    }
}

impl Trace for Class {
    fn trace(&self, t: &mut dyn Tracer) {
        match self {
            Class::MappedArguments(m) => m.trace(t),
            Class::Function(f) => f.trace(t),
            Class::Proxy(p) => p.trace(t),
            Class::TypedArray(v) | Class::DataView(v) => v.buffer.trace(t),
            Class::Host(h) => HostData::trace(&**h, t),
            Class::Promise(p) => p.trace(t),
            Class::BigInt(b) => b.trace(t),
            Class::String(s) => s.trace(t),
            Class::Symbol(s) => s.trace(t),
            Class::RegExp(r) => r.source.trace(t),
            Class::Namespace(n) => {
                for (k, _) in n.names.iter() {
                    k.trace(t);
                }
            }
            Class::Ordinary
            | Class::Array
            | Class::Error(_)
            | Class::Boolean(_)
            | Class::Number(_)
            | Class::Date(_)
            | Class::Arguments
            | Class::ArrayBuffer(_) => {}
        }
    }
}

impl Trace for FuncKind {
    fn trace(&self, t: &mut dyn Tracer) {
        match self {
            FuncKind::Closure(c) => c.trace(t),
            FuncKind::Native(n) => n.trace(t),
            FuncKind::Bound(b) => b.trace(t),
        }
    }
}

impl Trace for Closure {
    fn trace(&self, t: &mut dyn Tracer) {
        self.env.trace(t);
        self.home.trace(t);
        self.fields.trace(t);
    }
}

impl Trace for ClassField {
    fn trace(&self, t: &mut dyn Tracer) {
        self.key.trace(t);
        self.init.trace(t);
    }
}

impl Trace for NativeFunc {
    fn trace(&self, t: &mut dyn Tracer) {
        self.roots.trace(t);
    }
}

impl Trace for BoundFunc {
    fn trace(&self, t: &mut dyn Tracer) {
        self.target.trace(t);
        self.this.trace(t);
        self.args.trace(t);
    }
}

impl Trace for MappedArgs {
    fn trace(&self, t: &mut dyn Tracer) {
        self.env.trace(t);
    }
}

impl Trace for ProxyData {
    fn trace(&self, t: &mut dyn Tracer) {
        self.target.trace(t);
        self.handler.trace(t);
    }
}

pub fn trace_env_data(d: &crate::env::EnvData, t: &mut dyn Tracer) {
    d.vars.trace(t);
    d.parent.trace(t);
    if let EnvKind::Object(o) = &d.kind {
        o.trace(t);
    }
}

pub struct Leaf<T>(pub T);

impl<T> Trace for Leaf<T> {
    #[inline]
    fn trace(&self, _t: &mut dyn Tracer) {}
}

impl<T> std::ops::Deref for Leaf<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl Trace for () {
    #[inline]
    fn trace(&self, _t: &mut dyn Tracer) {}
}

impl<T: Trace + ?Sized> Trace for std::rc::Rc<T> {
    fn trace(&self, t: &mut dyn Tracer) {
        (**self).trace(t);
    }
}

impl<T: Trace> Trace for std::cell::RefCell<T> {
    fn trace(&self, t: &mut dyn Tracer) {
        if let Ok(b) = self.try_borrow() {
            b.trace(t);
        }
    }
}

impl<T: Trace + ?Sized> Trace for Box<T> {
    fn trace(&self, t: &mut dyn Tracer) {
        (**self).trace(t);
    }
}

impl<T: Trace, S> Trace for std::collections::HashSet<T, S> {
    fn trace(&self, t: &mut dyn Tracer) {
        for x in self {
            x.trace(t);
        }
    }
}

impl<K: Trace, V: Trace, S> Trace for std::collections::HashMap<K, V, S> {
    fn trace(&self, t: &mut dyn Tracer) {
        for (k, v) in self {
            k.trace(t);
            v.trace(t);
        }
    }
}

impl<T: Trace> Trace for std::collections::VecDeque<T> {
    fn trace(&self, t: &mut dyn Tracer) {
        for x in self {
            x.trace(t);
        }
    }
}

impl<A: Trace, B: Trace, C: Trace> Trace for (A, B, C) {
    fn trace(&self, t: &mut dyn Tracer) {
        self.0.trace(t);
        self.1.trace(t);
        self.2.trace(t);
    }
}

impl<A: Trace, B: Trace, C: Trace, D: Trace> Trace for (A, B, C, D) {
    fn trace(&self, t: &mut dyn Tracer) {
        self.0.trace(t);
        self.1.trace(t);
        self.2.trace(t);
        self.3.trace(t);
    }
}

impl Trace for crate::string::JsStr {
    #[inline]
    fn trace(&self, t: &mut dyn Tracer) {
        trace_word(t, self.word());
    }
}

macro_rules! trace_leaf {
    ($($t:ty),*) => {
        $(impl Trace for $t {
            #[inline]
            fn trace(&self, _t: &mut dyn Tracer) {}
        })*
    };
}

trace_leaf!(bool, u8, u16, u32, u64, usize, i32, i64, f64);

impl<T: Trace + ?Sized> Trace for std::mem::ManuallyDrop<T> {
    #[inline]
    fn trace(&self, t: &mut dyn Tracer) {
        (**self).trace(t);
    }
}

impl<T: Trace> Trace for std::cell::Cell<T> {
    #[inline]
    fn trace(&self, t: &mut dyn Tracer) {
        unsafe { (*self.as_ptr()).trace(t) }
    }
}

impl Trace for crate::elems::Elems {
    fn trace(&self, t: &mut dyn Tracer) {
        if let Some(b) = self.gc_buf() {
            t.leaf(b);
        }
        self.for_each_cell(&mut |w| trace_word(t, w));
    }
}

impl Trace for crate::interp::TryHandler {
    fn trace(&self, t: &mut dyn Tracer) {
        self.env.trace(t);
    }
}

impl Trace for crate::interp::Resume {
    fn trace(&self, t: &mut dyn Tracer) {
        match self {
            crate::interp::Resume::Next(v) | crate::interp::Resume::Throw(v) | crate::interp::Resume::Return(v) => v.trace(t),
        }
    }
}

impl Trace for crate::interp::DelegateInput {
    fn trace(&self, t: &mut dyn Tracer) {
        match self {
            crate::interp::DelegateInput::Incoming(r) => r.trace(t),
            crate::interp::DelegateInput::Settled(_, v) => v.trace(t),
        }
    }
}

impl Trace for crate::interp::Delegate {
    fn trace(&self, t: &mut dyn Tracer) {
        if let crate::interp::Delegate::Input(i) = self {
            i.trace(t);
        }
    }
}

impl Trace for crate::interp::Frame {
    fn trace(&self, t: &mut dyn Tracer) {
        self.stack.trace(t);
        self.env.trace(t);
        self.fn_env.trace(t);
        self.handlers.trace(t);
        self.args.trace(t);
        self.retval.trace(t);
        self.func.trace(t);
        self.delegate.trace(t);
    }
}

impl Trace for crate::iter::IterRecord {
    fn trace(&self, t: &mut dyn Tracer) {
        self.iter.trace(t);
        self.next.trace(t);
    }
}

impl Trace for crate::promise::Capability {
    fn trace(&self, t: &mut dyn Tracer) {
        self.promise.trace(t);
        self.resolve.trace(t);
        self.reject.trace(t);
    }
}

impl Trace for crate::promise::Handler {
    fn trace(&self, t: &mut dyn Tracer) {
        match self {
            crate::promise::Handler::Js(v) => v.trace(t),
            crate::promise::Handler::Native(n) | crate::promise::Handler::Resume(n) => n.trace(t),
            crate::promise::Handler::Pass => {}
        }
    }
}

impl Trace for crate::promise::State {
    fn trace(&self, t: &mut dyn Tracer) {
        match self {
            crate::promise::State::Pending => {}
            crate::promise::State::Fulfilled(v) | crate::promise::State::Rejected(v) => v.trace(t),
        }
    }
}
