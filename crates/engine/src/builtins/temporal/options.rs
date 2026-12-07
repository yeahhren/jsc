use crate::value::View;
use super::numeric::to_integer_with_truncation;
use super::timezone::Disambiguation;
use super::units::{RoundingMode, Unit, UnitGroup, UnitOpt};
use crate::object::{Class, Obj};
use crate::property::{PropKey, ALL};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

pub struct Opts(pub Option<Obj>);

impl Opts {
    pub fn get(&self, vm: &mut Vm, name: &str) -> JsResult<Value> {
        match &self.0 {
            Some(o) => vm.get(o, &PropKey::name(name)),
            None => Ok(Value::Undefined),
        }
    }

    pub fn with_key(name: &str, value: Value) -> Opts {
        let o = Obj::new(None, Class::Ordinary);
        o.set_raw(name, value, ALL);
        Opts(Some(o))
    }
}

pub fn options_object(vm: &mut Vm, v: &Value) -> JsResult<Opts> {
    match v.view() {
        View::Undefined => Ok(Opts(None)),
        View::Obj(o) => Ok(Opts(Some(o.clone()))),
        _ => vm.type_error("options must be an object or undefined"),
    }
}

pub fn round_to_options(vm: &mut Vm, v: &Value) -> JsResult<Opts> {
    match v.view() {
        View::Undefined => vm.type_error("round requires an options argument"),
        View::Str(_) => Ok(Opts::with_key("smallestUnit", v.clone())),
        _ => options_object(vm, v),
    }
}

pub fn choice<'a>(vm: &mut Vm, opts: &Opts, name: &str, allowed: &[&'a str], default: &'a str) -> JsResult<&'a str> {
    let v = opts.get(vm, name)?;
    if v.is_undefined() {
        return Ok(default);
    }
    let s = vm.to_string(&v)?.to_rust();
    match allowed.iter().find(|a| **a == s) {
        Some(a) => Ok(a),
        None => vm.range_error(&format!("invalid value for option {name}")),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Overflow {
    Constrain,
    Reject,
}

pub fn get_overflow(vm: &mut Vm, opts: &Opts) -> JsResult<Overflow> {
    Ok(match choice(vm, opts, "overflow", &["constrain", "reject"], "constrain")? {
        "reject" => Overflow::Reject,
        _ => Overflow::Constrain,
    })
}

pub fn get_disambiguation(vm: &mut Vm, opts: &Opts) -> JsResult<Disambiguation> {
    let s = choice(vm, opts, "disambiguation", &["compatible", "earlier", "later", "reject"], "compatible")?;
    Ok(Disambiguation::parse(s).unwrap_or(Disambiguation::Compatible))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OffsetOpt {
    Prefer,
    Use,
    Ignore,
    Reject,
}

pub fn get_offset_option(vm: &mut Vm, opts: &Opts, default: OffsetOpt) -> JsResult<OffsetOpt> {
    let d = match default {
        OffsetOpt::Prefer => "prefer",
        OffsetOpt::Use => "use",
        OffsetOpt::Ignore => "ignore",
        OffsetOpt::Reject => "reject",
    };
    Ok(match choice(vm, opts, "offset", &["prefer", "use", "ignore", "reject"], d)? {
        "use" => OffsetOpt::Use,
        "ignore" => OffsetOpt::Ignore,
        "reject" => OffsetOpt::Reject,
        _ => OffsetOpt::Prefer,
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Show {
    Auto,
    Always,
    Never,
    Critical,
}

pub fn get_show(vm: &mut Vm, opts: &Opts, name: &str, allowed: &[&str]) -> JsResult<Show> {
    Ok(match choice(vm, opts, name, allowed, "auto")? {
        "always" => Show::Always,
        "never" => Show::Never,
        "critical" => Show::Critical,
        _ => Show::Auto,
    })
}

pub fn get_show_calendar(vm: &mut Vm, opts: &Opts) -> JsResult<Show> {
    get_show(vm, opts, "calendarName", &["auto", "always", "never", "critical"])
}

pub fn get_rounding_mode(vm: &mut Vm, opts: &Opts, default: RoundingMode) -> JsResult<RoundingMode> {
    let v = opts.get(vm, "roundingMode")?;
    if v.is_undefined() {
        return Ok(default);
    }
    let s = vm.to_string(&v)?.to_rust();
    match RoundingMode::parse(&s) {
        Some(m) => Ok(m),
        None => vm.range_error("invalid roundingMode"),
    }
}

pub fn get_rounding_increment(vm: &mut Vm, opts: &Opts) -> JsResult<i128> {
    let v = opts.get(vm, "roundingIncrement")?;
    if v.is_undefined() {
        return Ok(1);
    }
    let n = to_integer_with_truncation(vm, &v)?;
    if !(1..=1_000_000_000).contains(&n) {
        return vm.range_error("roundingIncrement is out of range");
    }
    Ok(n)
}

pub fn get_unit_option(vm: &mut Vm, opts: &Opts, name: &str) -> JsResult<UnitOpt> {
    let v = opts.get(vm, name)?;
    if v.is_undefined() {
        return Ok(UnitOpt::Unset);
    }
    let s = vm.to_string(&v)?.to_rust();
    if s == "auto" {
        return Ok(UnitOpt::Auto);
    }
    match Unit::parse(&s) {
        Some(u) => Ok(UnitOpt::Unit(u)),
        None => vm.range_error(&format!("invalid unit for {name}")),
    }
}

pub fn validate_unit(vm: &mut Vm, opt: UnitOpt, group: UnitGroup, allow_auto: bool) -> JsResult<UnitOpt> {
    match opt {
        UnitOpt::Unset => Ok(opt),
        UnitOpt::Auto if allow_auto => Ok(opt),
        UnitOpt::Auto => vm.range_error("unit 'auto' is not allowed here"),
        UnitOpt::Unit(u) => {
            let ok = match group {
                UnitGroup::Date => u.is_date(),
                UnitGroup::Time => u.is_time(),
                UnitGroup::DateTime => true,
            };
            if ok {
                Ok(opt)
            } else {
                vm.range_error("unit is not allowed here")
            }
        }
    }
}

pub fn validate_increment(vm: &mut Vm, increment: i128, maximum: i128, inclusive: bool) -> JsResult<()> {
    let limit = if inclusive { maximum } else { maximum - 1 };
    if increment > limit {
        return vm.range_error("roundingIncrement is out of range");
    }
    if maximum % increment != 0 {
        return vm.range_error("roundingIncrement does not divide evenly");
    }
    Ok(())
}

pub fn get_fractional_digits(vm: &mut Vm, opts: &Opts) -> JsResult<Option<u8>> {
    let v = opts.get(vm, "fractionalSecondDigits")?;
    if v.is_undefined() {
        return Ok(None);
    }
    if !matches!(v.view(), View::Num(_)) {
        let s = vm.to_string(&v)?.to_rust();
        if s != "auto" {
            return vm.range_error("invalid fractionalSecondDigits");
        }
        return Ok(None);
    }
    let n = vm.to_number(&v)?;
    if !n.is_finite() {
        return vm.range_error("invalid fractionalSecondDigits");
    }
    let f = n.floor();
    if !(0.0..=9.0).contains(&f) {
        return vm.range_error("invalid fractionalSecondDigits");
    }
    Ok(Some(f as u8))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Precision {
    Auto,
    Minute,
    Digits(u8),
}

#[derive(Clone, Copy, Debug)]
pub struct StringPrecision {
    pub precision: Precision,
    pub unit: Unit,
    pub increment: i128,
}

pub fn string_precision(smallest: UnitOpt, digits: Option<u8>) -> StringPrecision {
    let fixed = |precision, unit, increment| StringPrecision { precision, unit, increment };
    match smallest {
        UnitOpt::Unit(Unit::Minute) => return fixed(Precision::Minute, Unit::Minute, 1),
        UnitOpt::Unit(Unit::Second) => return fixed(Precision::Digits(0), Unit::Second, 1),
        UnitOpt::Unit(Unit::Millisecond) => return fixed(Precision::Digits(3), Unit::Millisecond, 1),
        UnitOpt::Unit(Unit::Microsecond) => return fixed(Precision::Digits(6), Unit::Microsecond, 1),
        UnitOpt::Unit(Unit::Nanosecond) => return fixed(Precision::Digits(9), Unit::Nanosecond, 1),
        _ => {}
    }
    match digits {
        None => fixed(Precision::Auto, Unit::Nanosecond, 1),
        Some(0) => fixed(Precision::Digits(0), Unit::Second, 1),
        Some(n @ 1..=3) => fixed(Precision::Digits(n), Unit::Millisecond, 10i128.pow(3 - n as u32)),
        Some(n @ 4..=6) => fixed(Precision::Digits(n), Unit::Microsecond, 10i128.pow(6 - n as u32)),
        Some(n) => fixed(Precision::Digits(n), Unit::Nanosecond, 10i128.pow(9 - n as u32)),
    }
}

pub fn get_string_options(vm: &mut Vm, opts: &Opts) -> JsResult<(RoundingMode, StringPrecision)> {
    let digits = get_fractional_digits(vm, opts)?;
    string_options_after_digits(vm, opts, digits)
}

pub fn read_mode_and_unit(vm: &mut Vm, opts: &Opts) -> JsResult<(RoundingMode, UnitOpt)> {
    let mode = get_rounding_mode(vm, opts, RoundingMode::Trunc)?;
    let smallest = get_unit_option(vm, opts, "smallestUnit")?;
    Ok((mode, smallest))
}

pub fn finish_precision(vm: &mut Vm, smallest: UnitOpt, digits: Option<u8>) -> JsResult<StringPrecision> {
    let smallest = validate_unit(vm, smallest, UnitGroup::Time, false)?;
    if smallest == UnitOpt::Unit(Unit::Hour) {
        return vm.range_error("smallestUnit hour is not allowed here");
    }
    Ok(string_precision(smallest, digits))
}

pub fn string_options_after_digits(
    vm: &mut Vm,
    opts: &Opts,
    digits: Option<u8>,
) -> JsResult<(RoundingMode, StringPrecision)> {
    let (mode, smallest) = read_mode_and_unit(vm, opts)?;
    Ok((mode, finish_precision(vm, smallest, digits)?))
}
