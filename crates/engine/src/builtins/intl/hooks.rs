use super::collator;
use super::date_time_format::components::{Defaults, Required};
use super::date_time_format::format_millis;
use super::host::this_slot;
use super::number_format::{self, from_f64, Num};
use crate::native::arg;
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use fixed_decimal::Decimal;
use std::cell::RefCell;
use std::rc::Rc;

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

thread_local! {
    static DEFAULT_COLLATOR: RefCell<Option<Rc<collator::CollatorData>>> = const { RefCell::new(None) };
}

fn collator_for(vm: &mut Vm, args: &[Value]) -> JsResult<Rc<collator::CollatorData>> {
    let plain = arg(args, 0).is_undefined() && arg(args, 1).is_undefined();
    if plain {
        if let Some(cached) = DEFAULT_COLLATOR.with(|c| c.borrow().clone()) {
            return Ok(cached);
        }
    }
    let created = collator::create(vm, &arg(args, 0), &arg(args, 1), None)?;
    let data = this_slot::<collator::CollatorData>(vm, &Value::Obj(created), "localeCompare")?;
    if plain {
        DEFAULT_COLLATOR.with(|c| *c.borrow_mut() = Some(data.clone()));
    }
    Ok(data)
}

pub fn locale_compare(vm: &mut Vm, a: &JsStr, b: &JsStr, args: &[Value]) -> JsResult<f64> {
    let data = collator_for(vm, args)?;
    Ok(match data.collator.as_borrowed().compare_utf16(a.units(), b.units()) {
        std::cmp::Ordering::Less => -1.0,
        std::cmp::Ordering::Equal => 0.0,
        std::cmp::Ordering::Greater => 1.0,
    })
}

pub fn to_locale_case(vm: &mut Vm, s: &JsStr, locales: &Value, upper: bool) -> JsResult<JsStr> {
    super::casing::to_locale_case(vm, s, locales, upper)
}

#[derive(Clone, Copy)]
pub enum DateStyle {
    DateTime,
    Date,
    Time,
}

pub fn date_to_locale_string(vm: &mut Vm, ms: f64, args: &[Value], style: DateStyle) -> JsResult<Value> {
    let (required, defaults) = match style {
        DateStyle::DateTime => (Required::Any, Defaults::All),
        DateStyle::Date => (Required::Date, Defaults::Date),
        DateStyle::Time => (Required::Time, Defaults::Time),
    };
    format_millis(vm, ms, &arg(args, 0), &arg(args, 1), required, defaults)
}

pub use super::date_time_format::temporal::{to_locale_string as temporal_to_locale_string, Temporal};
pub use super::duration_format::format_dur as duration_to_locale_string;
