use super::httpio::{Fed, HttpState};
use super::net::Source;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use polling::{Event, Events, Poller};
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

pub const READ: u8 = 1;
pub const WRITE: u8 = 2;
const EOF: u8 = 4;
const FAIL: u8 = 8;
const DONE: u8 = 32;
const RBUF: usize = 512 * 1024;
const REPEAT: usize = if cfg!(windows) { 1 } else { 10 };
const OUT_CAP: usize = 64 * 1024;

pub enum Route {
    Direct,
    Queued,
    Blocked,
}

struct Watch {
    src: Option<Source>,
    cb: Value,
    ctx: Value,
    mask: u8,
    refed: bool,
    stream: bool,
    gen: u32,
    http_on: bool,
    http: Option<Box<HttpState>>,
    hcb: Value,
    hthis: Value,
    rx: f64,
    armed: u8,
    batch: bool,
    out: Vec<u8>,
}

impl Watch {
    fn alive(&self) -> bool {
        self.src.is_some() && self.refed && self.mask != 0
    }
}

#[derive(Default)]
pub struct Io {
    poller: Option<Arc<Poller>>,
    watches: Vec<Watch>,
    free: Vec<u32>,
    retired: Vec<u32>,
    events: Option<Events>,
    ready: Vec<(u32, u8)>,
    active: usize,
    rbuf: Vec<u8>,
    pub wbuf: Vec<u8>,
    pub cork: Vec<u8>,
    gen: u32,
    kicked: Vec<u32>,
    later: Vec<(u32, u32)>,
    pub date: super::http::DateCache,
}

fn event(key: u32, mask: u8) -> Event {
    Event::new(key as usize, mask & READ != 0, mask & WRITE != 0)
}

impl Io {
    pub fn poller(&mut self) -> Arc<Poller> {
        self.poller.get_or_insert_with(|| Arc::new(Poller::new().expect("poller"))).clone()
    }

    pub fn has_poller(&self) -> bool {
        self.poller.is_some()
    }

    pub fn active(&self) -> bool {
        self.active > 0 || !self.later.is_empty()
    }

    pub fn defer_done(&mut self, key: u32) -> bool {
        match self.watches.get(key as usize) {
            Some(w) if w.src.is_some() => {
                self.later.push((key, w.gen));
                true
            }
            _ => false,
        }
    }

    pub fn trace(&self, t: &mut dyn crate::gc::trace::Tracer) {
        use crate::gc::trace::Trace;
        for w in &self.watches {
            w.cb.trace(t);
            w.ctx.trace(t);
            w.hcb.trace(t);
            w.hthis.trace(t);
        }
    }

    fn update<R>(&mut self, key: u32, f: impl FnOnce(&mut Watch) -> R) -> Option<R> {
        let w = self.watches.get_mut(key as usize)?;
        w.src.as_ref()?;
        let before = w.alive();
        let r = f(w);
        let after = w.alive();
        if before != after {
            if after {
                self.active += 1;
            } else {
                self.active -= 1;
            }
        }
        Some(r)
    }

    pub fn watch(&mut self, src: Source, cb: Value, ctx: Value, stream: bool) -> std::io::Result<u32> {
        let poller = self.poller();
        let key = match self.free.pop() {
            Some(k) => k,
            None => {
                self.watches.push(Watch { src: None, cb: Value::Undefined, ctx: Value::Undefined, mask: 0, refed: true, stream: false, gen: 0, http_on: false, http: None, hcb: Value::Undefined, hthis: Value::Undefined, rx: 0.0, armed: 0, batch: false, out: Vec::new() });
                (self.watches.len() - 1) as u32
            }
        };
        if let Err(e) = src.add_level(&poller, event(key, 0)) {
            self.free.push(key);
            return Err(e);
        }
        let stream = stream && matches!(src, Source::Stream(_));
        self.gen = self.gen.wrapping_add(1);
        self.watches[key as usize] = Watch { src: Some(src), cb, ctx, mask: 0, refed: true, stream, gen: self.gen, http_on: false, http: None, hcb: Value::Undefined, hthis: Value::Undefined, rx: 0.0, armed: 0, batch: false, out: Vec::new() };
        Ok(key)
    }

    pub fn set_interest(&mut self, key: u32, mask: u8) -> std::io::Result<()> {
        let Some(poller) = self.poller.clone() else {
            return Ok(());
        };
        let mut kick = false;
        let r = self.update(key, |w| {
            if w.mask == mask {
                return Ok(());
            }
            if mask & READ != 0 && w.mask & READ == 0 && w.http.as_ref().is_some_and(|h| !h.pending.is_empty()) {
                kick = true;
            }
            w.mask = mask;
            let eff = mask | if w.out.is_empty() { 0 } else { WRITE };
            if eff == w.armed {
                return Ok(());
            }
            w.armed = eff;
            w.src.as_ref().map(|s| s.modify_level(&poller, event(key, eff))).unwrap_or(Ok(()))
        });
        if kick {
            self.kicked.push(key);
        }
        r.unwrap_or(Ok(()))
    }

    pub fn stream_of(&self, key: u32) -> Option<Arc<super::net::Conn>> {
        match self.watches.get(key as usize).and_then(|w| w.src.as_ref()) {
            Some(Source::Stream(c)) => Some(c.clone()),
            _ => None,
        }
    }

    pub fn set_http(&mut self, key: u32, on: bool, cb: Value, this: Value) {
        if let Some(w) = self.watches.get_mut(key as usize) {
            if w.src.is_some() && w.stream {
                if w.http_on != on {
                    w.http_on = on;
                    w.http = if on { Some(Box::default()) } else { None };
                }
                if on {
                    w.hcb = cb;
                    w.hthis = this;
                } else {
                    w.hcb = Value::Undefined;
                    w.hthis = Value::Undefined;
                }
            }
        }
    }

    fn rearm(&mut self, key: u32) {
        let Some(poller) = self.poller.clone() else {
            return;
        };
        if let Some(w) = self.watches.get_mut(key as usize) {
            let eff = w.mask | if w.out.is_empty() { 0 } else { WRITE };
            if eff != w.armed {
                if let Some(s) = w.src.as_ref() {
                    if s.modify_level(&poller, event(key, eff)).is_ok() {
                        w.armed = eff;
                    }
                }
            }
        }
    }

    fn flush_out(&mut self, key: u32) -> std::io::Result<bool> {
        let Some(w) = self.watches.get_mut(key as usize) else {
            return Ok(true);
        };
        if w.out.is_empty() {
            return Ok(true);
        }
        let Some(Source::Stream(c)) = &w.src else {
            w.out.clear();
            return Ok(true);
        };
        let r = match c.send_nb(&w.out) {
            Ok(n) => {
                w.out.drain(..n);
                Ok(w.out.is_empty())
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(false),
            Err(e) => {
                w.out.clear();
                Err(e)
            }
        };
        if w.out.capacity() > OUT_CAP * 4 && w.out.is_empty() {
            w.out = Vec::new();
        }
        r
    }

    pub fn route(&mut self, key: u32, len: usize) -> Route {
        let Some(w) = self.watches.get_mut(key as usize) else {
            return Route::Direct;
        };
        if !w.batch {
            return if w.out.is_empty() { Route::Direct } else { Route::Blocked };
        }
        if w.out.len() + len > OUT_CAP {
            if !w.out.is_empty() {
                match self.flush_out(key) {
                    Ok(true) => {}
                    Ok(false) => {
                        self.watches[key as usize].batch = false;
                        self.rearm(key);
                        return Route::Blocked;
                    }
                    Err(_) => {
                        self.watches[key as usize].batch = false;
                        return Route::Direct;
                    }
                }
            }
            if len >= OUT_CAP {
                return Route::Direct;
            }
        }
        Route::Queued
    }

    pub fn outbox(&mut self, key: u32) -> &mut Vec<u8> {
        &mut self.watches[key as usize].out
    }

    pub fn out_pending(&mut self, key: u32) -> usize {
        match self.flush_out(key) {
            Ok(true) | Err(_) => {
                self.rearm(key);
                0
            }
            Ok(false) => {
                self.rearm(key);
                self.watches[key as usize].out.len()
            }
        }
    }

    fn end_batch(&mut self, key: u32, gen: u32) -> Option<std::io::Error> {
        match self.watches.get_mut(key as usize) {
            Some(w) if w.gen == gen && w.src.is_some() => w.batch = false,
            _ => return None,
        }
        let r = self.flush_out(key);
        self.rearm(key);
        r.err()
    }

    pub fn rx(&self, key: u32) -> f64 {
        match self.watches.get(key as usize) {
            Some(w) if w.src.is_some() => w.rx,
            _ => 0.0,
        }
    }

    pub fn set_ref(&mut self, key: u32, refed: bool) {
        self.update(key, |w| w.refed = refed);
    }

    pub fn unwatch(&mut self, key: u32) {
        let Some(poller) = self.poller.clone() else {
            return;
        };
        let Some(src) = self.update(key, |w| {
            w.mask = 0;
            w.src.take()
        }) else {
            return;
        };
        let w = &mut self.watches[key as usize];
        w.cb = Value::Undefined;
        w.ctx = Value::Undefined;
        let mut out = std::mem::take(&mut w.out);
        w.batch = false;
        w.armed = 0;
        if !out.is_empty() {
            if let Some(Source::Stream(c)) = &src {
                match c.send_nb(&out) {
                    Ok(n) if n >= out.len() => {}
                    Ok(n) => {
                        out.drain(..n);
                        c.drain_close(out);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => c.drain_close(out),
                    Err(_) => {}
                }
            }
        }
        w.http_on = false;
        w.http = None;
        w.hcb = Value::Undefined;
        w.hthis = Value::Undefined;
        if let Some(s) = src {
            let _ = s.delete(&poller);
        }
        self.retired.push(key);
    }
}

impl Vm {
    pub fn io_watch(&mut self, src: Source, cb: Value, stream: bool) -> std::io::Result<u32> {
        let ctx = self.async_ctx.clone();
        self.host.io.watch(src, cb, ctx, stream)
    }

    pub fn io_send(&mut self, key: u32, data: &Value) -> JsResult<Value> {
        let (bytes, text): (&[u8], bool) = match crate::builtins::stdnative::bytes_of(data) {
            Some(b) => (b, false),
            None => {
                let s = match data.view() {
                    crate::value::View::Str(x) => x.clone(),
                    _ => self.to_string(data)?,
                };
                let w = &mut self.host.io.wbuf;
                w.clear();
                crate::builtins::stdnative::codec::utf8_encode_into(&s.units(), w);
                (unsafe { std::slice::from_raw_parts(w.as_ptr(), w.len()) }, true)
            }
        };
        if !matches!(self.host.io.watches.get(key as usize).and_then(|w| w.src.as_ref()), Some(Source::Stream(_))) {
            return Err(self.fault_value(super::net::bad_fd("write")));
        }
        if bytes.is_empty() {
            return Ok(Value::Num(if text { -1.0 } else { 0.0 }));
        }
        let len = bytes.len();
        match self.host.io.route(key, len) {
            Route::Direct => {}
            Route::Queued => {
                self.host.io.outbox(key).extend_from_slice(bytes);
                return Ok(Value::Num(if text { -(len as f64) - 1.0 } else { len as f64 }));
            }
            Route::Blocked => return Ok(Value::Num(0.0)),
        }
        let Some(Source::Stream(conn)) = self.host.io.watches.get(key as usize).and_then(|w| w.src.as_ref()) else {
            return Err(self.fault_value(super::net::bad_fd("write")));
        };
        match conn.send_nb(bytes) {
            Ok(n) if text && n == bytes.len() => Ok(Value::Num(-(n as f64) - 1.0)),
            Ok(n) => Ok(Value::Num(n as f64)),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(Value::Num(0.0)),
            Err(e) => Err(self.fault_value(super::net::net_fault(&e, "write"))),
        }
    }

    pub fn poll_io(&mut self, timeout: Option<Duration>) -> JsResult<()> {
        let Some(poller) = self.host.io.poller.clone() else {
            return Ok(());
        };
        let delivered = self.drain_host()?;
        let timeout = if delivered || !self.host.io.kicked.is_empty() || !self.host.io.later.is_empty() { Some(Duration::ZERO) } else { timeout };
        let mut events = self.host.io.events.take().unwrap_or_else(|| Events::with_capacity(NonZeroUsize::new(1024).unwrap()));
        events.clear();
        let _ = poller.wait(&mut events, timeout);
        let mut ready = std::mem::take(&mut self.host.io.ready);
        ready.clear();
        for ev in events.iter() {
            let f = (ev.readable as u8) | ((ev.writable as u8) << 1);
            if f != 0 {
                ready.push((ev.key as u32, f));
            }
        }
        self.host.io.events = Some(events);
        let kicked = std::mem::take(&mut self.host.io.kicked);
        for k in kicked {
            if !ready.iter().any(|r| r.0 == k && r.1 & READ != 0) {
                ready.push((k, 16));
            }
        }
        let mut out = self.run_later();
        for &(key, f) in ready.iter() {
            if out.is_err() {
                break;
            }
            if let Err(e) = self.dispatch_io(key, f) {
                out = Err(e);
                break;
            }
        }
        if out.is_ok() {
            out = self.run_later();
        }
        self.host.io.ready = ready;
        let io = &mut self.host.io;
        io.free.append(&mut io.retired);
        out?;
        self.drain_host()?;
        Ok(())
    }

    fn run_later(&mut self) -> JsResult<()> {
        while !self.host.io.later.is_empty() {
            let later = std::mem::take(&mut self.host.io.later);
            for (key, gen) in later {
                let Some(w) = self.host.io.watches.get(key as usize) else {
                    continue;
                };
                if w.gen != gen || w.src.is_none() {
                    continue;
                }
                let (cb, ctx) = (w.cb.clone(), w.ctx.clone());
                self.io_call(&cb, ctx, &[Value::Num(DONE as f64)])?;
            }
        }
        Ok(())
    }

    fn io_call(&mut self, cb: &Value, ctx: Value, args: &[Value]) -> JsResult<()> {
        let prev = std::mem::replace(&mut self.async_ctx, ctx);
        let r = self.call(cb, &Value::Undefined, args);
        self.async_ctx = prev;
        r?;
        self.run_jobs();
        self.take_stashed_error()
    }

    fn dispatch_io(&mut self, key: u32, f: u8) -> JsResult<()> {
        let Some(w) = self.host.io.watches.get(key as usize) else {
            return Ok(());
        };
        if w.src.is_none() {
            return Ok(());
        }
        let kick = f & 16 != 0;
        let mut f = f;
        if f & WRITE != 0 && !w.out.is_empty() {
            let r = self.host.io.flush_out(key);
            self.host.io.rearm(key);
            let w = &self.host.io.watches[key as usize];
            match r {
                Ok(true) => {}
                Ok(false) => f &= !WRITE,
                Err(e) => {
                    let (cb, ctx) = (w.cb.clone(), w.ctx.clone());
                    let err = self.fault_value(super::net::net_fault(&e, "write"));
                    return self.io_call(&cb, ctx, &[Value::Num(FAIL as f64), err]);
                }
            }
        }
        let w = &self.host.io.watches[key as usize];
        let f = f & w.mask;
        if f == 0 {
            return Ok(());
        }
        let cb = w.cb.clone();
        let ctx = w.ctx.clone();
        let gen = w.gen;
        if !w.stream {
            return self.io_call(&cb, ctx, &[Value::Num(f as f64)]);
        }
        let conn = match &w.src {
            Some(Source::Stream(c)) => c.clone(),
            _ => return Ok(()),
        };
        if f & WRITE != 0 {
            self.io_call(&cb, ctx.clone(), &[Value::Num(WRITE as f64)])?;
        }
        if f & READ == 0 {
            return Ok(());
        }
        if let Some(w) = self.host.io.watches.get_mut(key as usize) {
            if w.gen == gen && w.src.is_some() {
                w.batch = true;
            }
        }
        let r = self.dispatch_read(key, gen, kick, &conn, &cb, &ctx);
        if let Some(e) = self.host.io.end_batch(key, gen) {
            r?;
            let err = self.fault_value(super::net::net_fault(&e, "write"));
            return self.io_call(&cb, ctx, &[Value::Num(FAIL as f64), err]);
        }
        r
    }

    fn dispatch_read(&mut self, key: u32, gen: u32, kick: bool, conn: &Arc<super::net::Conn>, cb: &Value, ctx: &Value) -> JsResult<()> {
        if kick {
            return self.http_dispatch(key, gen, 0);
        }
        for _ in 0..REPEAT {
            match self.host.io.watches.get(key as usize) {
                Some(w) if w.gen == gen && w.mask & READ != 0 && w.src.is_some() => {}
                _ => return Ok(()),
            }
            let io = &mut self.host.io;
            if io.rbuf.len() < RBUF {
                io.rbuf.resize(RBUF, 0);
            }
            match conn.recv_nb(&mut io.rbuf) {
                Ok(0) => return self.io_call(cb, ctx.clone(), &[Value::Num(EOF as f64)]),
                Ok(n) => {
                    let w = &mut self.host.io.watches[key as usize];
                    w.rx += n as f64;
                    if w.http_on {
                        self.http_dispatch(key, gen, n)?;
                    } else {
                        let chunk = self.host.io.rbuf[..n].to_vec();
                        let b = crate::builtins::stdnative::buffer::new_buffer(self, chunk);
                        self.io_call(cb, ctx.clone(), &[Value::Num(READ as f64), b])?;
                    }
                    if n < RBUF {
                        return Ok(());
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) => {
                    let err = self.fault_value(super::net::net_fault(&e, "read"));
                    return self.io_call(cb, ctx.clone(), &[Value::Num(FAIL as f64), err]);
                }
            }
        }
        Ok(())
    }

    fn http_dispatch(&mut self, key: u32, gen: u32, n: usize) -> JsResult<()> {
        let Some(w) = self.host.io.watches.get(key as usize) else {
            return Ok(());
        };
        let (cb, this, ctx) = (w.hcb.clone(), w.hthis.clone(), w.ctx.clone());
        self.http_dispatch_inner(key, gen, &cb, &this, &ctx, n)?;
        self.run_jobs();
        self.take_stashed_error()
    }

    fn http_dispatch_inner(&mut self, key: u32, gen: u32, cb: &Value, this: &Value, ctx: &Value, n: usize) -> JsResult<()> {
        let Some(mut st) = self.host.io.watches.get_mut(key as usize).and_then(|w| w.http.take()) else {
            return Ok(());
        };
        let rbuf = std::mem::take(&mut self.host.io.rbuf);
        let mut input = std::mem::take(&mut st.pending);
        let joined = !input.is_empty();
        if joined {
            input.extend_from_slice(&rbuf[..n]);
        }
        let mut still = move |vm: &Vm| match vm.host.io.watches.get(key as usize) {
            Some(w) if w.gen == gen && w.src.is_some() => Some(w.mask & READ != 0),
            _ => None,
        };
        let r = {
            let data: &[u8] = if joined { &input } else { &rbuf[..n] };
            self.http_feed(&mut st, cb, this, ctx, data, &mut still)
        };
        self.host.io.rbuf = rbuf;
        let fed = r?;
        let rest_from = match fed {
            Fed::Gone => return Ok(()),
            Fed::Upgraded => {
                if let Some(w) = self.host.io.watches.get_mut(key as usize) {
                    if w.gen == gen {
                        w.http_on = false;
                        w.http = None;
                    }
                }
                return Ok(());
            }
            Fed::Consumed(p) => p,
        };
        let total = if joined { input.len() } else { n };
        if rest_from < total {
            if joined {
                input.drain(..rest_from);
                st.pending = input;
            } else {
                st.pending = self.host.io.rbuf[rest_from..n].to_vec();
            }
        }
        if let Some(w) = self.host.io.watches.get_mut(key as usize) {
            if w.gen == gen && w.src.is_some() && w.http_on && w.http.is_none() {
                w.http = Some(st);
            }
        }
        Ok(())
    }
}
