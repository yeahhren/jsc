use crate::env::{Env, EnvKind};
use crate::object::{Class, FuncKind, Obj, ObjCell};
use crate::property::Slot;
use crate::value::Value;
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::rc::Rc;

const MIN_THRESHOLD: usize = 32_768;

struct Registry {
    objects: Vec<*const ObjCell>,
    live: usize,
    threshold: usize,
}

thread_local! {
    static REGISTRY: RefCell<Registry> = const { RefCell::new(Registry { objects: Vec::new(), live: 0, threshold: MIN_THRESHOLD }) };
}

pub fn register(cell: &crate::objref::ObjRef) {
    REGISTRY.with(|r| {
        let mut r = r.borrow_mut();
        if r.objects.len() >= 2 * r.live + 4096 {
            r.objects.retain(|p| !p.is_null());
            for (i, p) in r.objects.iter().enumerate() {
                unsafe { (**p).reg.set(i as u32) };
            }
        }
        cell.reg.set(r.objects.len() as u32);
        r.objects.push(cell.as_ptr());
        r.live += 1;
    });
}

pub fn unregister(cell: &ObjCell) {
    let _ = REGISTRY.try_with(|r| {
        let Ok(mut r) = r.try_borrow_mut() else { return };
        let i = cell.reg.get() as usize;
        if i >= r.objects.len() || r.objects[i] != cell as *const ObjCell {
            return;
        }
        r.objects[i] = std::ptr::null();
        r.live -= 1;
        while r.objects.last().is_some_and(|p| p.is_null()) {
            r.objects.pop();
        }
    });
}

pub fn collection_due() -> bool {
    REGISTRY.with(|r| {
        let r = r.borrow();
        r.live >= r.threshold
    })
}

enum Child<'a> {
    Obj(&'a Obj),
    Env(&'a Env),
}

fn children(obj: &Obj, visit: &mut dyn FnMut(Child)) -> bool {
    let Ok(d) = obj.0.data.try_borrow() else {
        return false;
    };
    if let Some(p) = &d.proto {
        visit(Child::Obj(p));
    }
    d.props.for_each_obj(&mut |o| visit(Child::Obj(o)));
    match &d.class {
        Class::Function(k) => match &**k {
            FuncKind::Closure(c) => {
                if let Some(e) = &c.env {
                    visit(Child::Env(e));
                }
                if let Some(h) = &c.home {
                    visit(Child::Obj(h));
                }
                for f in &c.fields {
                    if let Some(i) = &f.init {
                        visit(Child::Obj(i));
                    }
                }
            }
            FuncKind::Bound(b) => {
                visit(Child::Obj(&b.target));
                for v in b.args.iter().chain(std::iter::once(&b.this)) {
                    if let Value::Obj(o) = v {
                        visit(Child::Obj(o));
                    }
                }
            }
            FuncKind::Native(_) => {}
        },
        Class::Proxy(p) => {
            for o in p.target.iter().chain(p.handler.iter()) {
                visit(Child::Obj(o));
            }
        }
        Class::MappedArguments(m) => visit(Child::Env(&m.env)),
        _ => {}
    }
    true
}

fn env_children(env: &Env, visit: &mut dyn FnMut(Child)) -> bool {
    let Ok(d) = env.0.try_borrow() else {
        return false;
    };
    for v in &d.vars {
        if let Value::Obj(o) = v {
            visit(Child::Obj(o));
        }
    }
    if let EnvKind::Object(o) = &d.kind {
        visit(Child::Obj(o));
    }
    if let Some(p) = &d.parent {
        visit(Child::Env(p));
    }
    true
}

#[derive(Clone, Copy)]
enum Edge {
    Obj(usize),
    Env(usize),
}

struct Nodes {
    objs: Vec<Obj>,
    obj_index: FxHashMap<usize, usize>,
    envs: Vec<Env>,
    env_index: FxHashMap<usize, usize>,
}

impl Nodes {
    fn edge(&mut self, c: Child) -> Option<Edge> {
        match c {
            Child::Obj(o) => self.obj_index.get(&(o.0.as_ptr() as usize)).map(|i| Edge::Obj(*i)),
            Child::Env(e) => {
                let key = Rc::as_ptr(&e.0) as usize;
                if let Some(i) = self.env_index.get(&key) {
                    return Some(Edge::Env(*i));
                }
                let i = self.envs.len();
                self.envs.push(e.clone());
                self.env_index.insert(key, i);
                Some(Edge::Env(i))
            }
        }
    }
}

fn live_objects() -> Vec<Obj> {
    REGISTRY.with(|r| {
        r.borrow()
            .objects
            .iter()
            .filter(|p| !p.is_null())
            .map(|&p| unsafe {
                crate::objref::ObjRef::increment_strong_count(p);
                Obj(crate::objref::ObjRef::from_raw(p))
            })
            .collect()
    })
}

fn compact(live: usize) {
    REGISTRY.with(|r| {
        let mut r = r.borrow_mut();
        r.threshold = (live * 2).max(MIN_THRESHOLD);
    });
}

pub fn collect() -> usize {
    let objs = live_objects();
    let obj_index = objs.iter().enumerate().map(|(i, o)| (o.0.as_ptr() as usize, i)).collect();
    let mut nodes = Nodes { objs, obj_index, envs: Vec::new(), env_index: FxHashMap::default() };
    let mut obj_adj: Vec<Vec<Edge>> = Vec::new();
    let mut obj_opaque: Vec<bool> = Vec::new();
    let mut env_adj: Vec<Vec<Edge>> = Vec::new();
    let mut env_opaque: Vec<bool> = Vec::new();

    let mut i = 0;
    while i < nodes.objs.len() {
        let o = nodes.objs[i].clone();
        let mut out = Vec::new();
        let ok = children(&o, &mut |c| out.extend(nodes.edge(c)));
        obj_adj.push(out);
        obj_opaque.push(!ok);
        i += 1;
    }
    let mut j = 0;
    while j < nodes.envs.len() {
        let e = nodes.envs[j].clone();
        let mut out = Vec::new();
        let ok = env_children(&e, &mut |c| out.extend(nodes.edge(c)));
        env_adj.push(out);
        env_opaque.push(!ok);
        j += 1;
    }

    let mut obj_refs = vec![0usize; nodes.objs.len()];
    let mut env_refs = vec![0usize; nodes.envs.len()];
    for e in obj_adj.iter().chain(env_adj.iter()).flatten() {
        match e {
            Edge::Obj(i) => obj_refs[*i] += 1,
            Edge::Env(i) => env_refs[*i] += 1,
        }
    }

    let mut obj_live = vec![false; nodes.objs.len()];
    let mut env_live = vec![false; nodes.envs.len()];
    let mut stack: Vec<Edge> = Vec::new();
    for (i, o) in nodes.objs.iter().enumerate() {
        if obj_opaque[i] || o.0.strong_count() > obj_refs[i] + 1 {
            stack.push(Edge::Obj(i));
        }
    }
    for (i, e) in nodes.envs.iter().enumerate() {
        if env_opaque[i] || Rc::strong_count(&e.0) > env_refs[i] + 1 {
            stack.push(Edge::Env(i));
        }
    }
    while let Some(e) = stack.pop() {
        let (seen, adj) = match e {
            Edge::Obj(i) => (&mut obj_live[i], &obj_adj[i]),
            Edge::Env(i) => (&mut env_live[i], &env_adj[i]),
        };
        if std::mem::replace(seen, true) {
            continue;
        }
        stack.extend(adj.iter().copied());
    }

    let mut graveyard: Vec<Value> = Vec::new();
    let mut dead = 0;
    for (i, o) in nodes.objs.iter().enumerate() {
        if obj_live[i] {
            continue;
        }
        dead += 1;
        discard(o, &mut graveyard);
    }
    for (i, e) in nodes.envs.iter().enumerate() {
        if env_live[i] {
            continue;
        }
        if let Ok(mut d) = e.0.try_borrow_mut() {
            graveyard.extend(std::mem::take(&mut d.vars));
            d.parent = None;
        }
    }
    let survivors = nodes.objs.len() - dead;
    drop(graveyard);
    drop(nodes);
    compact(survivors);
    dead
}

fn discard(o: &Obj, graveyard: &mut Vec<Value>) {
    let Ok(mut d) = o.0.data.try_borrow_mut() else {
        return;
    };
    if let Some(p) = d.proto.take() {
        graveyard.push(Value::Obj(p));
    }
    for (_, p) in std::mem::take(&mut d.props) {
        match p.slot {
            Slot::Data(v) => graveyard.push(v),
            Slot::Accessor(a) => {
                let a = *a;
                graveyard.extend(a.get.into_iter().chain(a.set).map(Value::Obj));
            }
        }
    }
    match &mut d.class {
        Class::Function(k) => match &mut **k {
            FuncKind::Closure(c) => {
                c.env = None;
                graveyard.extend(c.home.take().map(Value::Obj));
                for f in c.fields.drain(..) {
                    graveyard.extend(f.init.map(Value::Obj));
                }
            }
            FuncKind::Bound(b) => {
                graveyard.extend(std::mem::take(&mut b.args));
                graveyard.push(std::mem::replace(&mut b.this, Value::Undefined));
            }
            FuncKind::Native(_) => {}
        },
        Class::Proxy(p) => {
            graveyard.extend(p.target.take().map(Value::Obj));
            graveyard.extend(p.handler.take().map(Value::Obj));
        }
        _ => {}
    }
}
