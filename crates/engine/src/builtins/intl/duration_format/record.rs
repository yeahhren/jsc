use crate::builtins::temporal::dur::Dur;
use crate::builtins::temporal::duration::convert::to_duration;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub struct Record {
    pub values: [i128; 10],
    pub negative: bool,
}

pub fn from_dur(d: &Dur) -> Record {
    let values = d.fields();
    let negative = values.iter().any(|v| *v < 0);
    Record { values: values.map(i128::abs), negative }
}

pub fn to_record(vm: &mut Vm, v: &Value) -> JsResult<Record> {
    let d = to_duration(vm, v)?;
    Ok(from_dur(&d))
}
