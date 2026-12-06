pub mod convert;
mod methods;
mod relative;
mod round;

use super::dur::Dur;
use super::host::{define_class, def_value_of, getter, DurationData};
use super::numeric::{num, to_integer_if_integral};
use crate::native::arg;
use crate::object::Obj;
use crate::value::Value;
use crate::vm::Vm;
use convert::create_duration;

const FIELD_NAMES: [&str; 10] = [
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

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (ctor, proto) = define_class::<DurationData>(vm, ns, 0, |vm, args, nt| {
        let mut f = [0i128; 10];
        for (i, slot) in f.iter_mut().enumerate() {
            let v = arg(args, i);
            if !v.is_undefined() {
                *slot = to_integer_if_integral(vm, &v)?;
            }
        }
        let d = convert::validated(vm, Dur::from_fields(f))?;
        super::host::create_from_new_target(vm, DurationData(d), nt)
    });
    vm.def_fn(&ctor, "from", 1, |vm, _, args, _| {
        let d = convert::to_duration(vm, &arg(args, 0))?;
        create_duration(vm, d)
    });
    vm.def_fn(&ctor, "compare", 2, methods::compare);
    for (i, name) in FIELD_NAMES.iter().enumerate() {
        getter::<DurationData>(vm, &proto, name, move |_, d| Ok(num(d.0.fields()[i])));
    }
    getter::<DurationData>(vm, &proto, "sign", |_, d| Ok(Value::Num(d.0.sign() as f64)));
    getter::<DurationData>(vm, &proto, "blank", |_, d| Ok(Value::Bool(d.0.sign() == 0)));
    methods::init(vm, &proto);
    round::init(vm, &proto);
    def_value_of::<DurationData>(vm, &proto);
}
