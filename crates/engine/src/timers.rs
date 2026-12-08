use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::time::{Duration, Instant};

pub struct Timer {
    pub id: u32,
    pub due: Instant,
    pub seq: u64,
    pub callback: Value,
    pub args: Vec<Value>,
    pub repeat: Option<Duration>,
    pub refed: bool,
    pub ctx: Value,
}

#[derive(Default)]
pub struct Timers {
    pub pending: Vec<Timer>,
    next_id: u32,
    next_seq: u64,
}

impl Timers {
    fn next(&mut self) -> Option<usize> {
        self.pending.iter().enumerate().min_by_key(|(_, t)| (t.due, t.seq)).map(|(i, _)| i)
    }

    fn keeps_alive(&self) -> bool {
        self.pending.iter().any(|t| t.refed)
    }
}

impl Vm {
    pub fn add_timer(&mut self, callback: Value, args: Vec<Value>, delay_ms: f64, repeat: bool) -> u32 {
        let delay = if delay_ms.is_finite() && delay_ms >= 1.0 { delay_ms.min(2147483647.0) } else { 1.0 };
        let duration = Duration::from_micros((delay * 1000.0) as u64);
        let ctx = self.async_ctx.clone();
        let t = &mut self.timers;
        t.next_id += 1;
        t.next_seq += 1;
        t.pending.push(Timer {
            id: t.next_id,
            due: Instant::now() + duration,
            seq: t.next_seq,
            callback,
            args,
            repeat: repeat.then_some(duration),
            refed: true,
            ctx,
        });
        t.next_id
    }

    pub fn clear_timer(&mut self, id: u32) {
        self.timers.pending.retain(|t| t.id != id);
    }

    pub fn set_timer_ref(&mut self, id: u32, refed: bool) {
        if let Some(t) = self.timers.pending.iter_mut().find(|t| t.id == id) {
            t.refed = refed;
        }
    }

    pub fn timer_is_refed(&self, id: u32) -> bool {
        self.timers.pending.iter().find(|t| t.id == id).is_some_and(|t| t.refed)
    }

    pub fn refresh_timer(&mut self, id: u32) {
        let seq = {
            self.timers.next_seq += 1;
            self.timers.next_seq
        };
        if let Some(t) = self.timers.pending.iter_mut().find(|t| t.id == id) {
            t.due = Instant::now() + t.repeat.unwrap_or(Duration::from_millis(1));
            t.seq = seq;
        }
    }

    pub fn run_event_loop(&mut self) -> JsResult<()> {
        loop {
            self.run_jobs();
            self.check_rejections()?;
            self.drain_host()?;
            let host_alive = self.host.keeps_alive();
            if !self.timers.keeps_alive() && !host_alive {
                return Ok(());
            }
            let next = self.timers.next();
            if host_alive {
                let wait = next.map(|i| self.timers.pending[i].due.saturating_duration_since(Instant::now()));
                if self.wait_host(wait)? {
                    continue;
                }
            }
            let Some(i) = next else {
                continue;
            };
            let due = self.timers.pending[i].due;
            let now = Instant::now();
            if due > now {
                std::thread::sleep(due - now);
            }
            let Timer { id, callback, args, repeat, refed, ctx, .. } = self.timers.pending.remove(i);
            if let Some(every) = repeat {
                self.timers.next_seq += 1;
                self.timers.pending.push(Timer {
                    id,
                    due: Instant::now() + every,
                    seq: self.timers.next_seq,
                    callback: callback.clone(),
                    args: args.clone(),
                    repeat,
                    refed,
                    ctx: ctx.clone(),
                });
            }
            let prev = std::mem::replace(&mut self.async_ctx, ctx);
            let r = self.call(&callback, &Value::Undefined, &args);
            self.async_ctx = prev;
            r?;
        }
    }
}
