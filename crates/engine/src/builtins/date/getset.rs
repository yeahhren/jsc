use super::this_time;
use super::time::{
    fields, local_time, make_date, make_day, make_time, offset_at_utc, time_clip, time_within_day, utc_from_local,
    week_day, Fields,
};
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::value::Value;
use crate::vm::Vm;

#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Field {
    Year,
    Month,
    Date,
    Hours,
    Minutes,
    Seconds,
    Ms,
}

const ORDER: [Field; 7] =
    [Field::Year, Field::Month, Field::Date, Field::Hours, Field::Minutes, Field::Seconds, Field::Ms];

fn set_time_value(o: &Obj, t: f64) {
    o.borrow_mut().set_class(Class::Date(t));
}

fn getter(vm: &mut Vm, proto: &Obj, name: &str, local: bool, f: fn(f64) -> f64) {
    vm.def_fn(proto, name, 0, move |vm, this, _, _| {
        let (_, t) = this_time(vm, this)?;
        if t.is_nan() {
            return Ok(Value::Num(f64::NAN));
        }
        Ok(Value::Num(f(if local { local_time(t) } else { t })))
    });
}

fn field_of(t: f64, pick: fn(&Fields) -> f64) -> f64 {
    pick(&fields(t))
}

fn setter(vm: &mut Vm, proto: &Obj, name: &str, local: bool, first: Field, max_args: usize) {
    vm.def_fn(proto, name, max_args as u32, move |vm, this, args, _| {
        let (o, t) = this_time(vm, this)?;
        let mut values = Vec::with_capacity(max_args);
        for i in 0..max_args.min(args.len().max(1)) {
            values.push(vm.to_number(&arg(args, i))?);
        }
        let base = if t.is_nan() {
            if first != Field::Year {
                return Ok(Value::Num(f64::NAN));
            }
            0.0
        } else if local {
            local_time(t)
        } else {
            t
        };
        let mut f = fields(base);
        let start = ORDER.iter().position(|x| *x == first).unwrap_or(0);
        for (i, v) in values.into_iter().enumerate() {
            match ORDER[start + i] {
                Field::Year => f.year = v,
                Field::Month => f.month = v,
                Field::Date => f.date = v,
                Field::Hours => f.hours = v,
                Field::Minutes => f.minutes = v,
                Field::Seconds => f.seconds = v,
                Field::Ms => f.ms = v,
            }
        }
        let date = make_date(make_day(f.year, f.month, f.date), make_time(f.hours, f.minutes, f.seconds, f.ms));
        let utc = if local { utc_from_local(date) } else { date };
        let clipped = time_clip(utc);
        set_time_value(&o, clipped);
        Ok(Value::Num(clipped))
    });
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    let names: [(&str, fn(f64) -> f64); 7] = [
        ("FullYear", |t| field_of(t, |f| f.year)),
        ("Month", |t| field_of(t, |f| f.month)),
        ("Date", |t| field_of(t, |f| f.date)),
        ("Hours", |t| field_of(t, |f| f.hours)),
        ("Minutes", |t| field_of(t, |f| f.minutes)),
        ("Seconds", |t| field_of(t, |f| f.seconds)),
        ("Milliseconds", |t| field_of(t, |f| f.ms)),
    ];
    for (name, f) in names {
        getter(vm, proto, &format!("get{name}"), true, f);
        getter(vm, proto, &format!("getUTC{name}"), false, f);
    }
    getter(vm, proto, "getDay", true, |t| week_day(t) as f64);
    getter(vm, proto, "getUTCDay", false, |t| week_day(t) as f64);
    getter(vm, proto, "getYear", true, |t| field_of(t, |f| f.year) - 1900.0);

    gate!("Date_prototype__getTime", vm, proto, vm.def_fn(proto, "getTime", 0, |vm, this, _, _| Ok(Value::Num(this_time(vm, this)?.1))));
    gate!("Date_prototype__valueOf", vm, proto, vm.def_fn(proto, "valueOf", 0, |vm, this, _, _| Ok(Value::Num(this_time(vm, this)?.1))));
    gate!("Date_prototype__getTimezoneOffset", vm, proto, vm.def_fn(proto, "getTimezoneOffset", 0, |vm, this, _, _| {
        let (_, t) = this_time(vm, this)?;
        if t.is_nan() {
            return Ok(Value::Num(f64::NAN));
        }
        Ok(Value::Num(-offset_at_utc(t) / 60_000.0 + 0.0))
    }));
    gate!("Date_prototype__setTime", vm, proto, vm.def_fn(proto, "setTime", 1, |vm, this, args, _| {
        let (o, _) = this_time(vm, this)?;
        let t = time_clip(vm.to_number(&arg(args, 0))?);
        set_time_value(&o, t);
        Ok(Value::Num(t))
    }));

    let table: [(&str, Field, usize); 7] = [
        ("FullYear", Field::Year, 3),
        ("Month", Field::Month, 2),
        ("Date", Field::Date, 1),
        ("Hours", Field::Hours, 4),
        ("Minutes", Field::Minutes, 3),
        ("Seconds", Field::Seconds, 2),
        ("Milliseconds", Field::Ms, 1),
    ];
    for (name, field, n) in table {
        setter(vm, proto, &format!("set{name}"), true, field, n);
        setter(vm, proto, &format!("setUTC{name}"), false, field, n);
    }
    gate!("Date_prototype__setYear", vm, proto, vm.def_fn(proto, "setYear", 1, |vm, this, args, _| {
        let (o, t) = this_time(vm, this)?;
        let y = vm.to_number(&arg(args, 0))?;
        if y.is_nan() {
            set_time_value(&o, f64::NAN);
            return Ok(Value::Num(f64::NAN));
        }
        let yi = y.trunc();
        let year = if (0.0..=99.0).contains(&yi) { yi + 1900.0 } else { y };
        let base = if t.is_nan() { 0.0 } else { local_time(t) };
        let f = fields(base);
        let day = make_day(year, f.month, f.date);
        let date = make_date(day, time_within_day(base));
        let clipped = time_clip(utc_from_local(date));
        set_time_value(&o, clipped);
        Ok(Value::Num(clipped))
    }));
}
