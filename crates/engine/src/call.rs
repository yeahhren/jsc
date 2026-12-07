use crate::value::View;
use crate::object::{Class, FuncKind, NativeFn, Obj};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

enum Plan {
    Native(NativeFn, u32),
    Bound(Obj, Value, Vec<Value>),
    Closure(u32),
    Missing,
}

impl Vm {
    fn plan(&self, f: &Obj) -> Plan {
        match &f.borrow().class {
            Class::Function(k) => match &**k {
                FuncKind::Native(n) => Plan::Native(n.call.clone(), n.realm),
                FuncKind::Bound(b) => Plan::Bound(b.target.clone(), b.this.clone(), b.args.clone()),
                FuncKind::Closure(c) => Plan::Closure(c.realm),
            },
            _ => Plan::Missing,
        }
    }

    pub fn call(&mut self, f: &Value, this: &Value, args: &[Value]) -> JsResult<Value> {
        match f.view() {
            View::Obj(o) => self.call_obj(o, this, args),
            _ => self.type_error("value is not a function"),
        }
    }

    pub fn call_obj(&mut self, f: &Obj, this: &Value, args: &[Value]) -> JsResult<Value> {
        if self.depth >= self.max_depth {
            return self.range_error("Maximum call stack size exceeded");
        }
        let fd = unsafe { &*f.0.data.as_ptr() };
        if let Class::Function(k) = &fd.class {
            match &**k {
                FuncKind::Native(n) if n.realm == self.realm => {
                    self.depth += 1;
                    let r = (n.call)(self, this, args, None);
                    self.depth -= 1;
                    return r;
                }
                FuncKind::Closure(c) if c.realm == self.realm && !c.code.is_class_constructor => {
                    if let Some(ff) = c.code.fast.get() {
                        let ctx = crate::fast::FastCtx {
                            code: &*c.code,
                            env: &c.env,
                            this,
                            func: f,
                            nt: std::ptr::null(),
                        };
                        let mut out = std::mem::MaybeUninit::<Value>::uninit();
                        self.depth += 1;
                        let st = unsafe { ff(self, &ctx, args.as_ptr(), args.len() as u32, out.as_mut_ptr()) };
                        self.depth -= 1;
                        let v = unsafe { out.assume_init() };
                        return if st == 0 { Ok(v) } else { Err(v) };
                    }
                }
                _ => {}
            }
        }
        self.depth += 1;
        let previous = self.realm;
        let r = match self.plan(f) {
            Plan::Native(n, realm) => {
                self.realm_switch(realm);
                n(self, this, args, None)
            }
            Plan::Bound(t, bound_this, mut bound_args) => {
                bound_args.extend_from_slice(args);
                self.call_obj(&t, &bound_this, &bound_args)
            }
            Plan::Closure(realm) => {
                self.realm_switch(realm);
                crate::interp::call_closure(self, f, this, args, None)
            }
            Plan::Missing => {
                if f.is_proxy() {
                    crate::proxy::call(self, f, this, args)
                } else {
                    self.type_error("value is not a function")
                }
            }
        };
        self.realm_switch(previous);
        self.depth -= 1;
        r
    }

    pub fn construct(&mut self, f: &Value, args: &[Value], new_target: Option<&Obj>) -> JsResult<Value> {
        let View::Obj(fo) = f.view() else {
            return self.type_error("value is not a constructor");
        };
        if !fo.is_constructor() {
            return self.type_error("value is not a constructor");
        }
        let nt = new_target.cloned().unwrap_or_else(|| fo.clone());
        if self.depth >= self.max_depth {
            return self.range_error("Maximum call stack size exceeded");
        }
        self.depth += 1;
        let previous = self.realm;
        let r = match self.plan(fo) {
            Plan::Native(n, realm) => {
                self.realm_switch(realm);
                n(self, &Value::Undefined, args, Some(&nt))
            }
            Plan::Bound(t, _, mut bound_args) => {
                bound_args.extend_from_slice(args);
                let nt = if nt.ptr_eq(fo) { t.clone() } else { nt };
                self.construct(&Value::Obj(t), &bound_args, Some(&nt))
            }
            Plan::Closure(realm) => {
                self.realm_switch(realm);
                crate::interp::construct_closure(self, fo, args, &nt, previous)
            }
            Plan::Missing => crate::proxy::construct(self, fo, args, &nt),
        };
        self.realm_switch(previous);
        self.depth -= 1;
        r
    }

    pub fn invoke(&mut self, v: &Value, name: &str, args: &[Value]) -> JsResult<Value> {
        let key = crate::property::PropKey::name(name);
        let f = self.get_v(v, &key)?;
        self.call(&f, v, args)
    }

    pub fn get_method(&mut self, v: &Value, key: &crate::property::PropKey) -> JsResult<Option<Value>> {
        let f = self.get_v(v, key)?;
        if f.is_nullish() {
            return Ok(None);
        }
        if !f.is_callable() {
            return self.type_error("property is not a function");
        }
        Ok(Some(f))
    }
}

pub struct Prepared {
    ff: crate::fast::FastFn,
    code: *const crate::bytecode::FuncCode,
    env: *const Option<crate::env::Env>,
    func: *const Obj,
}

impl Vm {
    pub fn prepare(&self, f: &Obj) -> Option<Prepared> {
        let fd = unsafe { &*f.0.data.as_ptr() };
        let Class::Function(k) = &fd.class else { return None };
        let FuncKind::Closure(c) = &**k else { return None };
        if c.realm != self.realm || c.code.is_class_constructor {
            return None;
        }
        let ff = c.code.fast.get()?;
        Some(Prepared { ff, code: &*c.code, env: &c.env, func: f })
    }

    #[inline(always)]
    pub fn call_prepared(&mut self, p: &Prepared, this: &Value, args: &[Value]) -> JsResult<Value> {
        if self.depth >= self.max_depth {
            return self.range_error("Maximum call stack size exceeded");
        }
        let ctx = crate::fast::FastCtx { code: p.code, env: p.env, this, func: p.func, nt: std::ptr::null() };
        let mut out = std::mem::MaybeUninit::<Value>::uninit();
        self.depth += 1;
        let st = unsafe { (p.ff)(self, &ctx, args.as_ptr(), args.len() as u32, out.as_mut_ptr()) };
        self.depth -= 1;
        let v = unsafe { out.assume_init() };
        if st == 0 {
            Ok(v)
        } else {
            Err(v)
        }
    }
}
