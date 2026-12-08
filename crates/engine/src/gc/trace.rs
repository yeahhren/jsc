use crate::env::{Env, EnvKind};
use crate::object::{BoundFunc, Class, Closure, ClassField, FuncKind, MappedArgs, NativeFunc, Obj, ObjData, ProxyData};
use crate::property::PropMap;
use crate::value::Value;
use std::any::Any;

pub trait Tracer {
    fn obj(&mut self, o: &Obj);
    fn env(&mut self, e: &Env);
}

pub trait Trace {
    fn trace(&self, t: &mut dyn Tracer);
}

pub trait HostData: Any {
    fn trace(&self, _t: &mut dyn Tracer) {}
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

impl<T: 'static> HostData for std::rc::Rc<T> {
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
        if let Some(o) = self.as_object() {
            t.obj(o);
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
        self.for_each_obj(&mut |o| t.obj(o));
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
            Class::Host(h) => h.trace(t),
            Class::Ordinary
            | Class::Array
            | Class::Error
            | Class::Boolean(_)
            | Class::Number(_)
            | Class::BigInt(_)
            | Class::String(_)
            | Class::Symbol(_)
            | Class::Date(_)
            | Class::Arguments
            | Class::RegExp(_)
            | Class::Namespace(_)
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
