use crate::value::View;
use super::{new_plain_year_month, to_plain_year_month, YEAR_MONTH_FIELDS};
use crate::builtins::intl::hooks::{temporal_to_locale_string, Temporal};
use crate::builtins::temporal::arith::add_date_unbounded;
use crate::builtins::temporal::cal::{year_month_reference, Cal};
use crate::builtins::temporal::calendar::regulate_date;
use crate::builtins::temporal::convert::reject_calendar_or_zone;
use crate::builtins::temporal::diff::{compare_dates, difference_date};
use crate::builtins::temporal::dur::Dur;
use crate::builtins::temporal::duration::convert::{create_duration, to_duration};
use crate::builtins::temporal::fields::{era_bits, merge_date_fields, read_fields, year_month_to_fields, DAY};
use crate::builtins::temporal::format::{calendar_suffix, format_date, format_year_month};
use crate::builtins::temporal::host::{create, method, PlainDateData, PlainYearMonthData};
use crate::builtins::temporal::iso::{add_days, local_epoch_ns, IsoDate, IsoDateTime};
use crate::builtins::temporal::options::{get_overflow, get_show_calendar, options_object, Overflow, Show};
use crate::builtins::temporal::resolve::{date_from_fields, year_month_from_fields};
use crate::builtins::temporal::round::round_relative;
use crate::builtins::temporal::settings::difference_settings;
use crate::builtins::temporal::units::{Unit, UnitGroup};
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn first_of_month(vm: &mut Vm, cal: Cal, ym: IsoDate) -> JsResult<IsoDate> {
    if cal.is_iso() {
        return regulate_date(vm, ym.year as i128, ym.month as i128, 1, Overflow::Constrain);
    }
    Ok(year_month_reference(cal, ym))
}

fn add_duration(vm: &mut Vm, ym: PlainYearMonthData, like: &Value, options: &Value, negate: bool) -> JsResult<Value> {
    let mut dur = to_duration(vm, like)?;
    if negate {
        dur = dur.negated();
    }
    let opts = options_object(vm, options)?;
    let overflow = get_overflow(vm, &opts)?;
    if dur.weeks != 0 || dur.days != 0 || dur.time_ns() != 0 {
        return vm.range_error("PlainYearMonth arithmetic only supports years and months");
    }
    let cal = ym.1;
    let start = first_of_month(vm, cal, ym.0)?;
    let base = if dur.sign() < 0 {
        let next = add_date_unbounded(vm, cal, start, 0, 1, 0, 0, Overflow::Constrain)?;
        add_days(next, -1)
    } else {
        start
    };
    let dd = dur.without_time();
    if overflow == Overflow::Reject && !cal.is_iso() {
        add_date_unbounded(vm, cal, start, dd.years, dd.months, dd.weeks, dd.days, Overflow::Reject)?;
    }
    let added = add_date_unbounded(vm, cal, base, dd.years, dd.months, dd.weeks, dd.days, Overflow::Constrain)?;
    let r = year_month_from_fields(vm, cal, &year_month_to_fields(cal, added), overflow)?;
    Ok(new_plain_year_month(vm, r, cal))
}

fn with(vm: &mut Vm, ym: PlainYearMonthData, like: &Value, options: &Value) -> JsResult<Value> {
    let View::Obj(o) = like.view() else {
        return vm.type_error("argument must be an object");
    };
    reject_calendar_or_zone(vm, o)?;
    let p = read_fields(vm, o, YEAR_MONTH_FIELDS | era_bits(ym.1), 0, true)?;
    let f = merge_date_fields(year_month_to_fields(ym.1, ym.0), &p);
    let opts = options_object(vm, options)?;
    let overflow = get_overflow(vm, &opts)?;
    let r = year_month_from_fields(vm, ym.1, &f, overflow)?;
    Ok(new_plain_year_month(vm, r, ym.1))
}

fn difference(vm: &mut Vm, ym: PlainYearMonthData, other: &Value, options: &Value, since: bool) -> JsResult<Value> {
    let other = to_plain_year_month(vm, other, &Value::Undefined)?;
    if other.1 != ym.1 {
        return vm.range_error("calendars must match");
    }
    let cal = ym.1;
    let opts = options_object(vm, options)?;
    let s = difference_settings(vm, since, &opts, UnitGroup::Date, &[Unit::Week, Unit::Day], Unit::Month, Unit::Year)?;
    if compare_dates(ym.0, other.0) == 0 {
        return create_duration(vm, Dur::default());
    }
    let this_date = first_of_month(vm, cal, ym.0)?;
    let other_date = first_of_month(vm, cal, other.0)?;
    let mut internal = difference_date(cal, this_date, other_date, s.largest);
    if s.smallest != Unit::Month || s.inc != 1 {
        let origin = IsoDateTime::midnight(this_date);
        let dest_ns = local_epoch_ns(&IsoDateTime::midnight(other_date));
        internal = round_relative(vm, internal, dest_ns, &origin, cal, None, s.largest, s.inc, s.smallest, s.mode)?;
    }
    let mut d = internal.to_dur(Unit::Day);
    if since {
        d = d.negated();
    }
    create_duration(vm, d)
}

fn to_string(vm: &mut Vm, ym: PlainYearMonthData, options: &Value) -> JsResult<Value> {
    let opts = options_object(vm, options)?;
    let show = get_show_calendar(vm, &opts)?;
    let full = matches!(show, Show::Always | Show::Critical) || !ym.1.is_iso();
    let body = if full { format_date(ym.0) } else { format_year_month(ym.0) };
    Ok(Value::str(&format!("{body}{}", calendar_suffix(show, ym.1))))
}

fn to_plain_date(vm: &mut Vm, ym: PlainYearMonthData, item: &Value) -> JsResult<Value> {
    let View::Obj(o) = item.view() else {
        return vm.type_error("argument must be an object");
    };
    let input = read_fields(vm, o, DAY, 0, false)?;
    let f = merge_date_fields(year_month_to_fields(ym.1, ym.0), &input);
    let d = date_from_fields(vm, ym.1, &f, Overflow::Constrain)?;
    Ok(create(vm, PlainDateData(d, ym.1)))
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    type Y = PlainYearMonthData;
    method::<Y>(vm, proto, "add", 1, |vm, d, a| add_duration(vm, d, &arg(a, 0), &arg(a, 1), false));
    method::<Y>(vm, proto, "subtract", 1, |vm, d, a| add_duration(vm, d, &arg(a, 0), &arg(a, 1), true));
    method::<Y>(vm, proto, "with", 1, |vm, d, a| with(vm, d, &arg(a, 0), &arg(a, 1)));
    method::<Y>(vm, proto, "until", 1, |vm, d, a| difference(vm, d, &arg(a, 0), &arg(a, 1), false));
    method::<Y>(vm, proto, "since", 1, |vm, d, a| difference(vm, d, &arg(a, 0), &arg(a, 1), true));
    method::<Y>(vm, proto, "equals", 1, |vm, d, a| {
        let other = to_plain_year_month(vm, &arg(a, 0), &Value::Undefined)?;
        Ok(Value::Bool(d.0 == other.0 && d.1 == other.1))
    });
    method::<Y>(vm, proto, "toString", 0, |vm, d, a| to_string(vm, d, &arg(a, 0)));
    method::<Y>(vm, proto, "toJSON", 0, |vm, d, _| to_string(vm, d, &Value::Undefined));
    method::<Y>(vm, proto, "toLocaleString", 0, |vm, d, a| {
        temporal_to_locale_string(vm, Temporal::PlainYearMonth(d.0, d.1), &arg(a, 0), &arg(a, 1))
    });
    method::<Y>(vm, proto, "toPlainDate", 1, |vm, d, a| to_plain_date(vm, d, &arg(a, 0)));
}
