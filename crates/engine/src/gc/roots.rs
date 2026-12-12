use crate::gc::trace::{Trace, Tracer};
use crate::realm::RealmState;
use crate::vm::{Intrinsics, LexBinding, Vm};

impl Trace for LexBinding {
    fn trace(&self, t: &mut dyn Tracer) {
        self.value.trace(t);
    }
}

impl Trace for Intrinsics {
    fn trace(&self, t: &mut dyn Tracer) {
        self.object_proto.trace(t);
        self.function_proto.trace(t);
        self.array_proto.trace(t);
        self.string_proto.trace(t);
        self.number_proto.trace(t);
        self.boolean_proto.trace(t);
        self.symbol_proto.trace(t);
        for o in self.error_protos.values() {
            o.trace(t);
        }
        for o in self.protos.values() {
            o.trace(t);
        }
        for o in self.ctors.values() {
            o.trace(t);
        }
        if let Some(o) = &self.buffer_proto {
            o.trace(t);
        }
        if let Some(o) = &self.abuf_proto {
            o.trace(t);
        }
        if let Some(o) = &self.regexp_proto {
            o.trace(t);
        }
        if let Some(o) = &self.regexp_exec {
            o.trace(t);
        }
        for o in &self.collection_next {
            o.trace(t);
        }
        self.promise.trace(t);
        if let crate::builtins::LegacyRegExp::Matched { input, .. } = &self.legacy_regexp {
            input.trace(t);
        }
        if let Some((g, s, a, b)) = &self.error_stack {
            g.trace(t);
            s.trace(t);
            a.trace(t);
            b.trace(t);
        }
        if let Some((v, th, _)) = &self.args_cache {
            v.trace(t);
            th.trace(t);
        }
    }
}

impl Trace for crate::vm::WellKnown {
    fn trace(&self, t: &mut dyn Tracer) {
        for s in [&self.iterator, &self.async_iterator, &self.has_instance, &self.to_primitive, &self.to_string_tag, &self.species, &self.is_concat_spreadable, &self.unscopables, &self.match_, &self.match_all, &self.replace, &self.search, &self.split, &self.dispose, &self.async_dispose] {
            s.trace(t);
        }
    }
}

impl Trace for RealmState {
    fn trace(&self, t: &mut dyn Tracer) {
        self.global.trace(t);
        self.intr.trace(t);
        for (k, b) in self.global_lex.iter() {
            k.trace(t);
            b.trace(t);
        }
    }
}

pub fn trace_vm(vm: &Vm, t: &mut dyn Tracer, minor: bool) {
    vm.nret.trace(t);
    vm.global.trace(t);
    vm.intr.trace(t);
    vm.sym.trace(t);
    for (k, s) in vm.symbol_registry.iter() {
        k.trace(t);
        s.trace(t);
    }
    for (k, b) in vm.global_lex.iter() {
        k.trace(t);
        b.trace(t);
    }
    for r in vm.realms.iter().flatten() {
        r.trace(t);
    }
    let skip = if minor { vm.jobs_old.get().min(vm.jobs.len()) } else { 0 };
    for (c, j) in vm.jobs.iter().skip(skip) {
        c.trace(t);
        j.trace(t);
    }
    if minor {
        vm.jobs_old.set(vm.jobs.len());
    }
    vm.async_ctx.trace(t);
    for o in vm.template_cache.values() {
        o.trace(t);
    }
    vm.timers.trace(t);
    vm.host.trace(t);
    for m in vm.modules.values() {
        m.trace(t);
    }
    crate::watch::trace(t);
}

pub fn trace_caches(t: &mut dyn Tracer) {
    crate::string::trace_caches(t);
    crate::property::trace_caches(t);
    crate::poly_ic::trace_caches(t);
    crate::builtins::json::parse::trace_caches(t);
}
