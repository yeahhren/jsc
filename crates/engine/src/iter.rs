use crate::value::View;
use crate::object::Obj;
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

#[derive(Clone)]
pub struct IterRecord {
    pub iter: Value,
    pub next: Value,
}

impl Vm {
    fn array_iter_method(&self, o: &Obj) -> Option<Obj> {
        let ap = &self.intr.array_proto;
        {
            let d = o.borrow();
            if !matches!(d.class, crate::object::Class::Array) || d.props.has_dict() || d.props.named_count() != 1 || !d.proto.as_ref().is_some_and(|p| p.ptr_eq(ap)) {
                return None;
            }
        }
        crate::watch::guard_obj(crate::watch::P_ARRAY_ITER, ap, || PropKey::Sym(self.sym.iterator.clone()))
    }

    pub fn get_iterator(&mut self, v: &Value) -> JsResult<IterRecord> {
        if let View::Obj(o) = v.view() {
            if let Some(m) = self.array_iter_method(o) {
                return self.iterator_from_method(v, &Value::Obj(m));
            }
        } else if let View::Str(s) = v.view() {
            if let Some(iter) = crate::builtins::string::iterator_of(self, s) {
                let next = self.get_v(&iter, &PropKey::name("next"))?;
                return Ok(IterRecord { iter, next });
            }
        }
        let key = PropKey::Sym(self.sym.iterator.clone());
        let method = self.get_v(v, &key)?;
        if !method.is_callable() {
            return self.type_error("object is not iterable");
        }
        self.iterator_from_method(v, &method)
    }

    pub fn iterator_from_method(&mut self, v: &Value, method: &Value) -> JsResult<IterRecord> {
        let iter = self.call(method, v, &[])?;
        if !iter.is_object() {
            return self.type_error("Result of the Symbol.iterator method is not an object");
        }
        let next = self.get_v(&iter, &PropKey::name("next"))?;
        Ok(IterRecord { iter, next })
    }

    pub fn iterator_step(&mut self, rec: &IterRecord) -> JsResult<Option<Value>> {
        if let Some(r) = crate::generator::step_fast(self, &rec.iter, &rec.next) {
            return r;
        }
        if let Some(r) = crate::builtins::array::step_fast(self, &rec.iter, &rec.next) {
            return r;
        }
        if let Some(r) = crate::builtins::string::step_fast(&rec.iter, &rec.next) {
            return r;
        }
        if let Some(r) = crate::builtins::regexp_step_fast(self, &rec.iter, &rec.next) {
            return r;
        }
        let r = self.call(&rec.next, &rec.iter, &[])?;
        let View::Obj(ro) = (&r).view() else {
            return self.type_error("Iterator result is not an object");
        };
        let done = self.get_str(ro, "done")?;
        if done.to_boolean() {
            return Ok(None);
        }
        Ok(Some(self.get_str(ro, "value")?))
    }

    pub fn iterator_close(&mut self, iter: &Value) -> JsResult<()> {
        let ret = self.get_v(iter, &PropKey::name("return"))?;
        if ret.is_nullish() {
            return Ok(());
        }
        let r = self.call(&ret, iter, &[])?;
        if !r.is_object() {
            return self.type_error("Iterator result is not an object");
        }
        Ok(())
    }

    pub fn iterator_close_silent(&mut self, iter: &Value) {
        if let Ok(ret) = self.get_v(iter, &PropKey::name("return")) {
            if !ret.is_nullish() {
                let _ = self.call(&ret, iter, &[]);
            }
        }
    }

    pub fn iterate_to_vec(&mut self, v: &Value) -> JsResult<Vec<Value>> {
        let rec = self.get_iterator(v)?;
        let mut out = crate::gc::root::Rooted::new(Vec::new());
        while let Some(x) = self.iterator_step(&rec)? {
            out.push(x);
        }
        Ok(out.into_inner())
    }

    pub fn create_iter_result(&mut self, value: Value, done: bool) -> Value {
        let o = self.new_object();
        o.borrow_mut().props.init_iter_result(value, done);
        Value::Obj(o)
    }

    pub fn array_like_to_vec(&mut self, o: &Obj) -> JsResult<Vec<Value>> {
        let len = self.get_str(o, "length")?;
        let len = self.to_length(&len)? as u32;
        let mut out = crate::gc::root::Rooted::new(Vec::with_capacity(len as usize));
        for i in 0..len {
            out.push(self.get(o, &PropKey::Index(i))?);
        }
        Ok(out.into_inner())
    }
}
