use super::{new_plain_year_month, to_plain_year_month, YEAR_MONTH_FIELDS};
use crate::builtins::temporal::arith::add_date_unbounded;
use crate::builtins::temporal::calendar::regulate_date;
use crate::builtins::temporal::convert::reject_calendar_or_zone;
use crate::builtins::temporal::diff::{compare_dates, difference_date};
use crate::builtins::temporal::dur::Dur;
use crate::builtins::temporal::duration::convert::{create_duration, to_duration};
use crate::builtins::temporal::fields::{read_fields, Fields, DAY};
use crate::builtins::temporal::format::{calendar_suffix, format_date, format_year_month};
use crate::builtins::temporal::host::{create, method, PlainDateData, PlainYearMonthData};
use crate::builtins::temporal::iso::{add_days, IsoDate, IsoDateTime};
use crate::builtins::temporal::options::{get_overflow, get_show_calendar, options_object, Overflow, Show};
use crate::builtins::temporal::resolve::{date_from_fields, year_month_from_fields};
use crate::builtins::temporal::round::round_relative;
use crate::builtins::temporal::settings::difference_settings;
use crate::builtins::temporal::units::{Unit, UnitGroup};
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::builtins::intl::hooks::{temporal_to_locale_string, Temporal};
use crate::vm::Vm;

fn add_duration(vm: &mut Vm, ym: IsoDate, like: &Value, options: &Value, negate: bool) -> JsResult<Value> {
    let mut dur = to_duration(vm, like)?;
    if negate {
        dur = dur.negated();
    }
    let opts = options_object(vm, options)?;
    let overflow = get_overflow(vm, &opts)?;
    if dur.weeks != 0 || dur.days != 0 || dur.time_ns() != 0 {
        return vm.range_error("PlainYearMonth arithmetic only supports years and months");
    }
    let start = regulate_date(vm, ym.year as i128, ym.month as i128, 1, Overflow::Constrain)?;
    let base = if dur.sign() < 0 {
        let next = add_date_unbounded(vm, start, 0, 1, 0, 0, Overflow::Constrain)?;
        add_days(next, -1)
    } else {
        start
    };
    let dd = dur.without_time();
    let added = add_date_unbounded(vm, base, dd.years, dd.months, dd.weeks, dd.days, Overflow::Constrain)?;
    let af = Fields { year: Some(added.year as i128), month: Some(added.month as i128), ..Fields::default() };
    let r = year_month_from_fields(vm, &af, overflow)?;
    Ok(new_plain_year_month(vm, r))
}

fn with(vm: &mut Vm, ym: IsoDate, like: &Value, options: &Value) -> JsResult<Value> {
    let Value::Obj(o) = like else {
        return vm.type_error("argument must be an object");
    };
    reject_calendar_or_zone(vm, o)?;
    let p = read_fields(vm, o, YEAR_MONTH_FIELDS, 0, true)?;
    let mut f = Fields { year: p.year.or(Some(ym.year as i128)), ..Fields::default() };
    if p.month.is_some() || p.month_code.is_some() {
        f.month = p.month;
        f.month_code = p.month_code;
    } else {
        f.month = Some(ym.month as i128);
    }
    let opts = options_object(vm, options)?;
    let overflow = get_overflow(vm, &opts)?;
    let r = year_month_from_fields(vm, &f, overflow)?;
    Ok(new_plain_year_month(vm, r))
}

fn first_of_month(vm: &mut Vm, ym: IsoDate) -> JsResult<IsoDate> {
    regulate_date(vm, ym.year as i128, ym.month as i128, 1, Overflow::Constrain)
}

fn difference(vm: &mut Vm, ym: IsoDate, other: &Value, options: &Value, since: bool) -> JsResult<Value> {
    let other = to_plain_year_month(vm, other, &Value::Undefined)?;
    let opts = options_object(vm, options)?;
    let s = difference_settings(vm, since, &opts, UnitGroup::Date, &[Unit::Week, Unit::Day], Unit::Month, Unit::Year)?;
    if compare_dates(ym, other) == 0 {
        return create_duration(vm, Dur::default());
    }
    let this_date = first_of_month(vm, ym)?;
    let other_date = first_of_month(vm, other)?;
    let mut internal = difference_date(this_date, other_date, s.largest);
    if s.smallest != Unit::Month || s.inc != 1 {
        let origin = IsoDateTime::midnight(this_date);
        let dest = IsoDateTime::midnight(other_date);
        let dest_ns = crate::builtins::temporal::iso::local_epoch_ns(&dest);
        internal = round_relative(vm, internal, dest_ns, &origin, None, s.largest, s.inc, s.smallest, s.mode)?;
    }
    let mut d = internal.to_dur(Unit::Day);
    if since {
        d = d.negated();
    }
    create_duration(vm, d)
}

fn to_string(vm: &mut Vm, ym: IsoDate, options: &Value) -> JsResult<Value> {
    let opts = options_object(vm, options)?;
    let show = get_show_calendar(vm, &opts)?;
    let body = if matches!(show, Show::Always | Show::Critical) { format_date(ym) } else { format_year_month(ym) };
    Ok(Value::str(&format!("{body}{}", calendar_suffix(show))))
}

fn to_plain_date(vm: &mut Vm, ym: IsoDate, item: &Value) -> JsResult<Value> {
    let Value::Obj(o) = item else {
        return vm.type_error("argument must be an object");
    };
    let input = read_fields(vm, o, DAY, 0, false)?;
    let f = Fields {
        year: Some(ym.year as i128),
        month: Some(ym.month as i128),
        day: input.day,
        ..Fields::default()
    };
    let d = date_from_fields(vm, &f, Overflow::Constrain)?;
    Ok(create(vm, PlainDateData(d)))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    type Y = PlainYearMonthData;
    method::<Y>(vm, proto, "add", 1, |vm, d, a| add_duration(vm, d.0, &arg(a, 0), &arg(a, 1), false));
    method::<Y>(vm, proto, "subtract", 1, |vm, d, a| add_duration(vm, d.0, &arg(a, 0), &arg(a, 1), true));
    method::<Y>(vm, proto, "with", 1, |vm, d, a| with(vm, d.0, &arg(a, 0), &arg(a, 1)));
    method::<Y>(vm, proto, "until", 1, |vm, d, a| difference(vm, d.0, &arg(a, 0), &arg(a, 1), false));
    method::<Y>(vm, proto, "since", 1, |vm, d, a| difference(vm, d.0, &arg(a, 0), &arg(a, 1), true));
    method::<Y>(vm, proto, "equals", 1, |vm, d, a| {
        let other = to_plain_year_month(vm, &arg(a, 0), &Value::Undefined)?;
        Ok(Value::Bool(d.0 == other))
    });
    method::<Y>(vm, proto, "toString", 0, |vm, d, a| to_string(vm, d.0, &arg(a, 0)));
    method::<Y>(vm, proto, "toJSON", 0, |vm, d, _| to_string(vm, d.0, &Value::Undefined));
    method::<Y>(vm, proto, "toLocaleString", 0, |vm, d, a| {
        temporal_to_locale_string(vm, Temporal::PlainYearMonth(d.0), &arg(a, 0), &arg(a, 1))
    });
    method::<Y>(vm, proto, "toPlainDate", 1, |vm, d, a| to_plain_date(vm, d.0, &arg(a, 0)));
}
