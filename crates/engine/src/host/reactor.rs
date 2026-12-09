use super::net::Source;
use super::{Data, Fault, Msg};
use polling::{Event, Events, Poller};
use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};

pub struct Waiter {
    tx: Sender<Msg>,
    id: u32,
}

impl Waiter {
    pub fn new(tx: Sender<Msg>, id: u32) -> Waiter {
        Waiter { tx, id }
    }

    fn fail(self, f: Fault) {
        let _ = self.tx.send(Msg { id: self.id, result: Err(f), last: true });
    }

    fn fire(self, ready: bool) {
        let _ = self.tx.send(Msg { id: self.id, result: Ok(Data::Bool(ready)), last: true });
    }
}

struct Entry {
    src: Source,
    read: Option<Waiter>,
    write: Option<Waiter>,
    added: bool,
}

struct Reactor {
    poller: Poller,
    table: Mutex<HashMap<u32, Entry>>,
}

static R: OnceLock<Reactor> = OnceLock::new();

fn reactor() -> &'static Reactor {
    static STARTED: OnceLock<()> = OnceLock::new();
    let r = R.get_or_init(|| Reactor { poller: Poller::new().expect("poller"), table: Mutex::new(HashMap::new()) });
    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new().name("overture-reactor".into()).spawn(move || run(r));
    });
    r
}

fn run(r: &'static Reactor) {
    let mut events = Events::with_capacity(NonZeroUsize::new(1024).unwrap());
    let mut fire: Vec<Waiter> = Vec::new();
    loop {
        events.clear();
        if r.poller.wait(&mut events, None).is_err() {
            std::thread::sleep(std::time::Duration::from_millis(1));
            continue;
        }
        {
            let mut t = r.table.lock().unwrap_or_else(|e| e.into_inner());
            for ev in events.iter() {
                let key = ev.key as u32;
                let Some(e) = t.get_mut(&key) else {
                    continue;
                };
                if ev.readable {
                    if let Some(w) = e.read.take() {
                        fire.push(w);
                    }
                }
                if ev.writable {
                    if let Some(w) = e.write.take() {
                        fire.push(w);
                    }
                }
                e.rearm(&r.poller, key);
            }
        }
        for w in fire.drain(..) {
            w.fire(true);
        }
    }
}

impl Entry {
    fn rearm(&mut self, p: &Poller, key: u32) {
        let ev = Event::new(key as usize, self.read.is_some(), self.write.is_some());
        let _ = self.src.modify(p, ev);
    }
}

pub fn wait(id: u32, src: Source, write: bool, waiter: Waiter) -> Result<(), Fault> {
    let r = reactor();
    let mut t = r.table.lock().unwrap_or_else(|e| e.into_inner());
    let e = t.entry(id).or_insert_with(|| Entry { src, read: None, write: None, added: false });
    let stale = if write { e.write.replace(waiter) } else { e.read.replace(waiter) };
    let ev = Event::new(id as usize, e.read.is_some(), e.write.is_some());
    let res = if e.added {
        e.src.modify(&r.poller, ev)
    } else {
        e.added = true;
        e.src.add(&r.poller, ev)
    };
    if let Err(err) = res {
        let w = if write { e.write.take() } else { e.read.take() };
        drop(t);
        if let Some(w) = stale {
            w.fire(false);
        }
        if let Some(w) = w {
            w.fail(super::ops::io_fault(&err, "poll", None));
        }
        return Ok(());
    }
    drop(t);
    if let Some(w) = stale {
        w.fire(false);
    }
    Ok(())
}

pub fn forget(id: u32) {
    let Some(r) = R.get() else {
        return;
    };
    let removed = r.table.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
    if let Some(mut e) = removed {
        if e.added {
            let _ = e.src.delete(&r.poller);
        }
        if let Some(w) = e.read.take() {
            w.fire(false);
        }
        if let Some(w) = e.write.take() {
            w.fire(false);
        }
    }
}
