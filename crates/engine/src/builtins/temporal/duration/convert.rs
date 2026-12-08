use crate::value::View;
use crate::builtins::temporal::dur::Dur;
use crate::builtins::temporal::host::{brand_of, create, DurationData};
use crate::builtins::temporal::numeric::to_integer_if_integral;
use crate::builtins::temporal::parse::parse_duration;
use crate::object::Obj;
use crate::property::PropKey;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

const NAMES: [&str; 10] = [
    "years",
    "months",
    "weeks",
    "days",
    "hours",
    "minutes",
    "seconds",
    "milliseconds",
    "microseconds",
    "nanoseconds",
];

const ALPHABETICAL: [usize; 10] = [3, 4, 8, 7, 5, 1, 9, 6, 2, 0];

pub fn validated(vm: &mut Vm, d: Dur) -> JsResult<Dur> {
    let d = Dur::from_fields(d.fields().map(|f| f as f64 as i128));
    if !d.is_valid() {
        return vm.range_error("duration is out of range or has mixed signs");
    }
    Ok(d)
}

pub fn create_duration(vm: &mut Vm, d: Dur) -> JsResult<Value> {
    let d = validated(vm, d)?;
    Ok(create(vm, DurationData(d)))
}

pub fn read_duration_fields(vm: &mut Vm, o: &Obj, base: Option<Dur>) -> JsResult<Dur> {
    let mut fields = base.map(|d| d.fields()).unwrap_or([0; 10]);
    let mut any = false;
    for idx in ALPHABETICAL {
        let v = vm.get(o, &PropKey::name(NAMES[idx]))?;
        if v.is_undefined() {
            continue;
        }
        any = true;
        fields[idx] = to_integer_if_integral(vm, &v)?;
    }
    if !any {
        return vm.type_error("duration-like object has no recognized properties");
    }
    validated(vm, Dur::from_fields(fields))
}

pub fn to_duration(vm: &mut Vm, v: &Value) -> JsResult<Dur> {
    if let Some(d) = brand_of::<DurationData>(v) {
        return Ok(d.0);
    }
    match v.view() {
        View::Obj(o) => read_duration_fields(vm, o, None),
        View::Str(s) => match parse_duration(&s.to_rust()) {
            Some(d) => Ok(d),
            None => vm.range_error("invalid duration string"),
        },
        _ => vm.type_error("duration must be an object or string"),
    }
}
