use crate::value::View;
use crate::env::{Env, EnvKind};
use crate::object::{Class, FuncKind, Obj};
use crate::property::Slot;
use crate::value::Value;
use crate::vm::Vm;
use rustc_hash::FxHashSet;

fn push_value(v: &Value, out: &mut Vec<Obj>) {
    if let View::Obj(o) = v.view() {
        out.push(o.clone());
    }
}

fn drain_env(env: Env, seen: &mut FxHashSet<usize>, out: &mut Vec<Obj>) {
    let mut cursor = Some(env);
    while let Some(e) = cursor {
        if !seen.insert(std::rc::Rc::as_ptr(&e.0) as usize) {
            break;
        }
        let mut d = e.0.borrow_mut();
        for v in std::mem::take(&mut d.vars) {
            push_value(&v, out);
        }
        if let EnvKind::Object(o) = &d.kind {
            out.push(o.clone());
        }
        cursor = d.parent.take();
    }
}

fn push_intrinsics(i: &crate::vm::Intrinsics, pending: &mut Vec<Obj>) {
    pending.extend([&i.object_proto, &i.function_proto, &i.array_proto, &i.string_proto].map(Obj::clone));
    pending.extend([&i.number_proto, &i.boolean_proto, &i.symbol_proto].map(Obj::clone));
    pending.extend(i.error_protos.values().cloned());
    pending.extend(i.protos.values().cloned());
    pending.extend(i.ctors.values().cloned());
}

fn detach(o: &Obj, out: &mut Vec<Obj>, envs: &mut FxHashSet<usize>) {
    let (proto, props, class_children) = {
        let mut d = o.borrow_mut();
        let proto = d.proto.take();
        let props = std::mem::take(&mut d.props);
        let mut children = Vec::new();
        if let Class::Function(k) = &mut d.class {
            match &mut **k {
                FuncKind::Closure(c) => {
                    if let Some(env) = c.env.take() {
                        drain_env(env, envs, out);
                    }
                    children.extend(c.home.take());
                    for f in c.fields.drain(..) {
                        children.extend(f.init);
                    }
                }
                FuncKind::Bound(b) => {
                    children.push(b.target.clone());
                    for a in &b.args {
                        push_value(a, &mut children);
                    }
                    push_value(&b.this, &mut children);
                }
                FuncKind::Native(_) => {}
            }
        }
        (proto, props, children)
    };
    out.extend(proto);
    out.extend(class_children);
    for (_, p) in props {
        match p.into_slot() {
            Slot::Data(v) => push_value(&v, out),
            Slot::Accessor(a) => {
                let a = *a;
                out.extend(a.get);
                out.extend(a.set);
            }
        }
    }
}

impl Vm {
    pub fn teardown(&mut self) {
        self.jobs.clear();
        self.timers.pending.clear();
        let mut pending: Vec<Obj> = vec![self.global.clone()];
        pending.extend(self.global_lex.drain().filter_map(|(_, b)| match b.value.view() {
            View::Obj(o) => Some(*o),
            _ => None,
        }));
        push_intrinsics(&self.intr, &mut pending);
        for state in std::mem::take(&mut self.realms).into_iter().flatten() {
            pending.push(state.global);
            pending.extend(state.global_lex.into_values().filter_map(|b| match b.value.view() {
                View::Obj(o) => Some(*o),
                _ => None,
            }));
            push_intrinsics(&state.intr, &mut pending);
        }
        for (_, m) in self.modules.drain() {
            if let Some(env) = m.env.borrow_mut().take() {
                let vars = std::mem::take(&mut env.borrow_mut().vars);
                for v in vars {
                    push_value(&v, &mut pending);
                }
            }
            m.frame.borrow_mut().take();
            m.deps.borrow_mut().clear();
            pending.extend(m.namespace.borrow_mut().take());
            pending.extend(m.deferred_namespace.borrow_mut().take());
            pending.extend(m.meta.borrow_mut().take());
        }
        self.template_cache.drain().for_each(|(_, o)| pending.push(o));
        let mut seen: FxHashSet<usize> = FxHashSet::default();
        let mut envs: FxHashSet<usize> = FxHashSet::default();
        let mut graveyard: Vec<Obj> = Vec::new();
        while let Some(o) = pending.pop() {
            if !seen.insert(o.id()) {
                continue;
            }
            detach(&o, &mut pending, &mut envs);
            graveyard.push(o);
        }
        drop(graveyard);
    }
}
