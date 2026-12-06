use super::data::digits::SIMPLE_DIGITS;
use super::data::lists::{CALENDARS, COLLATIONS, CURRENCIES, UNITS};
use crate::builtins::temporal::tzdata;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub fn supported_values(vm: &mut Vm, key: &Value) -> JsResult<Value> {
    let key = vm.to_string(key)?.to_rust();
    let mut list: Vec<String> = match key.as_str() {
        "calendar" => CALENDARS.iter().map(|s| s.to_string()).collect(),
        "collation" => COLLATIONS.iter().map(|s| s.to_string()).collect(),
        "currency" => CURRENCIES.split_whitespace().map(str::to_string).collect(),
        "numberingSystem" => SIMPLE_DIGITS.iter().map(|(n, _)| n.to_string()).collect(),
        "timeZone" => tzdata::available_names(),
        "unit" => UNITS.iter().map(|s| s.to_string()).collect(),
        _ => return vm.range_error(&format!("Invalid key : {key}")),
    };
    list.sort();
    list.dedup();
    let items = list.iter().map(|s| Value::str(s)).collect();
    Ok(Value::Obj(vm.new_array(items)))
}
