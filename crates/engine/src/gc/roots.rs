use crate::gc::trace::{Trace, Tracer};
use crate::realm::RealmState;
use crate::timers::Timer;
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
    }
}

impl Trace for RealmState {
    fn trace(&self, t: &mut dyn Tracer) {
        self.global.trace(t);
        self.intr.trace(t);
        for b in self.global_lex.values() {
            b.trace(t);
        }
    }
}

impl Trace for Timer {
    fn trace(&self, t: &mut dyn Tracer) {
        self.callback.trace(t);
        self.args.trace(t);
        self.ctx.trace(t);
    }
}

pub fn trace_vm(vm: &Vm, t: &mut dyn Tracer) {
    vm.nret.trace(t);
    vm.global.trace(t);
    vm.intr.trace(t);
    for b in vm.global_lex.values() {
        b.trace(t);
    }
    for r in vm.realms.iter().flatten() {
        r.trace(t);
    }
    for (c, j) in vm.jobs.iter() {
        c.trace(t);
        j.trace(t);
    }
    vm.async_ctx.trace(t);
    for o in vm.template_cache.values() {
        o.trace(t);
    }
    for tm in vm.timers.pending.iter() {
        tm.trace(t);
    }
    vm.host.trace(t);
    for m in vm.modules.values() {
        m.trace(t);
    }
}
