use crate::gc::trace::{Trace, Tracer};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use rustc_hash::FxHashMap;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};
use std::time::{Duration, Instant};

pub struct Timer {
    pub due: Instant,
    pub seq: u64,
    pub callback: Value,
    pub args: Vec<Value>,
    pub repeat: u32,
    pub delay: u32,
    pub refed: bool,
    pub ctx: Value,
}

pub struct Immediate {
    pub callback: Value,
    pub args: Vec<Value>,
    pub refed: bool,
    pub ctx: Value,
}

pub struct Tick {
    callback: Value,
    inline: [Value; 3],
    argc: u8,
    spill: Vec<Value>,
    ctx: Value,
}

impl Tick {
    fn args(&self) -> &[Value] {
        if self.argc as usize > self.inline.len() {
            &self.spill
        } else {
            &self.inline[..self.argc as usize]
        }
    }
}

const TICK_SPARE: usize = 4096;

pub struct Timers {
    pub pending: FxHashMap<u32, Timer>,
    heap: BinaryHeap<Reverse<(Instant, u64, u32)>>,
    stale: usize,
    pub immediates: FxHashMap<u32, Immediate>,
    queue: VecDeque<u32>,
    pub ticks: VecDeque<Tick>,
    pub errors: VecDeque<Value>,
    next_id: u32,
    next_seq: u64,
    refed: usize,
    refed_immediates: usize,
    now: Instant,
}

impl Default for Timers {
    fn default() -> Self {
        Timers {
            pending: FxHashMap::default(),
            heap: BinaryHeap::new(),
            stale: 0,
            immediates: FxHashMap::default(),
            queue: VecDeque::new(),
            ticks: VecDeque::new(),
            errors: VecDeque::new(),
            next_id: 0,
            next_seq: 0,
            refed: 0,
            refed_immediates: 0,
            now: Instant::now(),
        }
    }
}

impl Trace for Timers {
    fn trace(&self, t: &mut dyn Tracer) {
        for tm in self.pending.values() {
            tm.callback.trace(t);
            tm.args.trace(t);
            tm.ctx.trace(t);
        }
        for im in self.immediates.values() {
            im.callback.trace(t);
            im.args.trace(t);
            im.ctx.trace(t);
        }
        for k in self.ticks.iter() {
            k.callback.trace(t);
            for a in k.args() {
                a.trace(t);
            }
            k.ctx.trace(t);
        }
        for e in self.errors.iter() {
            e.trace(t);
        }
    }
}

impl Timers {
    fn bump(&mut self) -> (u32, u64) {
        self.next_id = self.next_id.wrapping_add(1);
        if self.next_id == 0 {
            self.next_id = 1;
        }
        self.next_seq += 1;
        (self.next_id, self.next_seq)
    }

    fn compact(&mut self) {
        if self.stale > 4096 && self.stale > self.heap.len() / 2 {
            let live: Vec<_> = self.pending.iter().map(|(id, t)| Reverse((t.due, t.seq, *id))).collect();
            self.heap = BinaryHeap::from(live);
            self.stale = 0;
        }
    }

    fn peek_due(&mut self) -> Option<Instant> {
        while let Some(Reverse((due, seq, id))) = self.heap.peek().copied() {
            match self.pending.get(&id) {
                Some(t) if t.seq == seq => return Some(due),
                _ => {
                    self.heap.pop();
                    self.stale = self.stale.saturating_sub(1);
                }
            }
        }
        None
    }

    fn keeps_alive(&self) -> bool {
        self.refed > 0 || self.refed_immediates > 0
    }
}

pub fn clamp_delay(delay_ms: f64) -> u32 {
    if delay_ms >= 1.0 && delay_ms <= 2147483647.0 {
        delay_ms as u32
    } else {
        1
    }
}

impl Vm {
    pub fn add_timer(&mut self, callback: Value, args: Vec<Value>, delay_ms: f64, repeat: bool) -> u32 {
        let ms = clamp_delay(delay_ms);
        let ctx = self.async_ctx.clone();
        let t = &mut self.timers;
        let (id, seq) = t.bump();
        t.now = t.now.max(Instant::now());
        let due = t.now + Duration::from_millis(ms as u64);
        t.pending.insert(id, Timer { due, seq, callback, args, repeat: if repeat { ms } else { 0 }, delay: ms, refed: true, ctx });
        t.heap.push(Reverse((due, seq, id)));
        t.refed += 1;
        id
    }

    pub fn add_immediate(&mut self, callback: Value, args: Vec<Value>) -> u32 {
        let ctx = self.async_ctx.clone();
        let t = &mut self.timers;
        let (id, _) = t.bump();
        t.immediates.insert(id, Immediate { callback, args, refed: true, ctx });
        t.queue.push_back(id);
        t.refed_immediates += 1;
        id
    }

    pub fn clear_timer(&mut self, id: u32) {
        let t = &mut self.timers;
        if let Some(tm) = t.pending.remove(&id) {
            t.stale += 1;
            if tm.refed {
                t.refed -= 1;
            }
            t.compact();
        } else if let Some(im) = t.immediates.remove(&id) {
            if im.refed {
                t.refed_immediates -= 1;
            }
        }
    }

    pub fn set_timer_ref(&mut self, id: u32, refed: bool) {
        let t = &mut self.timers;
        if let Some(tm) = t.pending.get_mut(&id) {
            if tm.refed != refed {
                tm.refed = refed;
                if refed {
                    t.refed += 1;
                } else {
                    t.refed -= 1;
                }
            }
        } else if let Some(im) = t.immediates.get_mut(&id) {
            if im.refed != refed {
                im.refed = refed;
                if refed {
                    t.refed_immediates += 1;
                } else {
                    t.refed_immediates -= 1;
                }
            }
        }
    }

    pub fn timer_is_refed(&self, id: u32) -> bool {
        match self.timers.pending.get(&id) {
            Some(t) => t.refed,
            None => self.timers.immediates.get(&id).is_some_and(|i| i.refed),
        }
    }

    pub fn refresh_timer(&mut self, id: u32) {
        let t = &mut self.timers;
        t.next_seq += 1;
        let seq = t.next_seq;
        t.now = t.now.max(Instant::now());
        let now = t.now;
        if let Some(tm) = t.pending.get_mut(&id) {
            let ms = tm.delay;
            tm.due = now + Duration::from_millis(ms as u64);
            tm.seq = seq;
            t.heap.push(Reverse((tm.due, seq, id)));
            t.stale += 1;
            t.compact();
        }
    }

    pub fn enqueue_tick(&mut self, callback: Value, args: Vec<Value>) {
        if args.len() <= 3 {
            return self.enqueue_tick_with(callback, &args);
        }
        let ctx = self.async_ctx.clone();
        let argc = args.len().min(255) as u8;
        self.timers.ticks.push_back(Tick { callback, inline: [Value::Undefined, Value::Undefined, Value::Undefined], argc: argc.max(4), spill: args, ctx });
    }

    pub fn enqueue_tick_with(&mut self, callback: Value, args: &[Value]) {
        let ctx = self.async_ctx.clone();
        let mut inline = [Value::Undefined, Value::Undefined, Value::Undefined];
        let (argc, spill) = if args.len() <= 3 {
            inline[..args.len()].clone_from_slice(args);
            (args.len() as u8, Vec::new())
        } else {
            (4, args.to_vec())
        };
        self.timers.ticks.push_back(Tick { callback, inline, argc, spill, ctx });
    }

    pub fn enqueue_tick0(&mut self, callback: Value) {
        let ctx = self.async_ctx.clone();
        self.timers.ticks.push_back(Tick { callback, inline: [Value::Undefined, Value::Undefined, Value::Undefined], argc: 0, spill: Vec::new(), ctx });
    }

    pub fn enqueue_tick1(&mut self, callback: Value, a: Value) {
        let ctx = self.async_ctx.clone();
        self.timers.ticks.push_back(Tick { callback, inline: [a, Value::Undefined, Value::Undefined], argc: 1, spill: Vec::new(), ctx });
    }

    pub fn enqueue_tick1_front(&mut self, callback: Value, a: Value) {
        let ctx = self.async_ctx.clone();
        self.timers.ticks.push_front(Tick { callback, inline: [a, Value::Undefined, Value::Undefined], argc: 1, spill: Vec::new(), ctx });
    }

    pub fn enqueue_tick2(&mut self, callback: Value, a: Value, b: Value) {
        let ctx = self.async_ctx.clone();
        self.timers.ticks.push_back(Tick { callback, inline: [a, b, Value::Undefined], argc: 2, spill: Vec::new(), ctx });
    }

    pub fn enqueue_tick3(&mut self, callback: Value, a: Value, b: Value, c: Value) {
        let ctx = self.async_ctx.clone();
        self.timers.ticks.push_back(Tick { callback, inline: [a, b, c], argc: 3, spill: Vec::new(), ctx });
    }

    pub fn stash_error(&mut self, e: Value) {
        self.timers.errors.push_back(e);
    }

    pub fn take_stashed_error(&mut self) -> JsResult<()> {
        match self.timers.errors.pop_front() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    pub fn run_ticks(&mut self) -> bool {
        while let Some(tick) = self.timers.ticks.pop_front() {
            let prev = std::mem::replace(&mut self.async_ctx, tick.ctx.clone());
            let r = self.call(&tick.callback, &Value::Undefined, tick.args());
            self.async_ctx = prev;
            if let Err(e) = r {
                self.timers.errors.push_back(e);
                return false;
            }
        }
        if self.timers.ticks.capacity() > TICK_SPARE {
            self.timers.ticks.shrink_to(TICK_SPARE);
        }
        true
    }

    fn fire_timer(&mut self, id: u32, seq: u64) -> JsResult<()> {
        let t = &mut self.timers;
        let now = t.now;
        let repeat = match t.pending.get(&id) {
            Some(tm) if tm.seq == seq => tm.repeat,
            _ => return Ok(()),
        };
        let (callback, args, ctx) = if repeat > 0 {
            t.next_seq += 1;
            let new_seq = t.next_seq;
            let tm = t.pending.get_mut(&id).unwrap();
            tm.seq = new_seq;
            tm.due = now + Duration::from_millis(repeat as u64);
            t.heap.push(Reverse((tm.due, new_seq, id)));
            (tm.callback.clone(), tm.args.clone(), tm.ctx.clone())
        } else {
            let tm = t.pending.remove(&id).unwrap();
            if tm.refed {
                t.refed -= 1;
            }
            (tm.callback, tm.args, tm.ctx)
        };
        let prev = std::mem::replace(&mut self.async_ctx, ctx);
        let r = self.call(&callback, &Value::Undefined, &args);
        self.async_ctx = prev;
        r.map(|_| ())
    }

    fn run_due_timers(&mut self) -> JsResult<()> {
        let now = self.timers.now;
        loop {
            let Some(Reverse((due, seq, id))) = self.timers.heap.peek().copied() else {
                return Ok(());
            };
            if due > now {
                return Ok(());
            }
            self.timers.heap.pop();
            let live = self.timers.pending.get(&id).is_some_and(|t| t.seq == seq);
            if !live {
                self.timers.stale = self.timers.stale.saturating_sub(1);
                continue;
            }
            self.fire_timer(id, seq)?;
            self.run_jobs();
            self.take_stashed_error()?;
        }
    }

    fn run_immediates(&mut self) -> JsResult<()> {
        let n = self.timers.queue.len();
        for _ in 0..n {
            let Some(id) = self.timers.queue.pop_front() else {
                break;
            };
            let Some(im) = self.timers.immediates.remove(&id) else {
                continue;
            };
            if im.refed {
                self.timers.refed_immediates -= 1;
            }
            let prev = std::mem::replace(&mut self.async_ctx, im.ctx);
            let r = self.call(&im.callback, &Value::Undefined, &im.args);
            self.async_ctx = prev;
            r?;
            self.run_jobs();
            self.take_stashed_error()?;
        }
        Ok(())
    }

    pub fn run_event_loop(&mut self) -> JsResult<()> {
        loop {
            self.run_jobs();
            self.take_stashed_error()?;
            self.check_rejections()?;
            self.timers.now = Instant::now();
            self.run_due_timers()?;
            if !self.timers.keeps_alive() && !self.host.keeps_alive() {
                self.drain_host()?;
                self.run_immediates()?;
                if !self.timers.keeps_alive() && !self.host.keeps_alive() {
                    return Ok(());
                }
                continue;
            }
            let timeout = if !self.timers.immediates.is_empty() {
                Some(Duration::ZERO)
            } else {
                self.timers.peek_due().map(|d| d.saturating_duration_since(Instant::now()))
            };
            self.wait_host(timeout)?;
            self.run_immediates()?;
        }
    }
}
