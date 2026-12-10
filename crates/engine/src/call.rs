use crate::value::View;
use crate::object::{Class, FuncKind, NativeFn, Obj};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

const BOUND_INLINE: usize = 8;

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
        let _roots = crate::gc::root::ArgsRoot::new(this, args);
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
                FuncKind::Bound(b) if b.args.len() + args.len() <= BOUND_INLINE => {
                    let target = b.target.clone();
                    let bthis = b.this.clone();
                    let k = b.args.len();
                    let mut buf: [Value; BOUND_INLINE] = std::array::from_fn(|_| Value::Undefined);
                    for (d, s) in buf.iter_mut().zip(b.args.iter().chain(args.iter())) {
                        *d = s.clone();
                    }
                    self.depth += 1;
                    let r = self.call_obj(&target, &bthis, &buf[..k + args.len()]);
                    self.depth -= 1;
                    return r;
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
        let _roots = crate::gc::root::ArgsRoot::args(args);
        if self.depth >= self.max_depth {
            return self.range_error("Maximum call stack size exceeded");
        }
        if let Some(r) = unsafe { crate::fast::construct_fast(self, fo, args, &nt) } {
            return r;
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

#[derive(Clone, Copy)]
pub struct NumCall {
    nf: usize,
    code: usize,
    env: usize,
    func: usize,
    k: usize,
}

impl Prepared {
    pub fn numeric(&self, k: usize) -> Option<NumCall> {
        let code = unsafe { &*self.code };
        let nf = code.num.get();
        if nf == 0 || code.param_count as usize != k || k > 4 {
            return None;
        }
        Some(NumCall { nf, code: self.code as usize, env: self.env as usize, func: unsafe { *(self.func as *const usize) }, k })
    }
}

impl Vm {
    #[inline(always)]
    pub fn call_numeric(&mut self, c: &NumCall, a: &[Value]) -> Option<JsResult<Value>> {
        if a.len() != c.k || self.depth >= self.max_depth {
            return None;
        }
        let mut x = [0f64; 4];
        for (i, v) in a.iter().enumerate() {
            x[i] = v.as_num()?;
        }
        type F0 = unsafe extern "C" fn(*mut Vm, usize, usize, usize) -> f64;
        type F1 = unsafe extern "C" fn(*mut Vm, usize, usize, usize, f64) -> f64;
        type F2 = unsafe extern "C" fn(*mut Vm, usize, usize, usize, f64, f64) -> f64;
        type F3 = unsafe extern "C" fn(*mut Vm, usize, usize, usize, f64, f64, f64) -> f64;
        type F4 = unsafe extern "C" fn(*mut Vm, usize, usize, usize, f64, f64, f64, f64) -> f64;
        let vm = self as *mut Vm;
        self.depth += 1;
        let r = unsafe {
            match c.k {
                0 => std::mem::transmute::<usize, F0>(c.nf)(vm, c.code, c.env, c.func),
                1 => std::mem::transmute::<usize, F1>(c.nf)(vm, c.code, c.env, c.func, x[0]),
                2 => std::mem::transmute::<usize, F2>(c.nf)(vm, c.code, c.env, c.func, x[0], x[1]),
                3 => std::mem::transmute::<usize, F3>(c.nf)(vm, c.code, c.env, c.func, x[0], x[1], x[2]),
                _ => std::mem::transmute::<usize, F4>(c.nf)(vm, c.code, c.env, c.func, x[0], x[1], x[2], x[3]),
            }
        };
        self.depth -= 1;
        if self.nflag == 0 {
            return Some(Ok(Value::Num(r)));
        }
        let fl = self.nflag;
        self.nflag = 0;
        let v = std::mem::replace(&mut self.nret, Value::Undefined);
        Some(if fl == 1 { Err(v) } else { Ok(v) })
    }

    #[inline(always)]
    pub fn call_numeric2(&mut self, c: &NumCall, a: f64, b: f64) -> Option<JsResult<Value>> {
        if c.k != 2 || self.depth >= self.max_depth {
            return None;
        }
        type F2 = unsafe extern "C" fn(*mut Vm, usize, usize, usize, f64, f64) -> f64;
        self.depth += 1;
        let r = unsafe { std::mem::transmute::<usize, F2>(c.nf)(self as *mut Vm, c.code, c.env, c.func, a, b) };
        self.depth -= 1;
        if self.nflag == 0 {
            return Some(Ok(Value::Num(r)));
        }
        let fl = self.nflag;
        self.nflag = 0;
        let v = std::mem::replace(&mut self.nret, Value::Undefined);
        Some(if fl == 1 { Err(v) } else { Ok(v) })
    }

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
        let _roots = crate::gc::root::ArgsRoot::new(this, args);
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
