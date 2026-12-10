use crate::vm::Vm;

impl Vm {
    pub fn teardown(&mut self) {
        self.jobs.clear();
        self.jobs_old.set(0);
        self.timers = Default::default();
    }
}
