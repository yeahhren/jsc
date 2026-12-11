use crate::value::View;
use super::{install_global, link_constructor};
use crate::convert::{number_to_jsstr, trim_gen, Unit};
use crate::string::JsStr;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

fn this_number(vm: &mut Vm, this: &Value) -> JsResult<f64> {
    match this.view() {
        View::Num(n) => return Ok(n),
        View::Obj(o) => {
            if let Class::Number(n) = &o.borrow().class {
                return Ok(*n);
            }
        }
        _ => {}
    }
    vm.type_error("Number.prototype method called on incompatible receiver")
}

fn next_double(x: f64) -> f64 {
    if x.is_nan() || x == f64::INFINITY {
        return x;
    }
    if x == 0.0 {
        return f64::from_bits(1);
    }
    let bits = x.to_bits();
    f64::from_bits(if x > 0.0 { bits + 1 } else { bits - 1 })
}

fn to_radix_string(value: f64, radix: u32) -> String {
    let negative = value < 0.0;
    let value = value.abs();
    let mut integer = value.floor();
    let mut fraction = value - integer;
    let mut delta = (0.5 * (next_double(value) - value)).max(f64::from_bits(1));
    let mut frac_digits: Vec<u8> = Vec::new();
    let r = radix as f64;
    if fraction >= delta {
        loop {
            fraction *= r;
            delta *= r;
            let digit = fraction as usize;
            frac_digits.push(DIGITS[digit]);
            fraction -= digit as f64;
            if (fraction > 0.5 || (fraction == 0.5 && digit & 1 == 1)) && fraction + delta > 1.0 {
                loop {
                    match frac_digits.pop() {
                        None => {
                            integer += 1.0;
                            break;
                        }
                        Some(c) => {
                            let d = if c > b'9' { (c - b'a') as u32 + 10 } else { (c - b'0') as u32 };
                            if d + 1 < radix {
                                frac_digits.push(DIGITS[(d + 1) as usize]);
                                break;
                            }
                        }
                    }
                }
                break;
            }
            if fraction < delta {
                break;
            }
        }
    }
    let mut int_digits: Vec<u8> = Vec::new();
    while integer > 9007199254740992.0 {
        integer /= r;
        int_digits.push(b'0');
    }
    loop {
        let rem = integer % r;
        int_digits.push(DIGITS[rem as usize]);
        integer = (integer - rem) / r;
        if integer <= 0.0 {
            break;
        }
    }
    int_digits.reverse();
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    out.push_str(&String::from_utf8_lossy(&int_digits));
    if !frac_digits.is_empty() {
        out.push('.');
        out.push_str(&String::from_utf8_lossy(&frac_digits));
    }
    out
}

fn to_fixed_string(x: f64, digits: usize) -> String {
    let scale = 10f64.powi(digits as i32);
    let scaled = x * scale;
    if scaled.fract() == 0.5 && scaled / scale == x {
        let n = scaled.ceil();
        let text = format!("{n:.0}");
        return if digits == 0 {
            text
        } else {
            let padded = format!("{text:0>width$}", width = digits + 1);
            let split = padded.len() - digits;
            format!("{}.{}", &padded[..split], &padded[split..])
        };
    }
    format!("{x:.digits$}")
}

pub(crate) fn fixed_trimmed(x: f64, digits: usize) -> String {
    let t = to_fixed_string(x.abs(), digits);
    let t = if t.contains('.') { t.trim_end_matches('0').trim_end_matches('.').to_string() } else { t };
    if x < 0.0 && t != "0" {
        format!("-{t}")
    } else {
        t
    }
}

fn exponential_parts(x: f64, fraction_digits: Option<usize>) -> (String, i32) {
    let Some(d) = fraction_digits else {
        let text = format!("{x:e}");
        let (mantissa, exp) = text.split_once('e').unwrap_or((&text, "0"));
        return (mantissa.to_string(), exp.parse().unwrap_or(0));
    };
    let text = format!("{x:.800e}");
    let (mantissa, exp) = text.split_once('e').unwrap_or((&text, "0"));
    let mut e: i32 = exp.parse().unwrap_or(0);
    let mut digits: Vec<u8> = mantissa.bytes().filter(u8::is_ascii_digit).map(|b| b - b'0').collect();
    let round_up = digits.get(d + 1).is_some_and(|n| *n >= 5);
    digits.truncate(d + 1);
    if round_up {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, 1);
                digits.pop();
                e += 1;
                break;
            }
            i -= 1;
            if digits[i] == 9 {
                digits[i] = 0;
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let mut out = String::new();
    for (i, n) in digits.iter().enumerate() {
        if i == 1 {
            out.push('.');
        }
        out.push((b'0' + n) as char);
    }
    (out, e)
}

fn format_exponent(mantissa: &str, e: i32) -> String {
    format!("{mantissa}e{}{}", if e < 0 { '-' } else { '+' }, e.abs())
}

fn to_exponential(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let x = this_number(vm, this)?;
    let f = vm.to_integer_or_infinity(&arg(args, 0))?;
    if !x.is_finite() {
        return Ok(Value::Str(number_to_jsstr(x)));
    }
    if !(0.0..=100.0).contains(&f) {
        return vm.range_error("toExponential() argument must be between 0 and 100");
    }
    let (sign, x) = if x < 0.0 { ("-", -x) } else { ("", x) };
    let digits = if arg(args, 0).is_undefined() { None } else { Some(f as usize) };
    let (mantissa, e) = if x == 0.0 {
        let zeros = "0".repeat(digits.unwrap_or(0));
        (if zeros.is_empty() { "0".to_string() } else { format!("0.{zeros}") }, 0)
    } else {
        exponential_parts(x, digits)
    };
    Ok(Value::str(&format!("{sign}{}", format_exponent(&mantissa, e))))
}

fn to_precision(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let x = this_number(vm, this)?;
    if arg(args, 0).is_undefined() {
        return Ok(Value::Str(number_to_jsstr(x)));
    }
    let p = vm.to_integer_or_infinity(&arg(args, 0))?;
    if !x.is_finite() {
        return Ok(Value::Str(number_to_jsstr(x)));
    }
    if !(1.0..=100.0).contains(&p) {
        return vm.range_error("toPrecision() argument must be between 1 and 100");
    }
    let p = p as usize;
    let (sign, x) = if x < 0.0 { ("-", -x) } else { ("", x) };
    if x == 0.0 {
        let tail = if p > 1 { format!(".{}", "0".repeat(p - 1)) } else { String::new() };
        return Ok(Value::str(&format!("{sign}0{tail}")));
    }
    let (mantissa, e) = exponential_parts(x, Some(p - 1));
    let text = if e < -6 || e >= p as i32 {
        format_exponent(&mantissa, e)
    } else {
        let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
        if e >= 0 {
            let int_len = e as usize + 1;
            if int_len >= digits.len() {
                digits
            } else {
                format!("{}.{}", &digits[..int_len], &digits[int_len..])
            }
        } else {
            format!("0.{}{}", "0".repeat((-e - 1) as usize), digits)
        }
    };
    Ok(Value::str(&format!("{sign}{text}")))
}

fn number_to_string(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let x = this_number(vm, this)?;
    let radix = match arg(args, 0).view() {
        View::Undefined => 10.0,
        v => vm.to_integer_or_infinity(&v.to_value())?,
    };
    if !(2.0..=36.0).contains(&radix) {
        return vm.range_error("toString() radix must be between 2 and 36");
    }
    if radix == 10.0 || !x.is_finite() {
        return Ok(Value::Str(number_to_jsstr(x)));
    }
    Ok(Value::str(&to_radix_string(x, radix as u32)))
}

fn to_fixed(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let x = this_number(vm, this)?;
    let f = vm.to_integer_or_infinity(&arg(args, 0))?;
    if !(0.0..=100.0).contains(&f) {
        return vm.range_error("toFixed() digits argument must be between 0 and 100");
    }
    if !x.is_finite() || x.abs() >= 1e21 {
        return Ok(Value::Str(number_to_jsstr(x)));
    }
    let (sign, abs) = if x < 0.0 { ("-", -x) } else { ("", x.abs()) };
    let body = to_fixed_string(abs, f as usize);
    let negative_zero = body.chars().all(|c| c == '0' || c == '.');
    Ok(Value::str(&format!("{}{body}", if negative_zero && x == 0.0 { "" } else { sign })))
}

pub fn parse_float_str(s: &JsStr) -> f64 {
    match s.repr() {
        crate::string::Repr::L(b) => parse_float_gen(b),
        crate::string::Repr::W(w) => parse_float_gen(w),
    }
}

pub fn parse_int_str(s: &JsStr, radix: i32) -> f64 {
    match s.repr() {
        crate::string::Repr::L(b) => parse_int_gen(b, radix),
        crate::string::Repr::W(w) => parse_int_gen(w, radix),
    }
}

pub fn parse_float_units(units: &[u16]) -> f64 {
    parse_float_gen(units)
}

pub fn parse_int_units(units: &[u16], radix: i32) -> f64 {
    parse_int_gen(units, radix)
}

fn parse_float_gen<T: Unit>(units: &[T]) -> f64 {
    let trimmed = trim_gen(units, true, false);
    let ascii = trimmed.iter().position(|&u| u.u() >= 0x80).unwrap_or(trimmed.len());
    let t = &trimmed[..ascii];
    let mut stack = [0u8; 64];
    let heap: Vec<u8>;
    let b: &[u8] = if t.len() <= stack.len() {
        for (o, &u) in stack.iter_mut().zip(t) {
            *o = u.u() as u8;
        }
        &stack[..t.len()]
    } else {
        heap = t.iter().map(|&u| u.u() as u8).collect();
        &heap
    };
    let text = unsafe { std::str::from_utf8_unchecked(b) };
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    if text[i..].starts_with("Infinity") {
        return if b.first() == Some(&b'-') { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    let start_digits = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut seen = i > start_digits;
    if i < b.len() && b[i] == b'.' {
        let mut j = i + 1;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > i + 1 || seen {
            seen |= j > i + 1;
            i = j;
        }
    }
    if !seen {
        return f64::NAN;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let e = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > e {
            i = j;
        }
    }
    text[..i].parse::<f64>().unwrap_or(f64::NAN)
}

fn parse_int_gen<T: Unit>(units: &[T], radix: i32) -> f64 {
    let t = trim_gen(units, true, false);
    let at = |i: usize| t[i].u();
    let mut i = 0;
    let mut sign = 1.0;
    if i < t.len() && (at(i) == b'+' as u16 || at(i) == b'-' as u16) {
        if at(i) == b'-' as u16 {
            sign = -1.0;
        }
        i += 1;
    }
    let mut radix = radix;
    let mut strip_prefix = true;
    if radix != 0 {
        if !(2..=36).contains(&radix) {
            return f64::NAN;
        }
        if radix != 16 {
            strip_prefix = false;
        }
    } else {
        radix = 10;
    }
    if strip_prefix && i + 1 < t.len() && at(i) == b'0' as u16 && (at(i + 1) == b'x' as u16 || at(i + 1) == b'X' as u16) {
        i += 2;
        radix = 16;
    }
    if radix == 10 {
        let start = i;
        while i < t.len() && (b'0' as u16..=b'9' as u16).contains(&at(i)) {
            i += 1;
        }
        if i == start {
            return f64::NAN;
        }
        if i - start <= 15 {
            let mut v = 0f64;
            for k in start..i {
                v = v * 10.0 + (at(k) - b'0' as u16) as f64;
            }
            return sign * v;
        }
        let s: String = (start..i).map(|k| at(k) as u8 as char).collect();
        return sign * s.parse::<f64>().unwrap_or(f64::NAN);
    }
    let mut value = 0f64;
    let mut any = false;
    while i < t.len() {
        let Some(d) = char::from_u32(at(i) as u32).and_then(|c| c.to_digit(radix as u32)) else {
            break;
        };
        value = value * radix as f64 + d as f64;
        any = true;
        i += 1;
    }
    if !any {
        return f64::NAN;
    }
    sign * value
}

fn is_integral(n: f64) -> bool {
    n.is_finite() && n.trunc() == n
}

fn init_statics(vm: &mut Vm, ctor: &Obj) {
    for (name, v) in [
        ("MAX_SAFE_INTEGER", 9007199254740991.0),
        ("MIN_SAFE_INTEGER", -9007199254740991.0),
        ("EPSILON", f64::EPSILON),
        ("MAX_VALUE", f64::MAX),
        ("MIN_VALUE", 5e-324),
        ("NaN", f64::NAN),
        ("POSITIVE_INFINITY", f64::INFINITY),
        ("NEGATIVE_INFINITY", f64::NEG_INFINITY),
    ] {
        ctor.set_raw(name, Value::Num(v), 0);
    }
    gate!("Number__isFinite", vm, ctor, vm.def_fn(ctor, "isFinite", 1, |_, _, args, _| {
        Ok(Value::Bool(matches!(arg(args, 0).view(), View::Num(n) if n.is_finite())))
    }));
    gate!("Number__isNaN", vm, ctor, vm.def_fn(ctor, "isNaN", 1, |_, _, args, _| Ok(Value::Bool(matches!(arg(args, 0).view(), View::Num(n) if n.is_nan())))));
    gate!("Number__isInteger", vm, ctor, vm.def_fn(ctor, "isInteger", 1, |_, _, args, _| {
        Ok(Value::Bool(matches!(arg(args, 0).view(), View::Num(n) if is_integral(n))))
    }));
    gate!("Number__isSafeInteger", vm, ctor, vm.def_fn(ctor, "isSafeInteger", 1, |_, _, args, _| {
        Ok(Value::Bool(matches!(arg(args, 0).view(), View::Num(n) if is_integral(n) && n.abs() <= 9007199254740991.0)))
    }));
}

fn init_globals(vm: &mut Vm, ctor: &Obj) {
    let parse_float = vm.native_fn("parseFloat", 1, |vm, _, args, _| {
        let s = vm.to_string(&arg(args, 0))?;
        Ok(Value::Num(parse_float_str(&s)))
    });
    let parse_int = vm.native_fn("parseInt", 2, |vm, _, args, _| {
        let s = vm.to_string(&arg(args, 0))?;
        let radix = vm.to_int32(&arg(args, 1))?;
        Ok(Value::Num(parse_int_str(&s, radix)))
    });
    ctor.set_raw("parseFloat", Value::Obj(parse_float.clone()), crate::property::HIDDEN);
    ctor.set_raw("parseInt", Value::Obj(parse_int.clone()), crate::property::HIDDEN);
    install_global(vm, "parseFloat", Value::Obj(parse_float));
    install_global(vm, "parseInt", Value::Obj(parse_int));
    let is_nan = vm.native_fn("isNaN", 1, |vm, _, args, _| Ok(Value::Bool(vm.to_number(&arg(args, 0))?.is_nan())));
    let is_finite =
        vm.native_fn("isFinite", 1, |vm, _, args, _| Ok(Value::Bool(vm.to_number(&arg(args, 0))?.is_finite())));
    install_global(vm, "isNaN", Value::Obj(is_nan));
    install_global(vm, "isFinite", Value::Obj(is_finite));
}

pub fn init(vm: &mut Vm) {
    let proto = vm.intr.number_proto.clone();
    let ctor = vm.native_ctor("Number", 1, |vm, _, args, nt| {
        let n = match args.first() {
            None => 0.0,
            Some(v) => match vm.to_primitive(v, crate::convert::Hint::Number)?.view() {
                View::BigInt(b) => crate::bigint::to_f64(&b),
                other => vm.to_number(&other.to_value())?,
            },
        };
        match nt {
            None => Ok(Value::Num(n)),
            Some(nt) => {
                let default = vm.intr.number_proto.clone();
                let proto = vm.proto_from_constructor(nt, &default)?;
                Ok(Value::Obj(Obj::new(Some(proto), Class::Number(n))))
            }
        }
    });
    link_constructor(vm, "Number", "Number.prototype", &ctor, &proto);
    init_statics(vm, &ctor);
    init_globals(vm, &ctor);
    gate!("Number_prototype__toString", vm, proto, vm.def_fn(&proto, "toString", 1, |vm, this, args, _| number_to_string(vm, this, args)));
    gate!("Number_prototype__toLocaleString", vm, proto, vm.def_fn(&proto, "toLocaleString", 0, |vm, this, args, _| {
        let n = this_number(vm, this)?;
        crate::features::locale_fns::number_to_locale_string(vm, n, args)
    }));
    gate!("Number_prototype__valueOf", vm, proto, vm.def_fn(&proto, "valueOf", 0, |vm, this, _, _| Ok(Value::Num(this_number(vm, this)?))));
    gate!("Number_prototype__toFixed", vm, proto, vm.def_fn(&proto, "toFixed", 1, |vm, this, args, _| to_fixed(vm, this, args)));
    gate!("Number_prototype__toExponential", vm, proto, vm.def_fn(&proto, "toExponential", 1, |vm, this, args, _| to_exponential(vm, this, args)));
    gate!("Number_prototype__toPrecision", vm, proto, vm.def_fn(&proto, "toPrecision", 1, |vm, this, args, _| to_precision(vm, this, args)));
}
