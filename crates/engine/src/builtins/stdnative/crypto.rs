use super::*;

pub fn plain(name: &str) -> Option<(Native, u32, &'static str)> {
    Some(match name {
        "crypto.hash" => (hash, 3, "hash"),
        "crypto.hashInit" => (hash_init, 2, "hashInit"),
        "crypto.hashUpdate" => (hash_update, 2, "hashUpdate"),
        "crypto.hashDigest" => (hash_digest, 2, "hashDigest"),
        "crypto.hashCopy" => (hash_copy, 1, "hashCopy"),
        "crypto.pbkdf2" => (pbkdf2, 5, "pbkdf2"),
        "crypto.scrypt" => (scrypt, 7, "scrypt"),
        "crypto.randomUUID" => (random_uuid, 1, "randomUUID"),
        "crypto.timingSafeEqual" => (timing_safe_equal, 2, "timingSafeEqual"),
        _ => return None,
    })
}

fn arg_bytes<'a>(args: &[Value], i: usize) -> &'a [u8] {
    args.get(i).and_then(bytes_of).map(|b| &*b).unwrap_or(&[])
}

fn num(args: &[Value], i: usize) -> f64 {
    args.get(i).and_then(|v| v.as_num()).unwrap_or(0.0)
}

fn alg_name(vm: &mut Vm, args: &[Value], i: usize) -> JsResult<String> {
    let v = args.get(i).cloned().unwrap_or(Value::Undefined);
    Ok(vm.to_string(&v)?.to_rust().to_lowercase().replace('-', ""))
}

fn feed(v: &Value, f: &mut dyn FnMut(&[u8])) {
    match v.view() {
        View::Str(s) => {
            let u = s.units();
            if u.iter().all(|&c| c < 0x80) {
                let b: Vec<u8> = u.iter().map(|&c| c as u8).collect();
                f(&b);
            } else {
                f(&codec::utf8_encode(&u));
            }
        }
        View::Obj(o) => {
            if let Some(b) = bytes_of(v) {
                f(b);
                return;
            }
            let d = unsafe { &*o.0.data.as_ptr() };
            if matches!(d.class, Class::Array) {
                let e = d.props.elems();
                for i in 0..e.len() {
                    if let Some(x) = e.get(i) {
                        feed(&x, f);
                    }
                }
            }
        }
        _ => {}
    }
}

fn output(vm: &mut Vm, out: Vec<u8>, enc: Option<&Value>) -> Value {
    if let Some(View::Str(e)) = enc.map(|v| v.view()) {
        if let Some(enc) = codec::enc_from_units(&e.units()) {
            return Value::Str(codec::decode(&out, enc));
        }
    }
    super::buffer::new_buffer(vm, out)
}

fn hasher(alg: &str) -> Option<Box<dyn sha2::digest::DynDigest>> {
    Some(match alg {
        "md5" => Box::new(md5::Md5::default()),
        "sha1" => Box::new(sha1::Sha1::default()),
        "sha224" => Box::new(sha2::Sha224::default()),
        "sha256" => Box::new(sha2::Sha256::default()),
        "sha384" => Box::new(sha2::Sha384::default()),
        "sha512" => Box::new(sha2::Sha512::default()),
        _ => return None,
    })
}

fn alg_of(vm: &mut Vm, v: &Value) -> JsResult<String> {
    if let View::Str(s) = v.view() {
        let u = s.units();
        if u.len() <= 8 && u.iter().all(|&c| (b'a' as u16..=b'z' as u16).contains(&c) || (b'0' as u16..=b'9' as u16).contains(&c)) {
            return Ok(u.iter().map(|&c| c as u8 as char).collect());
        }
    }
    Ok(vm.to_string(v)?.to_rust().to_lowercase().replace('-', ""))
}

fn hash(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let algv = args.first().cloned().unwrap_or(Value::Undefined);
    let alg = alg_of(vm, &algv)?;
    let Some(mut h) = hasher(&alg) else {
        return throw_code(vm, ErrorKind::Error, "ERR_CRYPTO_INVALID_DIGEST", "Digest method not supported");
    };
    if let Some(d) = args.get(1) {
        feed(d, &mut |b| h.update(b));
    }
    let out = h.finalize().to_vec();
    Ok(output(vm, out, args.get(2)))
}

fn pbkdf2(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    use hmac::Hmac;
    let pw = arg_bytes(args, 0);
    let salt = arg_bytes(args, 1);
    let iter = num(args, 2) as u32;
    let keylen = num(args, 3) as usize;
    let alg = alg_name(vm, args, 4)?;
    let mut out = vec![0u8; keylen];
    if keylen == 0 {
        return throw_code(vm, ErrorKind::Error, "", "Deriving bits failed");
    }
    let ok = match alg.as_str() {
        "md5" => pbkdf2::pbkdf2::<Hmac<md5::Md5>>(pw, salt, iter, &mut out).is_ok(),
        "sha1" => pbkdf2::pbkdf2::<Hmac<sha1::Sha1>>(pw, salt, iter, &mut out).is_ok(),
        "sha224" => pbkdf2::pbkdf2::<Hmac<sha2::Sha224>>(pw, salt, iter, &mut out).is_ok(),
        "sha256" => pbkdf2::pbkdf2::<Hmac<sha2::Sha256>>(pw, salt, iter, &mut out).is_ok(),
        "sha384" => pbkdf2::pbkdf2::<Hmac<sha2::Sha384>>(pw, salt, iter, &mut out).is_ok(),
        "sha512" => pbkdf2::pbkdf2::<Hmac<sha2::Sha512>>(pw, salt, iter, &mut out).is_ok(),
        _ => {
            let msg = format!("Invalid digest: {alg}");
            return throw_code(vm, ErrorKind::Type, "ERR_CRYPTO_INVALID_DIGEST", &msg);
        }
    };
    if !ok {
        return throw_code(vm, ErrorKind::Error, "", "Deriving bits failed");
    }
    Ok(super::buffer::new_buffer(vm, out))
}

fn scrypt(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let pw = arg_bytes(args, 0);
    let salt = arg_bytes(args, 1);
    let keylen = num(args, 2) as usize;
    let n = num(args, 3);
    let r = num(args, 4);
    let p = num(args, 5);
    let maxmem = num(args, 6);
    let bad = |vm: &mut Vm, extra: &str| -> JsResult<Value> {
        let msg = format!("Invalid scrypt params{extra}");
        throw_code(vm, ErrorKind::Range, "ERR_CRYPTO_INVALID_SCRYPT_PARAMS", &msg)
    };
    if !(n >= 2.0 && n < 4294967296.0 && (n as u64).is_power_of_two()) || r < 1.0 || p < 1.0 || r * p >= 1073741824.0 {
        return bad(vm, "");
    }
    let need = 128.0 * r * (n + 2.0) + 128.0 * r * p;
    if need > maxmem {
        return bad(vm, ": error:030000AC:digital envelope routines::memory limit exceeded");
    }
    if keylen == 0 {
        return Ok(super::buffer::new_buffer(vm, Vec::new()));
    }
    let log_n = (n as u64).trailing_zeros() as u8;
    let Ok(params) = ::scrypt::Params::new(log_n, r as u32, p as u32, keylen.clamp(10, 64)) else {
        return bad(vm, "");
    };
    let mut out = vec![0u8; keylen];
    if ::scrypt::scrypt(pw, salt, &params, &mut out).is_err() {
        return bad(vm, "");
    }
    Ok(super::buffer::new_buffer(vm, out))
}

fn timing_safe_equal(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let (Some(a), Some(b)) = (args.first().and_then(bytes_of), args.get(1).and_then(bytes_of)) else {
        return Ok(Value::Undefined);
    };
    if a.len() != b.len() {
        return throw_code(vm, ErrorKind::Range, "ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH", "Input buffers must have the same byte length");
    }
    let mut d = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        d |= x ^ y;
    }
    Ok(Value::Bool(d == 0))
}

struct HashState {
    inner: Box<dyn sha2::digest::DynDigest>,
    outer: Option<Box<dyn sha2::digest::DynDigest>>,
}

crate::host_leaf!(HashState);

fn block_size(alg: &str) -> usize {
    if alg == "sha384" || alg == "sha512" {
        128
    } else {
        64
    }
}

fn hash_init(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let algv = args.first().cloned().unwrap_or(Value::Undefined);
    let alg = alg_of(vm, &algv)?;
    let Some(mut inner) = hasher(&alg) else { return Ok(Value::Undefined) };
    let outer = match args.get(1).filter(|v| !v.is_undefined()) {
        None => None,
        Some(k) => {
            let bs = block_size(&alg);
            let mut key = Vec::new();
            feed(k, &mut |b| key.extend_from_slice(b));
            if key.len() > bs {
                let mut h = hasher(&alg).unwrap_or_else(|| unreachable!());
                h.update(&key);
                key = h.finalize().to_vec();
            }
            key.resize(bs, 0);
            let ipad: Vec<u8> = key.iter().map(|b| b ^ 0x36).collect();
            let opad: Vec<u8> = key.iter().map(|b| b ^ 0x5c).collect();
            inner.update(&ipad);
            let mut o = hasher(&alg).unwrap_or_else(|| unreachable!());
            o.update(&opad);
            Some(o)
        }
    };
    Ok(Value::Obj(Obj::new(None, Class::Host(Box::new(HashState { inner, outer })))))
}

fn hash_update(_vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let st = args.first().cloned().unwrap_or(Value::Undefined);
    let data = args.get(1).cloned().unwrap_or(Value::Undefined);
    crate::builtins::iterator::host_state::<HashState, _>(&st, |h| feed(&data, &mut |b| h.inner.update(b)));
    Ok(Value::Undefined)
}

fn hash_digest(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let st = args.first().cloned().unwrap_or(Value::Undefined);
    let out = crate::builtins::iterator::host_state::<HashState, _>(&st, |h| {
        let i = h.inner.finalize_reset();
        match h.outer.as_mut() {
            Some(o) => {
                o.update(&i);
                o.finalize_reset().to_vec()
            }
            None => i.to_vec(),
        }
    })
    .unwrap_or_default();
    Ok(output(vm, out, args.get(1)))
}

fn hash_copy(_vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let st = args.first().cloned().unwrap_or(Value::Undefined);
    let c = crate::builtins::iterator::host_state::<HashState, _>(&st, |h| HashState { inner: h.inner.box_clone(), outer: h.outer.as_ref().map(|o| o.box_clone()) });
    Ok(match c {
        Some(c) => Value::Obj(Obj::new(None, Class::Host(Box::new(c)))),
        None => Value::Undefined,
    })
}

thread_local! {
    static POOL: std::cell::RefCell<(Vec<u8>, usize)> = const { std::cell::RefCell::new((Vec::new(), 0)) };
}

fn random_uuid(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let opt = args.first().cloned().unwrap_or(Value::Undefined);
    if !opt.is_undefined() && !(opt.is_object() && !opt.is_callable()) {
        return invalid_arg_type(vm, "options", "of type object", &opt);
    }
    let mut b = [0u8; 16];
    let ok = POOL.with(|p| {
        let mut p = p.borrow_mut();
        if p.0.len() < 2048 || p.1 + 16 > p.0.len() {
            p.0.resize(2048, 0);
            if getrandom::fill(&mut p.0).is_err() {
                return false;
            }
            p.1 = 0;
        }
        let at = p.1;
        b.copy_from_slice(&p.0[at..at + 16]);
        p.1 += 16;
        true
    });
    if !ok {
        return throw_code(vm, ErrorKind::Error, "ERR_CRYPTO", "random source failed");
    }
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = Vec::with_capacity(36);
    for (i, x) in b.iter().enumerate() {
        if i == 4 || i == 6 || i == 8 || i == 10 {
            out.push(b'-');
        }
        out.push(HEX[(x >> 4) as usize]);
        out.push(HEX[(x & 15) as usize]);
    }
    Ok(Value::Str(JsStr::from_latin1(&out)))
}
