use super::net::Source;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use polling::{Event, Events, Poller};
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

pub const READ: u8 = 1;
pub const WRITE: u8 = 2;

struct Watch {
    src: Option<Source>,
    cb: Value,
    ctx: Value,
    mask: u8,
    refed: bool,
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
        self.active > 0
    }

    pub fn trace(&self, t: &mut dyn crate::gc::trace::Tracer) {
        use crate::gc::trace::Trace;
        for w in &self.watches {
            w.cb.trace(t);
            w.ctx.trace(t);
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

    pub fn watch(&mut self, src: Source, cb: Value, ctx: Value) -> std::io::Result<u32> {
        let poller = self.poller();
        let key = match self.free.pop() {
            Some(k) => k,
            None => {
                self.watches.push(Watch { src: None, cb: Value::Undefined, ctx: Value::Undefined, mask: 0, refed: true });
                (self.watches.len() - 1) as u32
            }
        };
        if let Err(e) = src.add_level(&poller, event(key, 0)) {
            self.free.push(key);
            return Err(e);
        }
        self.watches[key as usize] = Watch { src: Some(src), cb, ctx, mask: 0, refed: true };
        Ok(key)
    }

    pub fn set_interest(&mut self, key: u32, mask: u8) -> std::io::Result<()> {
        let Some(poller) = self.poller.clone() else {
            return Ok(());
        };
        let r = self.update(key, |w| {
            if w.mask == mask {
                return Ok(());
            }
            w.mask = mask;
            w.src.as_ref().map(|s| s.modify_level(&poller, event(key, mask))).unwrap_or(Ok(()))
        });
        r.unwrap_or(Ok(()))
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
        if let Some(s) = src {
            let _ = s.delete(&poller);
        }
        self.retired.push(key);
    }
}

impl Vm {
    pub fn io_watch(&mut self, src: Source, cb: Value) -> std::io::Result<u32> {
        let ctx = self.async_ctx.clone();
        self.host.io.watch(src, cb, ctx)
    }

    pub fn poll_io(&mut self, timeout: Option<Duration>) -> JsResult<()> {
        let Some(poller) = self.host.io.poller.clone() else {
            return Ok(());
        };
        let delivered = self.drain_host()?;
        let timeout = if delivered { Some(Duration::ZERO) } else { timeout };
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
        let mut out = Ok(());
        for &(key, f) in ready.iter() {
            if let Err(e) = self.dispatch_io(key, f) {
                out = Err(e);
                break;
            }
        }
        self.host.io.ready = ready;
        let io = &mut self.host.io;
        io.free.append(&mut io.retired);
        out?;
        self.drain_host()?;
        Ok(())
    }

    fn dispatch_io(&mut self, key: u32, f: u8) -> JsResult<()> {
        let Some(w) = self.host.io.watches.get(key as usize) else {
            return Ok(());
        };
        if w.src.is_none() {
            return Ok(());
        }
        let f = f & w.mask;
        if f == 0 {
            return Ok(());
        }
        let cb = w.cb.clone();
        let ctx = w.ctx.clone();
        let prev = std::mem::replace(&mut self.async_ctx, ctx);
        let r = self.call(&cb, &Value::Undefined, &[Value::Num(f as f64)]);
        self.async_ctx = prev;
        r?;
        self.run_jobs();
        self.take_stashed_error()
    }
}
