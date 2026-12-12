use crate::value::View;
use crate::bigint::{as_int_n, as_uint_n};
use crate::builtins::bigint::to_bigint;
use crate::convert::to_int32_f64;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use num_bigint::BigInt;
use num_traits::ToPrimitive;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    Int8,
    Uint8,
    Uint8C,
    Int16,
    Uint16,
    Int32,
    Uint32,
    Float16,
    Float32,
    Float64,
    BigInt64,
    BigUint64,
}

impl Kind {
    pub const ALL: [Kind; 12] = [
        Kind::Int8,
        Kind::Uint8,
        Kind::Uint8C,
        Kind::Int16,
        Kind::Uint16,
        Kind::Int32,
        Kind::Uint32,
        Kind::Float16,
        Kind::Float32,
        Kind::Float64,
        Kind::BigInt64,
        Kind::BigUint64,
    ];

    pub fn size(self) -> usize {
        match self {
            Kind::Int8 | Kind::Uint8 | Kind::Uint8C => 1,
            Kind::Int16 | Kind::Uint16 | Kind::Float16 => 2,
            Kind::Int32 | Kind::Uint32 | Kind::Float32 => 4,
            Kind::Float64 | Kind::BigInt64 | Kind::BigUint64 => 8,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Int8 => "Int8Array",
            Kind::Uint8 => "Uint8Array",
            Kind::Uint8C => "Uint8ClampedArray",
            Kind::Int16 => "Int16Array",
            Kind::Uint16 => "Uint16Array",
            Kind::Int32 => "Int32Array",
            Kind::Uint32 => "Uint32Array",
            Kind::Float16 => "Float16Array",
            Kind::Float32 => "Float32Array",
            Kind::Float64 => "Float64Array",
            Kind::BigInt64 => "BigInt64Array",
            Kind::BigUint64 => "BigUint64Array",
        }
    }

    pub fn proto_key(self) -> &'static str {
        match self {
            Kind::Int8 => "Int8Array.prototype",
            Kind::Uint8 => "Uint8Array.prototype",
            Kind::Uint8C => "Uint8ClampedArray.prototype",
            Kind::Int16 => "Int16Array.prototype",
            Kind::Uint16 => "Uint16Array.prototype",
            Kind::Int32 => "Int32Array.prototype",
            Kind::Uint32 => "Uint32Array.prototype",
            Kind::Float16 => "Float16Array.prototype",
            Kind::Float32 => "Float32Array.prototype",
            Kind::Float64 => "Float64Array.prototype",
            Kind::BigInt64 => "BigInt64Array.prototype",
            Kind::BigUint64 => "BigUint64Array.prototype",
        }
    }

    pub fn is_bigint(self) -> bool {
        matches!(self, Kind::BigInt64 | Kind::BigUint64)
    }
}

pub fn to_numeric_for(vm: &mut Vm, kind: Kind, v: &Value) -> JsResult<Value> {
    if kind.is_bigint() {
        Ok(Value::BigInt(to_bigint(vm, v)?))
    } else {
        Ok(Value::Num(vm.to_number(v)?))
    }
}

fn f64_to_f16_bits(x: f64) -> u16 {
    let sign: u16 = if x.is_sign_negative() { 0x8000 } else { 0 };
    if x.is_nan() {
        return 0x7e00;
    }
    let a = x.abs();
    if a >= 65520.0 {
        return sign | 0x7c00;
    }
    if a < 6.103515625e-05 {
        let r = (a * 16777216.0).round_ties_even() as u16;
        return sign | r;
    }
    let mut e = ((a.to_bits() >> 52) & 0x7ff) as i32 - 1023;
    let mut r = (a * 2f64.powi(10 - e)).round_ties_even() as u32;
    if r == 2048 {
        e += 1;
        r = 1024;
    }
    if e > 15 {
        return sign | 0x7c00;
    }
    sign | (((e + 15) as u16) << 10) | (r as u16 - 1024)
}

pub fn round_to_f16(x: f64) -> f64 {
    f16_bits_to_f64(f64_to_f16_bits(x))
}

fn f16_bits_to_f64(h: u16) -> f64 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let e = ((h >> 10) & 0x1f) as i32;
    let m = (h & 0x3ff) as f64;
    let v = match e {
        0 => m * 2f64.powi(-24),
        31 if m == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        _ => (1.0 + m / 1024.0) * 2f64.powi(e - 15),
    };
    sign * v
}

fn clamp_u8(n: f64) -> u8 {
    if n.is_nan() || n <= 0.0 {
        0
    } else if n >= 255.0 {
        255
    } else {
        n.round_ties_even() as u8
    }
}

fn bigint_bits(b: &BigInt) -> u64 {
    as_uint_n(64, b).to_u64().unwrap_or(0)
}

pub fn to_bits(kind: Kind, v: &Value) -> u64 {
    if let View::BigInt(b) = v.view() {
        return bigint_bits(b);
    }
    let n = match v.view() {
        View::Num(n) => n,
        _ => f64::NAN,
    };
    match kind {
        Kind::Int8 | Kind::Uint8 | Kind::Int16 | Kind::Uint16 | Kind::Int32 | Kind::Uint32 => {
            to_int32_f64(n) as u32 as u64
        }
        Kind::Uint8C => clamp_u8(n) as u64,
        Kind::Float16 => f64_to_f16_bits(n) as u64,
        Kind::Float32 => (n as f32).to_bits() as u64,
        Kind::Float64 => n.to_bits(),
        Kind::BigInt64 | Kind::BigUint64 => 0,
    }
}

pub fn from_bits(kind: Kind, bits: u64) -> Value {
    match kind {
        Kind::Int8 => Value::Num(bits as u8 as i8 as f64),
        Kind::Uint8 | Kind::Uint8C => Value::Num(bits as u8 as f64),
        Kind::Int16 => Value::Num(bits as u16 as i16 as f64),
        Kind::Uint16 => Value::Num(bits as u16 as f64),
        Kind::Int32 => Value::Num(bits as u32 as i32 as f64),
        Kind::Uint32 => Value::Num(bits as u32 as f64),
        Kind::Float16 => Value::Num(f16_bits_to_f64(bits as u16)),
        Kind::Float32 => Value::Num(f32::from_bits(bits as u32) as f64),
        Kind::Float64 => Value::Num(f64::from_bits(bits)),
        Kind::BigInt64 => Value::BigInt(crate::bigint::BigRef::new(as_int_n(64, &BigInt::from(bits)))),
        Kind::BigUint64 => Value::BigInt(crate::bigint::BigRef::new(BigInt::from(bits))),
    }
}

pub fn encode(kind: Kind, v: &Value, little: bool) -> Vec<u8> {
    let bits = to_bits(kind, v).to_le_bytes();
    let mut out = bits[..kind.size()].to_vec();
    if !little {
        out.reverse();
    }
    out
}

pub fn decode(kind: Kind, bytes: &[u8], little: bool) -> Value {
    let mut buf = [0u8; 8];
    let n = kind.size().min(bytes.len());
    buf[..n].copy_from_slice(&bytes[..n]);
    if !little {
        buf[..n].reverse();
    }
    from_bits(kind, u64::from_le_bytes(buf))
}
