use super::host::this_slot;
use super::number_format::{self, from_f64, Num};
use crate::native::arg;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use fixed_decimal::Decimal;

fn format_number(vm: &mut Vm, n: Num, args: &[Value]) -> JsResult<Value> {
    let formatter = number_format::create(vm, &arg(args, 0), &arg(args, 1), None)?;
    let data = this_slot::<number_format::NumberFormatData>(vm, &Value::Obj(formatter), "toLocaleString")?;
    Ok(Value::str(&data.formatter.format(&n)))
}

pub fn number_to_locale_string(vm: &mut Vm, x: f64, args: &[Value]) -> JsResult<Value> {
    format_number(vm, from_f64(x), args)
}

pub fn bigint_to_locale_string(vm: &mut Vm, text: &str, args: &[Value]) -> JsResult<Value> {
    format_number(vm, Num::Fin(Decimal::try_from_str(text).unwrap_or_default()), args)
}
