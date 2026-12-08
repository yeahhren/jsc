use super::install_global;
use crate::native::arg;
use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, CONFIGURABLE, HIDDEN};
use crate::value::{JsResult, Value, View};
use crate::vecloop::{span_of, Span};
use crate::vm::Vm;

#[derive(Clone, Copy, PartialEq, Eq)]
enum K {
    F32,
    F64,
    I32,
}

impl K {
    fn lanes(self) -> usize {
        if self == K::F64 {
            2
        } else {
            4
        }
    }

    fn name(self) -> &'static str {
        match self {
            K::F32 => "Float32x4",
            K::F64 => "Float64x2",
            K::I32 => "Int32x4",
        }
    }

    fn proto_key(self) -> &'static str {
        match self {
            K::F32 => "SIMD.Float32x4.prototype",
            K::F64 => "SIMD.Float64x2.prototype",
            K::I32 => "SIMD.Int32x4.prototype",
        }
    }

    fn float(self) -> bool {
        self != K::I32
    }
}

#[derive(Clone, Copy)]
struct V128 {
    kind: K,
    b: [u8; 16],
}

impl V128 {
    fn f32s(&self) -> [f32; 4] {
        let mut o = [0f32; 4];
        for i in 0..4 {
            o[i] = f32::from_le_bytes(self.b[i * 4..i * 4 + 4].try_into().unwrap());
        }
        o
    }

    fn f64s(&self) -> [f64; 2] {
        let mut o = [0f64; 2];
        for i in 0..2 {
            o[i] = f64::from_le_bytes(self.b[i * 8..i * 8 + 8].try_into().unwrap());
        }
        o
    }

    fn i32s(&self) -> [i32; 4] {
        let mut o = [0i32; 4];
        for i in 0..4 {
            o[i] = i32::from_le_bytes(self.b[i * 4..i * 4 + 4].try_into().unwrap());
        }
        o
    }

    fn from_f32s(a: [f32; 4]) -> V128 {
        let mut b = [0u8; 16];
        for i in 0..4 {
            b[i * 4..i * 4 + 4].copy_from_slice(&a[i].to_le_bytes());
        }
        V128 { kind: K::F32, b }
    }

    fn from_f64s(a: [f64; 2]) -> V128 {
        let mut b = [0u8; 16];
        for i in 0..2 {
            b[i * 8..i * 8 + 8].copy_from_slice(&a[i].to_le_bytes());
        }
        V128 { kind: K::F64, b }
    }

    fn from_i32s(a: [i32; 4]) -> V128 {
        let mut b = [0u8; 16];
        for i in 0..4 {
            b[i * 4..i * 4 + 4].copy_from_slice(&a[i].to_le_bytes());
        }
        V128 { kind: K::I32, b }
    }

    fn lane(&self, i: usize) -> f64 {
        match self.kind {
            K::F32 => self.f32s()[i] as f64,
            K::F64 => self.f64s()[i],
            K::I32 => self.i32s()[i] as f64,
        }
    }

    fn from_lanes(kind: K, x: &[f64]) -> V128 {
        match kind {
            K::F32 => V128::from_f32s([x[0] as f32, x[1] as f32, x[2] as f32, x[3] as f32]),
            K::F64 => V128::from_f64s([x[0], x[1]]),
            K::I32 => V128::from_i32s([to_i32(x[0]), to_i32(x[1]), to_i32(x[2]), to_i32(x[3])]),
        }
    }

    fn reinterpret(&self, kind: K) -> V128 {
        V128 { kind, b: self.b }
    }

    fn bits(&self) -> u128 {
        u128::from_le_bytes(self.b)
    }

    fn from_bits(kind: K, x: u128) -> V128 {
        V128 { kind, b: x.to_le_bytes() }
    }
}

fn to_i32(x: f64) -> i32 {
    crate::convert::to_int32_f64(x)
}

fn make(vm: &mut Vm, v: V128) -> Value {
    let proto = vm.intr.protos.get(v.kind.proto_key()).cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    Value::Obj(Obj::new(Some(proto), Class::Host(Box::new(v))))
}

fn get(vm: &mut Vm, args: &[Value], i: usize, k: K) -> JsResult<V128> {
    if let View::Obj(o) = arg(args, i).view() {
        if let Class::Host(h) = &o.borrow().class {
            if let Some(v) = h.downcast_ref::<V128>() {
                if v.kind == k {
                    return Ok(*v);
                }
            }
        }
    }
    vm.type_error(&format!("SIMD.{} expected", k.name()))
}

fn lane_index(vm: &mut Vm, args: &[Value], i: usize, n: usize) -> JsResult<usize> {
    let x = vm.to_number(&arg(args, i))?;
    if x.fract() != 0.0 || x < 0.0 || x >= n as f64 {
        return vm.range_error("SIMD lane index out of range");
    }
    Ok(x as usize)
}

fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_negative() {
            a
        } else {
            b
        }
    } else if a < b {
        a
    } else {
        b
    }
}

fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_negative() {
            b
        } else {
            a
        }
    } else if a > b {
        a
    } else {
        b
    }
}

fn binary(k: K, a: &V128, b: &V128, op: u8) -> V128 {
    match k {
        K::F32 => {
            let (x, y) = (a.f32s(), b.f32s());
            let mut o = [0f32; 4];
            for i in 0..4 {
                o[i] = match op {
                    0 => x[i] + y[i],
                    1 => x[i] - y[i],
                    2 => x[i] * y[i],
                    3 => x[i] / y[i],
                    4 => js_min(x[i] as f64, y[i] as f64) as f32,
                    _ => js_max(x[i] as f64, y[i] as f64) as f32,
                };
            }
            V128::from_f32s(o)
        }
        K::F64 => {
            let (x, y) = (a.f64s(), b.f64s());
            let mut o = [0f64; 2];
            for i in 0..2 {
                o[i] = match op {
                    0 => x[i] + y[i],
                    1 => x[i] - y[i],
                    2 => x[i] * y[i],
                    3 => x[i] / y[i],
                    4 => js_min(x[i], y[i]),
                    _ => js_max(x[i], y[i]),
                };
            }
            V128::from_f64s(o)
        }
        K::I32 => {
            let (x, y) = (a.i32s(), b.i32s());
            let mut o = [0i32; 4];
            for i in 0..4 {
                o[i] = match op {
                    0 => x[i].wrapping_add(y[i]),
                    1 => x[i].wrapping_sub(y[i]),
                    2 => x[i].wrapping_mul(y[i]),
                    4 => x[i].min(y[i]),
                    _ => x[i].max(y[i]),
                };
            }
            V128::from_i32s(o)
        }
    }
}

fn unary(k: K, a: &V128, op: u8) -> V128 {
    match k {
        K::F32 => {
            let x = a.f32s();
            let mut o = [0f32; 4];
            for i in 0..4 {
                o[i] = match op {
                    0 => x[i].abs(),
                    1 => -x[i],
                    _ => x[i].sqrt(),
                };
            }
            V128::from_f32s(o)
        }
        K::F64 => {
            let x = a.f64s();
            let mut o = [0f64; 2];
            for i in 0..2 {
                o[i] = match op {
                    0 => x[i].abs(),
                    1 => -x[i],
                    _ => x[i].sqrt(),
                };
            }
            V128::from_f64s(o)
        }
        K::I32 => {
            let x = a.i32s();
            let mut o = [0i32; 4];
            for i in 0..4 {
                o[i] = match op {
                    0 => x[i].wrapping_abs(),
                    _ => x[i].wrapping_neg(),
                };
            }
            V128::from_i32s(o)
        }
    }
}

fn compare(k: K, a: &V128, b: &V128, op: u8) -> V128 {
    let n = k.lanes();
    let mut m = [0u8; 16];
    let w = 16 / n;
    for i in 0..n {
        let (x, y) = match k {
            K::I32 => (a.i32s()[i] as f64, b.i32s()[i] as f64),
            _ => (a.lane(i), b.lane(i)),
        };
        let t = match op {
            0 => x == y,
            1 => x != y,
            2 => x < y,
            3 => x <= y,
            4 => x > y,
            _ => x >= y,
        };
        if t {
            for j in 0..w {
                m[i * w + j] = 0xFF;
            }
        }
    }
    V128 { kind: k, b: m }
}

fn shuffle_lanes(k: K, srcs: &[&V128], idx: &[usize]) -> V128 {
    let n = k.lanes();
    let w = 16 / n;
    let mut o = [0u8; 16];
    for (i, ix) in idx.iter().enumerate() {
        let (s, l) = (ix / n, ix % n);
        o[i * w..i * w + w].copy_from_slice(&srcs[s].b[l * w..l * w + w]);
    }
    V128 { kind: k, b: o }
}

fn install_type(vm: &mut Vm, simd: &Obj, k: K) {
    let proto = vm.new_object();
    vm.intr.protos.insert(k.proto_key(), proto.clone());
    let n = k.lanes();
    let ctor = vm.native_fn(k.name(), n as u32, move |vm, _, args, _| {
        let mut xs = [0f64; 4];
        for i in 0..n {
            xs[i] = vm.to_number(&arg(args, i))?;
        }
        let v = V128::from_lanes(k, &xs[..n]);
        Ok(make(vm, v))
    });
    ctor.set_raw("prototype", Value::Obj(proto.clone()), 0);
    proto.set_raw("constructor", Value::Obj(ctor.clone()), HIDDEN);
    let tag = PropKey::Sym(vm.sym.to_string_tag.clone());
    proto.borrow_mut().props.insert(tag, Prop::data(Value::str(&format!("SIMD.{}", k.name())), CONFIGURABLE));

    vm.def_fn(&proto, "toString", 0, move |vm, this, _, _| {
        let v = get(vm, std::slice::from_ref(this), 0, k)?;
        let parts: Vec<String> = (0..n).map(|i| crate::convert::number_to_jsstr(v.lane(i)).to_rust()).collect();
        Ok(Value::str(&format!("SIMD.{}({})", k.name(), parts.join(", "))))
    });
    vm.def_fn(&proto, "toArray", 0, move |vm, this, _, _| {
        let v = get(vm, std::slice::from_ref(this), 0, k)?;
        let items: Vec<Value> = (0..n).map(|i| Value::Num(v.lane(i))).collect();
        Ok(Value::Obj(vm.new_array(items)))
    });

    vm.def_fn(&ctor, "splat", 1, move |vm, _, args, _| {
        let x = vm.to_number(&arg(args, 0))?;
        let v = V128::from_lanes(k, &[x, x, x, x]);
        Ok(make(vm, v))
    });
    vm.def_fn(&ctor, "check", 1, move |vm, _, args, _| {
        get(vm, args, 0, k)?;
        Ok(arg(args, 0))
    });

    let binops: &[(&str, u8)] = if k.float() { &[("add", 0), ("sub", 1), ("mul", 2), ("div", 3), ("min", 4), ("max", 5)] } else { &[("add", 0), ("sub", 1), ("mul", 2), ("min", 4), ("max", 5)] };
    for (name, op) in binops {
        let op = *op;
        vm.def_fn(&ctor, name, 2, move |vm, _, args, _| {
            let (a, b) = (get(vm, args, 0, k)?, get(vm, args, 1, k)?);
            let r = binary(k, &a, &b, op);
            Ok(make(vm, r))
        });
    }
    let unops: &[(&str, u8)] = if k.float() { &[("abs", 0), ("neg", 1), ("sqrt", 2)] } else { &[("abs", 0), ("neg", 1)] };
    for (name, op) in unops {
        let op = *op;
        vm.def_fn(&ctor, name, 1, move |vm, _, args, _| {
            let a = get(vm, args, 0, k)?;
            let r = unary(k, &a, op);
            Ok(make(vm, r))
        });
    }
    for (name, op) in [("equal", 0u8), ("notEqual", 1), ("lessThan", 2), ("lessThanOrEqual", 3), ("greaterThan", 4), ("greaterThanOrEqual", 5)] {
        vm.def_fn(&ctor, name, 2, move |vm, _, args, _| {
            let (a, b) = (get(vm, args, 0, k)?, get(vm, args, 1, k)?);
            let r = compare(k, &a, &b, op);
            Ok(make(vm, r))
        });
    }
    for (name, op) in [("and", 0u8), ("or", 1), ("xor", 2)] {
        vm.def_fn(&ctor, name, 2, move |vm, _, args, _| {
            let (a, b) = (get(vm, args, 0, k)?, get(vm, args, 1, k)?);
            let (x, y) = (a.bits(), b.bits());
            let r = match op {
                0 => x & y,
                1 => x | y,
                _ => x ^ y,
            };
            Ok(make(vm, V128::from_bits(k, r)))
        });
    }
    vm.def_fn(&ctor, "not", 1, move |vm, _, args, _| {
        let a = get(vm, args, 0, k)?;
        Ok(make(vm, V128::from_bits(k, !a.bits())))
    });
    vm.def_fn(&ctor, "select", 3, move |vm, _, args, _| {
        let m = get(vm, args, 0, k)?;
        let (a, b) = (get(vm, args, 1, k)?, get(vm, args, 2, k)?);
        let mb = m.bits();
        Ok(make(vm, V128::from_bits(k, (a.bits() & mb) | (b.bits() & !mb))))
    });
    vm.def_fn(&ctor, "anyTrue", 1, move |vm, _, args, _| {
        let m = get(vm, args, 0, k)?;
        Ok(Value::Bool(m.bits() != 0))
    });
    vm.def_fn(&ctor, "allTrue", 1, move |vm, _, args, _| {
        let m = get(vm, args, 0, k)?;
        let w = 16 / n;
        Ok(Value::Bool((0..n).all(|i| m.b[i * w..i * w + w].iter().all(|x| *x == 0xFF))))
    });
    vm.def_fn(&ctor, "extractLane", 2, move |vm, _, args, _| {
        let v = get(vm, args, 0, k)?;
        let i = lane_index(vm, args, 1, n)?;
        Ok(Value::Num(v.lane(i)))
    });
    vm.def_fn(&ctor, "replaceLane", 3, move |vm, _, args, _| {
        let v = get(vm, args, 0, k)?;
        let i = lane_index(vm, args, 1, n)?;
        let x = vm.to_number(&arg(args, 2))?;
        let mut xs = [0f64; 4];
        for j in 0..n {
            xs[j] = v.lane(j);
        }
        xs[i] = x;
        let r = V128::from_lanes(k, &xs[..n]);
        Ok(make(vm, r))
    });
    vm.def_fn(&ctor, "swizzle", 1 + n as u32, move |vm, _, args, _| {
        let v = get(vm, args, 0, k)?;
        let mut idx = Vec::with_capacity(n);
        for j in 0..n {
            idx.push(lane_index(vm, args, 1 + j, n)?);
        }
        Ok(make(vm, shuffle_lanes(k, &[&v], &idx)))
    });
    vm.def_fn(&ctor, "shuffle", 2 + n as u32, move |vm, _, args, _| {
        let (a, b) = (get(vm, args, 0, k)?, get(vm, args, 1, k)?);
        let mut idx = Vec::with_capacity(n);
        for j in 0..n {
            idx.push(lane_index(vm, args, 2 + j, 2 * n)?);
        }
        Ok(make(vm, shuffle_lanes(k, &[&a, &b], &idx)))
    });
    vm.def_fn(&ctor, "sum", 1, move |vm, _, args, _| {
        let v = get(vm, args, 0, k)?;
        let mut s = 0.0;
        for i in 0..n {
            s += v.lane(i);
        }
        Ok(Value::Num(s))
    });
    vm.def_fn(&ctor, "load", 2, move |vm, _, args, _| {
        let span = typed_span(vm, args, 0, false)?;
        let idx = vm.to_number(&arg(args, 1))?;
        let off = byte_offset(vm, &span, idx)?;
        let mut b = [0u8; 16];
        unsafe { std::ptr::copy_nonoverlapping(span.ptr.add(off), b.as_mut_ptr(), 16) };
        Ok(make(vm, V128 { kind: k, b }))
    });
    vm.def_fn(&ctor, "store", 3, move |vm, _, args, _| {
        let span = typed_span(vm, args, 0, true)?;
        let idx = vm.to_number(&arg(args, 1))?;
        let v = get(vm, args, 2, k)?;
        let off = byte_offset(vm, &span, idx)?;
        unsafe { std::ptr::copy_nonoverlapping(v.b.as_ptr(), span.ptr.add(off), 16) };
        Ok(arg(args, 2))
    });
    match k {
        K::F32 => {
            vm.def_fn(&ctor, "fromInt32x4", 1, move |vm, _, args, _| {
                let a = get(vm, args, 0, K::I32)?.i32s();
                Ok(make(vm, V128::from_f32s([a[0] as f32, a[1] as f32, a[2] as f32, a[3] as f32])))
            });
            vm.def_fn(&ctor, "fromInt32x4Bits", 1, move |vm, _, args, _| {
                let a = get(vm, args, 0, K::I32)?;
                Ok(make(vm, a.reinterpret(K::F32)))
            });
            vm.def_fn(&ctor, "fromFloat64x2Bits", 1, move |vm, _, args, _| {
                let a = get(vm, args, 0, K::F64)?;
                Ok(make(vm, a.reinterpret(K::F32)))
            });
        }
        K::F64 => {
            vm.def_fn(&ctor, "fromFloat32x4", 1, move |vm, _, args, _| {
                let a = get(vm, args, 0, K::F32)?.f32s();
                Ok(make(vm, V128::from_f64s([a[0] as f64, a[1] as f64])))
            });
            vm.def_fn(&ctor, "fromInt32x4Bits", 1, move |vm, _, args, _| {
                let a = get(vm, args, 0, K::I32)?;
                Ok(make(vm, a.reinterpret(K::F64)))
            });
            vm.def_fn(&ctor, "fromFloat32x4Bits", 1, move |vm, _, args, _| {
                let a = get(vm, args, 0, K::F32)?;
                Ok(make(vm, a.reinterpret(K::F64)))
            });
        }
        K::I32 => {
            vm.def_fn(&ctor, "fromFloat32x4", 1, move |vm, _, args, _| {
                let a = get(vm, args, 0, K::F32)?.f32s();
                Ok(make(vm, V128::from_i32s([to_i32(a[0] as f64), to_i32(a[1] as f64), to_i32(a[2] as f64), to_i32(a[3] as f64)])))
            });
            vm.def_fn(&ctor, "fromFloat32x4Bits", 1, move |vm, _, args, _| {
                let a = get(vm, args, 0, K::F32)?;
                Ok(make(vm, a.reinterpret(K::I32)))
            });
            vm.def_fn(&ctor, "fromFloat64x2Bits", 1, move |vm, _, args, _| {
                let a = get(vm, args, 0, K::F64)?;
                Ok(make(vm, a.reinterpret(K::I32)))
            });
            for (name, op) in [("shiftLeftByScalar", 0u8), ("shiftRightByScalar", 1), ("shiftRightLogicalByScalar", 2)] {
                vm.def_fn(&ctor, name, 2, move |vm, _, args, _| {
                    let a = get(vm, args, 0, K::I32)?.i32s();
                    let s = (vm.to_number(&arg(args, 1))? as i64 & 31) as u32;
                    let mut o = [0i32; 4];
                    for i in 0..4 {
                        o[i] = match op {
                            0 => a[i].wrapping_shl(s),
                            1 => a[i].wrapping_shr(s),
                            _ => ((a[i] as u32).wrapping_shr(s)) as i32,
                        };
                    }
                    Ok(make(vm, V128::from_i32s(o)))
                });
            }
        }
    }
    simd.set_raw(k.name(), Value::Obj(ctor), HIDDEN);
}

fn typed_span(vm: &mut Vm, args: &[Value], i: usize, write: bool) -> JsResult<Span> {
    if let View::Obj(o) = arg(args, i).view() {
        if let Some(s) = span_of(o) {
            if !write || s.writable {
                return Ok(s);
            }
        }
    }
    vm.type_error("SIMD expected a numeric typed array")
}

fn byte_offset(vm: &mut Vm, s: &Span, idx: f64) -> JsResult<usize> {
    if idx.fract() != 0.0 || idx < 0.0 {
        return vm.range_error("SIMD index out of range");
    }
    let off = idx as usize * s.size();
    if off + 16 > s.len * s.size() {
        return vm.range_error("SIMD index out of range");
    }
    Ok(off)
}

const BLK: usize = 1024;

fn bulk_len(spans: &[Span]) -> usize {
    spans.iter().map(|s| s.len).min().unwrap_or(0)
}

fn bulk(vm: &mut Vm, args: &[Value], nsrc: usize, scalar: Option<f64>, f: fn(&mut [f64], &[&[f64]], f64)) -> JsResult<Value> {
    let dst = typed_span(vm, args, 0, true)?;
    let mut srcs = Vec::with_capacity(nsrc);
    for i in 0..nsrc {
        srcs.push(typed_span(vm, args, 1 + i, false)?);
    }
    let mut all = vec![dst];
    all.extend(srcs.iter().copied());
    let n = bulk_len(&all);
    let s = match scalar {
        Some(_) => vm.to_number(&arg(args, 1 + nsrc))?,
        None => 0.0,
    };
    let mut d = vec![0f64; BLK];
    let mut bufs: Vec<Vec<f64>> = (0..nsrc).map(|_| vec![0f64; BLK]).collect();
    let mut start = 0;
    while start < n {
        let len = (n - start).min(BLK);
        for (i, sp) in srcs.iter().enumerate() {
            unsafe { sp.load_block(start, &mut bufs[i][..len]) };
        }
        let views: Vec<&[f64]> = bufs.iter().map(|b| &b[..len]).collect();
        f(&mut d[..len], &views, s);
        unsafe { dst.store_block(start, &d[..len]) };
        start += len;
    }
    Ok(arg(args, 0))
}

fn reduce(vm: &mut Vm, args: &[Value], nsrc: usize, f: fn(&[f64], &[&[f64]]) -> [f64; 8], fin: fn([f64; 8]) -> f64, ident: f64, combine: fn(f64, f64) -> f64) -> JsResult<Value> {
    let mut srcs = Vec::with_capacity(nsrc);
    for i in 0..nsrc {
        srcs.push(typed_span(vm, args, i, false)?);
    }
    let n = bulk_len(&srcs);
    let mut bufs: Vec<Vec<f64>> = (0..nsrc).map(|_| vec![0f64; BLK]).collect();
    let mut acc = [ident; 8];
    let mut start = 0;
    while start < n {
        let len = (n - start).min(BLK);
        for (i, sp) in srcs.iter().enumerate() {
            unsafe { sp.load_block(start, &mut bufs[i][..len]) };
        }
        let views: Vec<&[f64]> = bufs.iter().map(|b| &b[..len]).collect();
        let part = f(&bufs[0][..len], &views);
        for l in 0..8 {
            acc[l] = combine(acc[l], part[l]);
        }
        start += len;
    }
    Ok(Value::Num(fin(acc)))
}

fn add2(a: f64, b: f64) -> f64 {
    a + b
}

fn sum_part(x: &[f64], _: &[&[f64]]) -> [f64; 8] {
    let mut l = [0f64; 8];
    for c in x.chunks(8) {
        for (i, v) in c.iter().enumerate() {
            l[i] += *v;
        }
    }
    l
}

fn dot_part(_: &[f64], s: &[&[f64]]) -> [f64; 8] {
    let mut l = [0f64; 8];
    for (ca, cb) in s[0].chunks(8).zip(s[1].chunks(8)) {
        for i in 0..ca.len().min(cb.len()) {
            l[i] += ca[i] * cb[i];
        }
    }
    l
}

fn min_part(x: &[f64], _: &[&[f64]]) -> [f64; 8] {
    let mut l = [f64::INFINITY; 8];
    for c in x.chunks(8) {
        for (i, v) in c.iter().enumerate() {
            l[i] = js_min(l[i], *v);
        }
    }
    l
}

fn max_part(x: &[f64], _: &[&[f64]]) -> [f64; 8] {
    let mut l = [f64::NEG_INFINITY; 8];
    for c in x.chunks(8) {
        for (i, v) in c.iter().enumerate() {
            l[i] = js_max(l[i], *v);
        }
    }
    l
}

fn fin_sum(l: [f64; 8]) -> f64 {
    ((l[0] + l[4]) + (l[1] + l[5])) + ((l[2] + l[6]) + (l[3] + l[7]))
}

fn fin_min(l: [f64; 8]) -> f64 {
    l.iter().fold(f64::INFINITY, |a, b| js_min(a, *b))
}

fn fin_max(l: [f64; 8]) -> f64 {
    l.iter().fold(f64::NEG_INFINITY, |a, b| js_max(a, *b))
}

pub fn init(vm: &mut Vm) {
    let simd = vm.new_object();
    for k in [K::F32, K::F64, K::I32] {
        install_type(vm, &simd, k);
    }
    macro_rules! binary_bulk {
        ($name:expr, $op:expr) => {
            vm.def_fn(&simd, $name, 3, |vm, _, args, _| bulk(vm, args, 2, None, |d, s, _| {
                for ((o, a), b) in d.iter_mut().zip(s[0]).zip(s[1]) {
                    *o = $op(*a, *b);
                }
            }));
        };
    }
    binary_bulk!("add", |a: f64, b: f64| a + b);
    binary_bulk!("sub", |a: f64, b: f64| a - b);
    binary_bulk!("mul", |a: f64, b: f64| a * b);
    binary_bulk!("div", |a: f64, b: f64| a / b);
    binary_bulk!("min", js_min);
    binary_bulk!("max", js_max);
    macro_rules! unary_bulk {
        ($name:expr, $op:expr) => {
            vm.def_fn(&simd, $name, 2, |vm, _, args, _| bulk(vm, args, 1, None, |d, s, _| {
                for (o, a) in d.iter_mut().zip(s[0]) {
                    *o = $op(*a);
                }
            }));
        };
    }
    unary_bulk!("abs", |a: f64| a.abs());
    unary_bulk!("neg", |a: f64| -a);
    unary_bulk!("sqrt", |a: f64| a.sqrt());
    unary_bulk!("copy", |a: f64| a);
    macro_rules! scalar_bulk {
        ($name:expr, $op:expr) => {
            vm.def_fn(&simd, $name, 3, |vm, _, args, _| bulk(vm, args, 1, Some(0.0), |d, s, k| {
                for (o, a) in d.iter_mut().zip(s[0]) {
                    *o = $op(*a, k);
                }
            }));
        };
    }
    scalar_bulk!("scale", |a: f64, k: f64| a * k);
    scalar_bulk!("addScalar", |a: f64, k: f64| a + k);
    vm.def_fn(&simd, "fill", 2, |vm, _, args, _| {
        let dst = typed_span(vm, args, 0, true)?;
        let v = vm.to_number(&arg(args, 1))?;
        let buf = vec![v; BLK.min(dst.len.max(1))];
        let mut start = 0;
        while start < dst.len {
            let len = (dst.len - start).min(buf.len());
            unsafe { dst.store_block(start, &buf[..len]) };
            start += len;
        }
        Ok(arg(args, 0))
    });
    vm.def_fn(&simd, "fma", 4, |vm, _, args, _| {
        bulk(vm, args, 3, None, |d, s, _| {
            for (((o, a), b), c) in d.iter_mut().zip(s[0]).zip(s[1]).zip(s[2]) {
                *o = a.mul_add(*b, *c);
            }
        })
    });
    vm.def_fn(&simd, "sum", 1, |vm, _, args, _| reduce(vm, args, 1, sum_part, fin_sum, 0.0, add2));
    vm.def_fn(&simd, "dot", 2, |vm, _, args, _| reduce(vm, args, 2, dot_part, fin_sum, 0.0, add2));
    vm.def_fn(&simd, "minOf", 1, |vm, _, args, _| reduce(vm, args, 1, min_part, fin_min, f64::INFINITY, js_min));
    vm.def_fn(&simd, "maxOf", 1, |vm, _, args, _| reduce(vm, args, 1, max_part, fin_max, f64::NEG_INFINITY, js_max));
    let tag = PropKey::Sym(vm.sym.to_string_tag.clone());
    simd.borrow_mut().props.insert(tag, Prop::data(Value::str("SIMD"), CONFIGURABLE));
    install_global(vm, "SIMD", Value::Obj(simd));
}

crate::host_leaf!(V128);
