#[cfg(feature = "bundler")]
mod bundler;
mod bytes;
mod child;
#[cfg(feature = "pubcrypto")]
mod crypto;
#[cfg(feature = "ffi")]
mod ffi;
#[cfg(feature = "wasm")]
mod wasm;
#[cfg(feature = "ffi")]
pub use ffi::register_builtin_library;
mod http;
mod httpio;
mod net;
pub use net::{try_read_native, try_write_native};
mod reactor;
#[cfg(feature = "sqlite")]
mod sqlite;
pub mod ops;

use crate::builtins::arraybuffer::{byte_length, read_bytes, write_bytes};
use crate::builtins::install_global;
use crate::builtins::typedarray::{allocate_typed, proto_for, view_of, Kind};
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::value::{JsResult, Value, View};
use crate::vm::{ErrorKind, Vm};
use rustc_hash::FxHashMap;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Fault {
    pub kind: u8,
    pub code: String,
    pub message: String,
    pub syscall: String,
    pub path: Option<String>,
    pub errno: i32,
}

impl Fault {
    pub fn new(code: &str, message: impl Into<String>) -> Fault {
        Fault { kind: 0, code: code.to_string(), message: message.into(), syscall: String::new(), path: None, errno: 0 }
    }

    pub fn type_error(message: impl Into<String>) -> Fault {
        Fault { kind: 1, ..Fault::new("ERR_INVALID_ARG_TYPE", message) }
    }

    pub fn range_error(message: impl Into<String>) -> Fault {
        Fault { kind: 2, ..Fault::new("ERR_OUT_OF_RANGE", message) }
    }
}

#[derive(Clone, Debug)]
pub enum Data {
    Undef,
    Bool(bool),
    Num(f64),
    Str(String),
    Bytes(Vec<u8>),
    List(Vec<Data>),
}

impl Data {
    pub fn str(&self) -> Result<&str, Fault> {
        match self {
            Data::Str(s) => Ok(s),
            _ => Err(Fault::type_error("expected a string argument")),
        }
    }

    pub fn num(&self) -> Result<f64, Fault> {
        match self {
            Data::Num(n) => Ok(*n),
            Data::Bool(b) => Ok(*b as u8 as f64),
            _ => Err(Fault::type_error("expected a number argument")),
        }
    }

    pub fn bool(&self) -> bool {
        match self {
            Data::Bool(b) => *b,
            Data::Num(n) => *n != 0.0,
            Data::Str(s) => !s.is_empty(),
            Data::Undef => false,
            _ => true,
        }
    }

    pub fn bytes(&self) -> Result<Vec<u8>, Fault> {
        match self {
            Data::Bytes(b) => Ok(b.clone()),
            Data::Str(s) => Ok(s.as_bytes().to_vec()),
            _ => Err(Fault::type_error("expected a string or byte array argument")),
        }
    }

    pub fn list(&self) -> Result<&[Data], Fault> {
        match self {
            Data::List(l) => Ok(l),
            Data::Undef => Ok(&[]),
            _ => Err(Fault::type_error("expected an array argument")),
        }
    }
}

pub type OpResult = Result<Data, Fault>;
pub type OpFn = fn(&[Data]) -> OpResult;

pub struct Msg {
    pub id: u32,
    pub result: OpResult,
    pub last: bool,
}

enum Slot {
    Promise(Obj, Value),
    Callback { f: Value, refed: bool, ctx: Value },
}

pub struct HostLoop {
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    early: Vec<Msg>,
    slots: FxHashMap<u32, Slot>,
    next: u32,
    exit_hook: Value,
    rejection_hook: Value,
    uncaught_hook: Value,
    rejections: Vec<Obj>,
    weak: std::collections::HashSet<u32>,
    pub io: reactor::Io,
    pub http_names: http::Names,
}

impl Default for HostLoop {
    fn default() -> Self {
        let (tx, rx) = channel();
        HostLoop { tx, rx, early: Vec::new(), slots: FxHashMap::default(), next: 0, exit_hook: Value::Undefined, rejection_hook: Value::Undefined, uncaught_hook: Value::Undefined, rejections: Vec::new(), weak: Default::default(), io: reactor::Io::default(), http_names: http::Names::default() }
    }
}

impl HostLoop {
    pub fn track_rejection(&mut self, p: Obj) {
        self.rejections.push(p);
    }

    pub fn keeps_alive(&self) -> bool {
        self.io.active()
            || self.slots.iter().any(|(id, s)| match s {
            Slot::Promise(..) => !self.weak.contains(id),
            Slot::Callback { refed, .. } => *refed,
        })
    }

    pub fn trace(&self, t: &mut dyn crate::gc::trace::Tracer) {
        use crate::gc::trace::Trace;
        self.exit_hook.trace(t);
        self.rejection_hook.trace(t);
        self.uncaught_hook.trace(t);
        for p in &self.rejections {
            p.trace(t);
        }
        self.io.trace(t);
        self.http_names.trace(t);
        for s in self.slots.values() {
            match s {
                Slot::Promise(p, c) => {
                    p.trace(t);
                    c.trace(t);
                }
                Slot::Callback { f, ctx, .. } => {
                    f.trace(t);
                    ctx.trace(t);
                }
            }
        }
    }
}

type Job = Box<dyn FnOnce() + Send>;

fn pool() -> &'static Mutex<Sender<Job>> {
    static POOL: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    POOL.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        let rx = std::sync::Arc::new(Mutex::new(rx));
        let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(4, 16);
        for i in 0..n {
            let rx = rx.clone();
            let _ = std::thread::Builder::new().name(format!("overture-io-{i}")).spawn(move || loop {
                let job = match rx.lock() {
                    Ok(g) => g.recv(),
                    Err(_) => return,
                };
                match job {
                    Ok(j) => j(),
                    Err(_) => return,
                }
            });
        }
        Mutex::new(tx)
    })
}

pub fn run_blocking(job: impl FnOnce() + Send + 'static) {
    if let Ok(p) = pool().lock() {
        let _ = p.send(Box::new(job));
    }
}

impl Vm {
    pub fn data_value(&mut self, d: Data) -> JsResult<Value> {
        Ok(match d {
            Data::Undef => Value::Undefined,
            Data::Bool(b) => Value::Bool(b),
            Data::Num(n) => Value::Num(n),
            Data::Str(s) => Value::str(&s),
            Data::Bytes(b) => self.u8_value(&b)?,
            Data::List(l) => {
                let mut items = Vec::with_capacity(l.len());
                for x in l {
                    items.push(self.data_value(x)?);
                }
                Value::Obj(self.new_array(items))
            }
        })
    }

    pub fn u8_value(&mut self, bytes: &[u8]) -> JsResult<Value> {
        let proto = proto_for(self, Kind::Uint8);
        let (o, view) = allocate_typed(self, Kind::Uint8, proto, bytes.len())?;
        write_bytes(&view.buffer, 0, bytes);
        Ok(Value::Obj(o))
    }

    pub fn fault_value(&mut self, f: Fault) -> Value {
        let kind = match f.kind {
            1 => ErrorKind::Type,
            2 => ErrorKind::Range,
            _ => ErrorKind::Error,
        };
        let e = self.make_error(kind, &f.message);
        if let Some(o) = e.as_object() {
            if !f.code.is_empty() {
                let _ = self.put(o, "code", Value::str(&f.code));
            }
            if f.errno != 0 {
                let _ = self.put(o, "errno", Value::Num(f.errno as f64));
            }
            if !f.syscall.is_empty() {
                let _ = self.put(o, "syscall", Value::str(&f.syscall));
            }
            if let Some(p) = &f.path {
                let _ = self.put(o, "path", Value::str(p));
            }
        }
        e
    }

    pub fn value_data(&mut self, v: &Value) -> JsResult<Data> {
        Ok(match v.view() {
            View::Undefined | View::Null | View::Empty => Data::Undef,
            View::Bool(b) => Data::Bool(*b),
            View::Num(n) => Data::Num(n),
            View::Str(s) => Data::Str(s.to_rust()),
            View::Obj(o) => {
                if let Some(view) = view_of(o) {
                    let len = view.length_or_zero() * view.kind.size();
                    Data::Bytes(read_bytes(&view.buffer, view.offset, len))
                } else if let Some(n) = byte_length(o) {
                    Data::Bytes(read_bytes(o, 0, n))
                } else if matches!(o.borrow().class, Class::Array) {
                    let len_v = self.get_str(o, "length")?;
                    let n = self.to_number(&len_v)? as usize;
                    let mut out = Vec::with_capacity(n);
                    for i in 0..n {
                        let x = self.get_str(o, &i.to_string())?;
                        out.push(self.value_data(&x)?);
                    }
                    Data::List(out)
                } else {
                    let s = self.to_string(v)?;
                    Data::Str(s.to_rust())
                }
            }
            _ => {
                let s = self.to_string(v)?;
                Data::Str(s.to_rust())
            }
        })
    }

    pub fn host_promise(&mut self, dedicated: bool, work: impl FnOnce() -> OpResult + Send + 'static) -> Value {
        let promise = self.new_promise();
        self.host.next += 1;
        let id = self.host.next;
        self.host.slots.insert(id, Slot::Promise(promise.clone(), self.async_ctx.clone()));
        let tx = self.host.tx.clone();
        let waker = self.host.io.poller();
        let job = move || {
            let result = work();
            let _ = tx.send(Msg { id, result, last: true });
            let _ = waker.notify();
        };
        if dedicated {
            let _ = std::thread::Builder::new().name("overture-net".into()).spawn(job);
        } else {
            run_blocking(job);
        }
        Value::Obj(promise)
    }

    pub fn host_channel(&mut self, callback: Value, refed: bool) -> (u32, Sender<Msg>) {
        self.host.next += 1;
        let id = self.host.next;
        self.host.slots.insert(id, Slot::Callback { f: callback, refed, ctx: self.async_ctx.clone() });
        (id, self.host.tx.clone())
    }

    pub fn host_set_ref(&mut self, p: &Obj, refed: bool) {
        let id = self.host.slots.iter().find_map(|(id, s)| match s {
            Slot::Promise(q, _) if crate::convert::same_value(&Value::Obj(q.clone()), &Value::Obj(p.clone())) => Some(*id),
            _ => None,
        });
        if let Some(id) = id {
            if refed {
                self.host.weak.remove(&id);
            } else {
                self.host.weak.insert(id);
            }
        }
    }

    pub fn host_close(&mut self, id: u32) {
        self.host.weak.remove(&id);
        self.host.slots.remove(&id);
    }

    fn deliver(&mut self, m: Msg) -> JsResult<()> {
        if m.last {
            self.host.weak.remove(&m.id);
        }
        let Some(slot) = (if m.last { self.host.slots.remove(&m.id) } else { None }).or_else(|| match self.host.slots.get(&m.id)? {
            Slot::Callback { f, refed, ctx } => Some(Slot::Callback { f: f.clone(), refed: *refed, ctx: ctx.clone() }),
            Slot::Promise(p, c) => Some(Slot::Promise(p.clone(), c.clone())),
        }) else {
            return Ok(());
        };
        let ctx = match &slot {
            Slot::Promise(_, c) => c.clone(),
            Slot::Callback { ctx, .. } => ctx.clone(),
        };
        let prev = std::mem::replace(&mut self.async_ctx, ctx);
        let out = self.deliver_slot(slot, m.result);
        self.async_ctx = prev;
        out
    }

    fn deliver_slot(&mut self, slot: Slot, result: OpResult) -> JsResult<()> {
        match slot {
            Slot::Promise(p, _) => match result {
                Ok(d) => {
                    let v = self.data_value(d)?;
                    self.resolve_promise(&p, v);
                }
                Err(f) => {
                    let e = self.fault_value(f);
                    self.reject_promise(&p, e);
                }
            },
            Slot::Callback { f, .. } => {
                let args = match result {
                    Ok(d) => vec![Value::Null, self.data_value(d)?],
                    Err(e) => vec![self.fault_value(e)],
                };
                self.call(&f, &Value::Undefined, &args)?;
            }
        }
        self.run_jobs();
        Ok(())
    }

    pub fn check_rejections(&mut self) -> JsResult<()> {
        while !self.host.rejections.is_empty() {
            let batch = crate::gc::root::Rooted::new(std::mem::take(&mut self.host.rejections));
            for i in 0..batch.len() {
                let p = batch[i].clone();
                let (reason, handled) = match crate::promise::promise_state(&p) {
                    Some(crate::promise::State::Rejected(v)) => (v, crate::promise::promise_handled(&p)),
                    _ => continue,
                };
                if handled {
                    continue;
                }
                let hook = self.host.rejection_hook.clone();
                if hook.is_callable() {
                    let r = self.call(&hook, &Value::Undefined, &[reason.clone(), Value::Obj(p.clone())])?;
                    if matches!(r.view(), View::Bool(true)) {
                        self.run_jobs();
                        continue;
                    }
                }
                return Err(reason);
            }
        }
        Ok(())
    }

    pub fn handle_uncaught(&mut self, e: &Value) -> bool {
        let hook = self.host.uncaught_hook.clone();
        if !hook.is_callable() {
            return false;
        }
        match self.call(&hook, &Value::Undefined, &[e.clone()]) {
            Ok(v) => {
                self.run_jobs();
                matches!(v.view(), View::Bool(true))
            }
            Err(_) => false,
        }
    }

    pub fn run_main(&mut self, start: impl FnOnce(&mut Vm) -> JsResult<()>) -> JsResult<()> {
        let mut r = start(self);
        loop {
            let attempt = r.and_then(|_| self.run_event_loop());
            match attempt {
                Err(e) if self.handle_uncaught(&e) => r = Ok(()),
                other => return other,
            }
        }
    }

    pub fn run_exit_hook(&mut self) -> Option<i32> {
        let hook = self.host.exit_hook.clone();
        if !hook.is_callable() {
            return None;
        }
        match self.call(&hook, &Value::Undefined, &[]) {
            Ok(v) => match v.view() {
                View::Num(n) => Some(n as i32),
                _ => None,
            },
            Err(_) => Some(1),
        }
    }

    pub fn stash_host(&mut self) -> bool {
        while let Ok(m) = self.host.rx.try_recv() {
            self.host.early.push(m);
        }
        !self.host.early.is_empty()
    }

    pub fn drain_host(&mut self) -> JsResult<bool> {
        let mut any = false;
        if !self.host.early.is_empty() {
            any = true;
            let mut it = std::mem::take(&mut self.host.early).into_iter();
            while let Some(m) = it.next() {
                if let Err(e) = self.deliver(m) {
                    self.host.early.extend(it);
                    return Err(e);
                }
            }
        }
        while let Ok(m) = self.host.rx.try_recv() {
            any = true;
            self.deliver(m)?;
        }
        Ok(any)
    }

    pub fn wait_host(&mut self, timeout: Option<Duration>) -> JsResult<()> {
        if self.host.io.has_poller() {
            return self.poll_io(timeout);
        }
        if self.drain_host()? {
            return Ok(());
        }
        if timeout == Some(Duration::ZERO) {
            return Ok(());
        }
        if self.host.slots.is_empty() {
            if let Some(t) = timeout {
                std::thread::sleep(t);
            }
            return Ok(());
        }
        let got = match timeout {
            Some(t) => match self.host.rx.recv_timeout(t) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => None,
            },
            None => self.host.rx.recv().ok(),
        };
        if let Some(m) = got {
            self.deliver(m)?;
            self.drain_host()?;
        }
        Ok(())
    }
}

fn io_key(vm: &mut Vm, v: &Value) -> JsResult<u32> {
    let n = vm.to_number(v)?;
    Ok(if n >= 0.0 { n as u32 } else { u32::MAX })
}

fn install_io(vm: &mut Vm, host: &Obj) {
    vm.def_fn(host, "watch", 2, |vm, _, args, _| {
        let id = vm.to_number(&arg(args, 0))? as u32;
        let cb = arg(args, 1);
        let stream = matches!(arg(args, 2).view(), View::Bool(true));
        let src = match net::source(id, "poll") {
            Ok(s) => s,
            Err(f) => return Err(vm.fault_value(f)),
        };
        match vm.io_watch(src, cb, stream) {
            Ok(k) => Ok(Value::Num(k as f64)),
            Err(e) => Err(vm.fault_value(ops::io_fault(&e, "poll", None))),
        }
    });
    vm.def_fn(host, "interest", 2, |vm, _, args, _| {
        let k = io_key(vm, &arg(args, 0))?;
        let m = vm.to_number(&arg(args, 1))? as u8 & (reactor::READ | reactor::WRITE);
        if let Err(e) = vm.host.io.set_interest(k, m) {
            return Err(vm.fault_value(ops::io_fault(&e, "poll", None)));
        }
        Ok(Value::Undefined)
    });
    vm.def_fn(host, "sockWrite", 2, |vm, _, args, _| {
        let k = io_key(vm, &arg(args, 0))?;
        vm.io_send(k, &arg(args, 1))
    });
    vm.def_fn(host, "unwatch", 1, |vm, _, args, _| {
        let k = io_key(vm, &arg(args, 0))?;
        let rx = vm.host.io.rx(k);
        vm.host.io.unwatch(k);
        Ok(Value::Num(rx))
    });
    vm.def_fn(host, "ioDefer", 1, |vm, _, args, _| {
        let k = io_key(vm, &arg(args, 0))?;
        Ok(Value::Bool(vm.host.io.defer_done(k)))
    });
    vm.def_fn(host, "outFlush", 1, |vm, _, args, _| {
        let k = io_key(vm, &arg(args, 0))?;
        Ok(Value::Num(vm.host.io.out_pending(k) as f64))
    });
    vm.def_fn(host, "watchRx", 1, |vm, _, args, _| {
        let k = io_key(vm, &arg(args, 0))?;
        Ok(Value::Num(vm.host.io.rx(k)))
    });
    vm.def_fn(host, "httpMode", 4, |vm, _, args, _| {
        let k = io_key(vm, &arg(args, 0))?;
        let on = matches!(arg(args, 1).view(), View::Bool(true));
        vm.host.io.set_http(k, on, arg(args, 2), arg(args, 3));
        Ok(Value::Undefined)
    });
    vm.def_fn(host, "httpEnd", 7, |vm, _, args, _| vm.http_end(args));
    vm.def_fn(host, "httpHeaders", 1, |vm, _, args, _| {
        let c = arg(args, 0);
        let Some(cap) = http::with_captured(&c, |h| std::mem::take(h)) else {
            return Ok(Value::Obj(vm.new_object()));
        };
        let r = vm.http_headers(&cap);
        http::with_captured(&c, |h| *h = cap);
        r
    });
    vm.def_fn(host, "httpRawHeaders", 1, |vm, _, args, _| {
        let c = arg(args, 0);
        let Some(cap) = http::with_captured(&c, |h| std::mem::take(h)) else {
            return Ok(Value::Obj(vm.new_array(Vec::new())));
        };
        let r = vm.http_raw_headers(&cap);
        http::with_captured(&c, |h| *h = cap);
        Ok(r)
    });
    vm.def_fn(host, "watchRef", 2, |vm, _, args, _| {
        let k = io_key(vm, &arg(args, 0))?;
        let refed = matches!(arg(args, 1).view(), View::Bool(true));
        vm.host.io.set_ref(k, refed);
        Ok(Value::Undefined)
    });
}

pub fn install(vm: &mut Vm) {
    let host = vm.new_object();
    vm.def_fn(&host, "op", 1, |vm, _, args, _| {
        let name = vm.to_string(&arg(args, 0))?.to_rust();
        let Some(f) = ops::lookup(&name) else {
            return vm.type_error(&missing_op(&name));
        };
        let func = vm.native_fn(&name, 0, move |vm, _, args, _| {
            let mut a = Vec::with_capacity(args.len());
            for x in args {
                a.push(vm.value_data(x)?);
            }
            match f(&a) {
                Ok(d) => vm.data_value(d),
                Err(e) => Err(vm.fault_value(e)),
            }
        });
        Ok(Value::Obj(func))
    });
    vm.def_fn(&host, "fn", 1, |vm, _, args, _| {
        let name = vm.to_string(&arg(args, 0))?.to_rust();
        match crate::builtins::stdnative::make(vm, &name) {
            Some(f) => Ok(Value::Obj(f)),
            None => vm.type_error(&format!("unknown host native `{name}`")),
        }
    });
    vm.def_fn(&host, "opAsync", 1, |vm, _, args, _| {
        let name = vm.to_string(&arg(args, 0))?.to_rust();
        let Some(f) = ops::lookup(&name) else {
            return vm.type_error(&missing_op(&name));
        };
        let dedicated = net::is_blocking(&name);
        let func = vm.native_fn(&name, 0, move |vm, _, args, _| {
            let mut a = Vec::with_capacity(args.len());
            for x in args {
                a.push(vm.value_data(x)?);
            }
            Ok(vm.host_promise(dedicated, move || f(&a)))
        });
        Ok(Value::Obj(func))
    });
    vm.def_fn(&host, "setRef", 2, |vm, _, args, _| {
        if let Some(p) = arg(args, 0).as_object().cloned() {
            let refed = matches!(arg(args, 1).view(), View::Bool(true));
            vm.host_set_ref(&p, refed);
        }
        Ok(Value::Undefined)
    });
    vm.def_fn(&host, "getAsyncContext", 0, |vm, _, _, _| Ok(vm.async_ctx.clone()));
    vm.def_fn(&host, "setAsyncContext", 1, |vm, _, args, _| {
        vm.async_ctx = arg(args, 0);
        Ok(Value::Undefined)
    });
    vm.def_fn(&host, "setRejectionHook", 1, |vm, _, args, _| {
        vm.host.rejection_hook = arg(args, 0);
        Ok(Value::Undefined)
    });
    vm.def_fn(&host, "setUncaughtHook", 1, |vm, _, args, _| {
        vm.host.uncaught_hook = arg(args, 0);
        Ok(Value::Undefined)
    });
    vm.def_fn(&host, "setExitHook", 1, |vm, _, args, _| {
        vm.host.exit_hook = arg(args, 0);
        Ok(Value::Undefined)
    });
    vm.def_fn(&host, "inspect", 1, |vm, _, args, _| {
        let v = arg(args, 0);
        let lim = |i: usize, d: usize| match arg(args, i).as_num() {
            Some(n) if n.is_nan() => d,
            Some(n) if n >= usize::MAX as f64 || n.is_infinite() => usize::MAX / 4,
            Some(n) if n >= 0.0 => n as usize,
            _ => d,
        };
        if args.len() > 1 {
            Ok(Value::str(&crate::builtins::inspect_with(vm, &v, lim(1, 2), lim(2, 80), lim(3, 100))))
        } else {
            Ok(Value::str(&crate::builtins::inspect(vm, &v)))
        }
    });
    vm.def_fn(&host, "format", 0, |vm, _, args, _| Ok(Value::str(&crate::builtins::format_log(vm, args))));
    crate::builtins::timers::host_init(vm, &host);
    install_io(vm, &host);
    crate::features::run_host_inits(vm, &host);
    install_global(vm, "__host", Value::Obj(host));
}

fn missing_op(name: &str) -> String {
    match crate::features::module_for_op(name) {
        "" => format!("unknown host operation `{name}`"),
        m => format!("`{name}` needs the `{m}` runtime module, which is not linked into this executable; list it under [runtime] features in overture.toml"),
    }
}

#[cfg(feature = "tls")]
pub fn register_tls() {
    crate::features::register_ops("tls", &[("net.tlsConnect", net::tls_connect as OpFn), ("net.tlsServer", net::tls_server as OpFn)]);
}

#[cfg(feature = "sqlite")]
pub fn register_sqlite() {
    crate::features::register_ops(
        "sqlite",
        &[
            ("sqlite.open", sqlite::open as OpFn),
            ("sqlite.close", sqlite::close as OpFn),
            ("sqlite.exec", sqlite::exec as OpFn),
            ("sqlite.run", sqlite::run as OpFn),
            ("sqlite.query", sqlite::query as OpFn),
            ("sqlite.info", sqlite::info as OpFn),
            ("sqlite.serialize", sqlite::serialize as OpFn),
            ("sqlite.version", sqlite::version as OpFn),
        ],
    );
}

#[cfg(feature = "compress")]
pub fn register_compress() {
    crate::features::register_ops("compress", &[("zlib.run", ops::zlib_run as OpFn), ("zlib.crc32", ops::zlib_crc32 as OpFn)]);
}

#[cfg(feature = "password")]
pub fn register_password() {
    crate::features::register_ops("password", &[("password.hash", ops::password_hash as OpFn), ("password.verify", ops::password_verify as OpFn)]);
}

#[cfg(feature = "pubcrypto")]
pub fn register_pubcrypto() {
    crate::features::register_ops(
        "pubcrypto",
        &[("crypto.aes", crypto::aes as OpFn), ("crypto.ec", crypto::ec as OpFn), ("crypto.ed25519", crypto::ed25519 as OpFn), ("crypto.rsa", crypto::rsa as OpFn)],
    );
}

#[cfg(feature = "bundler")]
pub fn register_bundler() {
    crate::features::register_ops("bundler", &[("bundler.transform", bundler::transform as OpFn), ("bundler.scan", bundler::scan as OpFn), ("bundler.build", bundler::build as OpFn)]);
}

#[cfg(feature = "ffi")]
pub fn register_ffi() {
    crate::features::register_host_init("ffi", ffi::install);
}

#[cfg(feature = "wasm")]
pub fn register_wasm() {
    crate::features::register_host_init("wasm", wasm::install);
}

macro_rules! entry {
    ($feat:literal, $sym:ident, $reg:ident) => {
        #[cfg(feature = $feat)]
        #[no_mangle]
        pub extern "C" fn $sym() {
            $reg();
        }
    };
}

entry!("tls", ov_feature_tls, register_tls);
entry!("sqlite", ov_feature_sqlite, register_sqlite);
entry!("compress", ov_feature_compress, register_compress);
entry!("password", ov_feature_password, register_password);
entry!("pubcrypto", ov_feature_pubcrypto, register_pubcrypto);
entry!("bundler", ov_feature_bundler, register_bundler);
entry!("ffi", ov_feature_ffi, register_ffi);
entry!("wasm", ov_feature_wasm, register_wasm);
