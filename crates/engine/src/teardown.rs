use crate::vm::Vm;

impl Vm {
    pub fn teardown(&mut self) {
        self.jobs.clear();
        self.timers = Default::default();
    }
}
