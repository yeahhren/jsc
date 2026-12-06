use super::part::parts_array;
use super::range::{range_array, range_parts, range_string};
use super::settings::{Grouping, Notation, RoundKind, Settings, SignDisplay, Style};
use super::value::{to_num, Num};
use super::NumberFormatData;
use crate::builtins::arraybuffer::def_getter;
use crate::builtins::intl::legacy;
use crate::native::arg;
use crate::object::Obj;
use crate::property::{PropKey, ALL};
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

fn this_nf(vm: &mut Vm, this: &Value, method: &str) -> JsResult<Rc<NumberFormatData>> {
    legacy::unwrap(vm, "NumberFormat", this, method)
}

fn bound_format(vm: &mut Vm, data: &Rc<NumberFormatData>) -> Obj {
    if let Some(f) = data.bound.borrow().as_ref() {
        return f.clone();
    }
    let captured = data.clone();
    let f = vm.native_fn("", 1, move |vm, _, args, _| {
        let n = to_num(vm, &arg(args, 0))?;
        Ok(Value::str(&captured.formatter.format(&n)))
    });
    *data.bound.borrow_mut() = Some(f.clone());
    f
}

fn range_args(vm: &mut Vm, args: &[Value]) -> JsResult<(Num, Num)> {
    let (a, b) = (arg(args, 0), arg(args, 1));
    if a.is_undefined() || b.is_undefined() {
        return vm.type_error("start and end are required");
    }
    let x = to_num(vm, &a)?;
    let y = to_num(vm, &b)?;
    if matches!(x, Num::NaN) || matches!(y, Num::NaN) {
        return vm.range_error("start and end must not be NaN");
    }
    Ok((x, y))
}

fn set(o: &Obj, key: &str, v: Value) {
    o.set_raw(PropKey::name(key), v, ALL);
}

fn grouping_value(g: Grouping) -> Value {
    match g {
        Grouping::Off => Value::Bool(false),
        Grouping::Auto => Value::str("auto"),
        Grouping::Always => Value::str("always"),
        Grouping::Min2 => Value::str("min2"),
    }
}

fn sign_name(s: SignDisplay) -> &'static str {
    match s {
        SignDisplay::Auto => "auto",
        SignDisplay::Never => "never",
        SignDisplay::Always => "always",
        SignDisplay::ExceptZero => "exceptZero",
        SignDisplay::Negative => "negative",
    }
}

fn style_fields(o: &Obj, s: &Settings) {
    let name = match s.style {
        Style::Decimal => "decimal",
        Style::Percent => "percent",
        Style::Currency => "currency",
        Style::Unit => "unit",
    };
    set(o, "style", Value::str(name));
    if let Some(c) = &s.currency {
        set(o, "currency", Value::str(c));
        set(o, "currencyDisplay", Value::str(&s.currency_display));
        set(o, "currencySign", Value::str(&s.currency_sign));
    }
    if let Some(u) = &s.unit {
        set(o, "unit", Value::str(u));
        set(o, "unitDisplay", Value::str(&s.unit_display));
    }
}

fn digit_fields(o: &Obj, s: &Settings) {
    let d = &s.digits;
    set(o, "minimumIntegerDigits", Value::Num(d.min_int as f64));
    if d.kind != RoundKind::Significant {
        set(o, "minimumFractionDigits", Value::Num(d.min_frac as f64));
        set(o, "maximumFractionDigits", Value::Num(d.max_frac as f64));
    }
    if d.kind != RoundKind::Fraction {
        set(o, "minimumSignificantDigits", Value::Num(d.min_sig as f64));
        set(o, "maximumSignificantDigits", Value::Num(d.max_sig as f64));
    }
}

fn resolved_options(vm: &mut Vm, data: &NumberFormatData) -> Value {
    let s = &data.formatter.settings;
    let o = vm.new_object();
    set(&o, "locale", Value::str(&s.locale.to_string()));
    set(&o, "numberingSystem", Value::str(&s.numbering_system));
    style_fields(&o, s);
    digit_fields(&o, s);
    set(&o, "useGrouping", grouping_value(s.grouping));
    let notation = match s.notation {
        Notation::Standard => "standard",
        Notation::Scientific => "scientific",
        Notation::Engineering => "engineering",
        Notation::Compact => "compact",
    };
    set(&o, "notation", Value::str(notation));
    if s.notation == Notation::Compact {
        set(&o, "compactDisplay", Value::str(&s.compact_display));
    }
    set(&o, "signDisplay", Value::str(sign_name(s.sign_display)));
    set(&o, "roundingIncrement", Value::Num(s.digits.increment as f64));
    set(&o, "roundingMode", Value::str(s.digits.mode.name()));
    set(&o, "roundingPriority", Value::str(s.digits.priority));
    let trailing = if s.digits.strip_trailing { "stripIfInteger" } else { "auto" };
    set(&o, "trailingZeroDisplay", Value::str(trailing));
    Value::Obj(o)
}

pub fn init(vm: &mut Vm, proto: &Obj) {
    def_getter(vm, proto, PropKey::name("format"), "format", |vm, this| {
        let data = this_nf(vm, this, "format")?;
        Ok(Value::Obj(bound_format(vm, &data)))
    });
    vm.def_fn(proto, "formatToParts", 1, |vm, this, args, _| {
        let data = this_nf(vm, this, "formatToParts")?;
        let n = to_num(vm, &arg(args, 0))?;
        Ok(parts_array(vm, &data.formatter.format_parts(&n)))
    });
    vm.def_fn(proto, "resolvedOptions", 0, |vm, this, _, _| {
        let data = this_nf(vm, this, "resolvedOptions")?;
        Ok(resolved_options(vm, &data))
    });
    vm.def_fn(proto, "formatRange", 2, |vm, this, args, _| {
        let data = this_nf(vm, this, "formatRange")?;
        let (x, y) = range_args(vm, args)?;
        Ok(Value::str(&range_string(&range_parts(&data.formatter, &x, &y))))
    });
    vm.def_fn(proto, "formatRangeToParts", 2, |vm, this, args, _| {
        let data = this_nf(vm, this, "formatRangeToParts")?;
        let (x, y) = range_args(vm, args)?;
        Ok(range_array(vm, &range_parts(&data.formatter, &x, &y)))
    });
}
