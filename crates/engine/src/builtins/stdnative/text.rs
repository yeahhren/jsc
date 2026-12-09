use super::*;

pub fn plain(_name: &str) -> Option<(Native, u32, &'static str)> {
    None
}

pub fn make(_vm: &mut Vm, _name: &str) -> Option<Obj> {
    None
}
