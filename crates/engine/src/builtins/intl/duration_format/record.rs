use crate::builtins::temporal::duration::convert::to_duration;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub struct Record {
    pub values: [i128; 10],
    pub negative: bool,
}

pub fn to_record(vm: &mut Vm, v: &Value) -> JsResult<Record> {
    let d = to_duration(vm, v)?;
    let values = d.fields();
    let negative = values.iter().any(|v| *v < 0);
    Ok(Record { values: values.map(i128::abs), negative })
}
