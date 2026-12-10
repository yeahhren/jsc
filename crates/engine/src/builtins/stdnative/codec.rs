use crate::string::JsStr;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Enc {
    Utf8,
    Hex,
    Base64,
    Base64Url,
    Latin1,
    Ascii,
    Utf16le,
}

pub fn enc_from_units(s: &[u16]) -> Option<Enc> {
    if s.len() > 9 || s.is_empty() {
        return None;
    }
    let mut b = [0u8; 9];
    for (i, &u) in s.iter().enumerate() {
        if u >= 128 {
            return None;
        }
        b[i] = (u as u8).to_ascii_lowercase();
    }
    Some(match &b[..s.len()] {
        b"utf8" | b"utf-8" => Enc::Utf8,
        b"hex" => Enc::Hex,
        b"base64" => Enc::Base64,
        b"base64url" => Enc::Base64Url,
        b"latin1" | b"binary" => Enc::Latin1,
        b"ascii" => Enc::Ascii,
        b"ucs2" | b"ucs-2" | b"utf16le" | b"utf-16le" => Enc::Utf16le,
        _ => return None,
    })
}

#[inline]
pub fn ascii_run(units: &[u16]) -> usize {
    let mut i = 0;
    while i + 16 <= units.len() {
        let mut or = 0u16;
        for &u in &units[i..i + 16] {
            or |= u;
        }
        if or >= 0x80 {
            break;
        }
        i += 16;
    }
    while i < units.len() && units[i] < 0x80 {
        i += 1;
    }
    i
}

#[inline]
pub fn narrow(src: &[u16], dst: &mut [u8]) {
    for (d, &s) in dst.iter_mut().zip(src) {
        *d = s as u8;
    }
}

pub fn max_bytes(len: usize, enc: Enc) -> usize {
    match enc {
        Enc::Utf8 => len * 3,
        Enc::Hex => len / 2,
        Enc::Base64 | Enc::Base64Url => len / 4 * 3 + 3,
        Enc::Latin1 | Enc::Ascii => len,
        Enc::Utf16le => len * 2,
    }
}

pub fn write_into(units: &[u16], enc: Enc, dst: &mut [u8]) -> usize {
    match enc {
        Enc::Utf8 => utf8_write(units, dst).1,
        Enc::Latin1 | Enc::Ascii => {
            let k = units.len().min(dst.len());
            narrow(&units[..k], &mut dst[..k]);
            k
        }
        Enc::Utf16le => {
            let k = units.len().min(dst.len() / 2);
            for (d, &u) in dst.chunks_exact_mut(2).zip(&units[..k]) {
                d.copy_from_slice(&u.to_le_bytes());
            }
            k * 2
        }
        Enc::Hex => hex_write(units, dst),
        Enc::Base64 | Enc::Base64Url => base64_write(units, dst),
    }
}

pub fn hex_write(units: &[u16], dst: &mut [u8]) -> usize {
    let mut w = 0;
    for p in units.chunks_exact(2) {
        if w >= dst.len() {
            break;
        }
        match (hexval(p[0]), hexval(p[1])) {
            (Some(a), Some(b)) => dst[w] = a << 4 | b,
            _ => break,
        }
        w += 1;
    }
    w
}

pub fn base64_write(units: &[u16], dst: &mut [u8]) -> usize {
    let mut w = 0;
    let mut acc = 0u32;
    let mut bits = 0u32;
    for &u in units {
        if u == 0x3D {
            break;
        }
        let v = if u < 128 { B64VAL[u as usize] } else { 255 };
        if v == 255 {
            continue;
        }
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            if w >= dst.len() {
                return w;
            }
            dst[w] = (acc >> bits) as u8;
            w += 1;
            acc &= (1 << bits) - 1;
        }
    }
    w
}

const B64VAL: [u8; 128] = {
    let mut t = [255u8; 128];
    let mut i = 0;
    while i < 26 {
        t[b'A' as usize + i] = i as u8;
        t[b'a' as usize + i] = 26 + i as u8;
        i += 1;
    }
    let mut d = 0;
    while d < 10 {
        t[b'0' as usize + d] = 52 + d as u8;
        d += 1;
    }
    t[b'+' as usize] = 62;
    t[b'-' as usize] = 62;
    t[b'/' as usize] = 63;
    t[b'_' as usize] = 63;
    t
};

pub fn utf8_len(units: &[u16]) -> usize {
    let a = ascii_run(units);
    if a == units.len() {
        return a;
    }
    let mut n = a;
    let mut i = a;
    while i < units.len() {
        let u = units[i];
        if u < 0x80 {
            n += 1;
        } else if u < 0x800 {
            n += 2;
        } else if (0xD800..0xDC00).contains(&u) && i + 1 < units.len() && (0xDC00..0xE000).contains(&units[i + 1]) {
            n += 4;
            i += 1;
        } else {
            n += 3;
        }
        i += 1;
    }
    n
}

pub fn utf8_encode_into(units: &[u16], out: &mut Vec<u8>) {
    let start = ascii_run(units);
    out.reserve(units.len());
    let base = out.len();
    out.resize(base + start, 0);
    narrow(&units[..start], &mut out[base..]);
    if start == units.len() {
        return;
    }
    out.reserve(units.len() - start + (units.len() - start) / 2);
    let mut i = start;
    while i < units.len() {
        let u = units[i];
        if u < 0x80 {
            out.push(u as u8);
        } else if u < 0x800 {
            out.push(0xC0 | (u >> 6) as u8);
            out.push(0x80 | (u & 0x3F) as u8);
        } else if (0xD800..0xDC00).contains(&u) && i + 1 < units.len() && (0xDC00..0xE000).contains(&units[i + 1]) {
            let c = 0x10000 + (((u as u32) - 0xD800) << 10) + (units[i + 1] as u32 - 0xDC00);
            out.push(0xF0 | (c >> 18) as u8);
            out.push(0x80 | ((c >> 12) & 0x3F) as u8);
            out.push(0x80 | ((c >> 6) & 0x3F) as u8);
            out.push(0x80 | (c & 0x3F) as u8);
            i += 1;
        } else if (0xD800..0xE000).contains(&u) {
            out.extend_from_slice(&[0xEF, 0xBF, 0xBD]);
        } else {
            out.push(0xE0 | (u >> 12) as u8);
            out.push(0x80 | ((u >> 6) & 0x3F) as u8);
            out.push(0x80 | (u & 0x3F) as u8);
        }
        i += 1;
    }
}

pub fn utf8_encode(units: &[u16]) -> Vec<u8> {
    let mut out = Vec::new();
    utf8_encode_into(units, &mut out);
    out
}

pub fn utf8_write(units: &[u16], dst: &mut [u8]) -> (usize, usize) {
    let cap = dst.len();
    let k = ascii_run(&units[..units.len().min(cap)]);
    narrow(&units[..k], &mut dst[..k]);
    let mut w = k;
    let mut i = k;
    while i < units.len() {
        let u = units[i];
        if u < 0x80 {
            if w >= cap {
                break;
            }
            dst[w] = u as u8;
            w += 1;
        } else if u < 0x800 {
            if w + 2 > cap {
                break;
            }
            dst[w] = 0xC0 | (u >> 6) as u8;
            dst[w + 1] = 0x80 | (u & 0x3F) as u8;
            w += 2;
        } else if (0xD800..0xDC00).contains(&u) && i + 1 < units.len() && (0xDC00..0xE000).contains(&units[i + 1]) {
            if w + 4 > cap {
                break;
            }
            let c = 0x10000 + (((u as u32) - 0xD800) << 10) + (units[i + 1] as u32 - 0xDC00);
            dst[w] = 0xF0 | (c >> 18) as u8;
            dst[w + 1] = 0x80 | ((c >> 12) & 0x3F) as u8;
            dst[w + 2] = 0x80 | ((c >> 6) & 0x3F) as u8;
            dst[w + 3] = 0x80 | (c & 0x3F) as u8;
            w += 4;
            i += 1;
        } else if (0xD800..0xE000).contains(&u) {
            if w + 3 > cap {
                break;
            }
            dst[w..w + 3].copy_from_slice(&[0xEF, 0xBF, 0xBD]);
            w += 3;
        } else {
            if w + 3 > cap {
                break;
            }
            dst[w] = 0xE0 | (u >> 12) as u8;
            dst[w + 1] = 0x80 | ((u >> 6) & 0x3F) as u8;
            dst[w + 2] = 0x80 | (u & 0x3F) as u8;
            w += 3;
        }
        i += 1;
    }
    (i, w)
}

pub fn utf8_decode(bytes: &[u8]) -> JsStr {
    if bytes.is_ascii() {
        return JsStr::from_latin1(bytes);
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return str_to_js(s);
    }
    let mut out: Vec<u16> = Vec::with_capacity(bytes.len());
    utf8_decode_into(bytes, &mut out);
    JsStr::new(out)
}

pub fn str_to_js(s: &str) -> JsStr {
    let bytes = s.as_bytes();
    let a = bytes.iter().position(|&b| b >= 0x80).unwrap_or(bytes.len());
    if a == bytes.len() {
        return JsStr::from_latin1(bytes);
    }
    let n = bytes.len();
    let mut out: Vec<u16> = Vec::with_capacity(n);
    unsafe {
        let d = out.as_mut_ptr();
        for k in 0..a {
            *d.add(k) = bytes[k] as u16;
        }
        let mut w = a;
        let mut i = a;
        while i < n {
            let b0 = *bytes.get_unchecked(i);
            if b0 < 0x80 {
                *d.add(w) = b0 as u16;
                w += 1;
                i += 1;
            } else if b0 < 0xE0 {
                let b1 = *bytes.get_unchecked(i + 1);
                *d.add(w) = ((b0 as u16 & 0x1F) << 6) | (b1 as u16 & 0x3F);
                w += 1;
                i += 2;
            } else if b0 < 0xF0 {
                let b1 = *bytes.get_unchecked(i + 1);
                let b2 = *bytes.get_unchecked(i + 2);
                *d.add(w) = ((b0 as u16 & 0x0F) << 12) | ((b1 as u16 & 0x3F) << 6) | (b2 as u16 & 0x3F);
                w += 1;
                i += 3;
            } else {
                let c = ((b0 as u32 & 0x07) << 18) | ((*bytes.get_unchecked(i + 1) as u32 & 0x3F) << 12) | ((*bytes.get_unchecked(i + 2) as u32 & 0x3F) << 6) | (*bytes.get_unchecked(i + 3) as u32 & 0x3F);
                let c = c - 0x10000;
                *d.add(w) = 0xD800 | (c >> 10) as u16;
                *d.add(w + 1) = 0xDC00 | (c & 0x3FF) as u16;
                w += 2;
                i += 4;
            }
        }
        out.set_len(w);
    }
    JsStr::new(out)
}

pub fn utf8_decode_into(bytes: &[u8], out: &mut Vec<u16>) {
    for chunk in bytes.utf8_chunks() {
        let valid = chunk.valid();
        if valid.is_ascii() {
            out.extend(valid.as_bytes().iter().map(|&b| b as u16));
        } else {
            out.extend(valid.encode_utf16());
        }
        if !chunk.invalid().is_empty() {
            out.push(0xFFFD);
        }
    }
}

pub fn utf8_valid(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes).is_ok()
}

const HEX: &[u8; 16] = b"0123456789abcdef";

pub fn hex_decode_str(bytes: &[u8]) -> JsStr {
    let n = bytes.len() * 2;
    if n == 0 {
        return JsStr::empty();
    }
    JsStr::build(n, |d| {
        for (o, &b) in d.chunks_exact_mut(2).zip(bytes) {
            o[0] = HEX[(b >> 4) as usize] as u16;
            o[1] = HEX[(b & 15) as usize] as u16;
        }
    })
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const B64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub fn base64_len(n: usize, pad: bool) -> usize {
    if pad {
        n.div_ceil(3) * 4
    } else {
        (n * 4).div_ceil(3)
    }
}

pub fn base64_encode_str(bytes: &[u8], url: bool, pad: bool) -> JsStr {
    let n = base64_len(bytes.len(), pad);
    if n == 0 {
        return JsStr::empty();
    }
    let a = if url { B64URL } else { B64 };
    JsStr::build(n, |d| {
        let mut chunks = bytes.chunks_exact(3);
        let full = bytes.len() / 3;
        for (q, c) in d[..full * 4].chunks_exact_mut(4).zip(&mut chunks) {
            let v = (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
            q[0] = a[(v >> 18) as usize & 63] as u16;
            q[1] = a[(v >> 12) as usize & 63] as u16;
            q[2] = a[(v >> 6) as usize & 63] as u16;
            q[3] = a[v as usize & 63] as u16;
        }
        let o = full * 4;
        let r = chunks.remainder();
        if r.len() == 1 {
            let v = (r[0] as u32) << 16;
            d[o] = a[(v >> 18) as usize & 63] as u16;
            d[o + 1] = a[(v >> 12) as usize & 63] as u16;
            if pad {
                d[o + 2] = b'=' as u16;
                d[o + 3] = b'=' as u16;
            }
        } else if r.len() == 2 {
            let v = (r[0] as u32) << 16 | (r[1] as u32) << 8;
            d[o] = a[(v >> 18) as usize & 63] as u16;
            d[o + 1] = a[(v >> 12) as usize & 63] as u16;
            d[o + 2] = a[(v >> 6) as usize & 63] as u16;
            if pad {
                d[o + 3] = b'=' as u16;
            }
        }
    })
}

pub fn ascii_decode(bytes: &[u8]) -> JsStr {
    if bytes.is_empty() {
        return JsStr::empty();
    }
    JsStr::build(bytes.len(), |d| {
        for (o, &b) in d.iter_mut().zip(bytes) {
            *o = (b & 0x7F) as u16;
        }
    })
}

pub fn utf16le_decode(bytes: &[u8]) -> JsStr {
    let n = bytes.len() / 2;
    if n == 0 {
        return JsStr::empty();
    }
    JsStr::build(n, |d| {
        for (o, c) in d.iter_mut().zip(bytes.chunks_exact(2)) {
            *o = u16::from_le_bytes([c[0], c[1]]);
        }
    })
}

pub fn decode(bytes: &[u8], enc: Enc) -> JsStr {
    match enc {
        Enc::Utf8 => utf8_decode(bytes),
        Enc::Hex => hex_decode_str(bytes),
        Enc::Base64 => base64_encode_str(bytes, false, true),
        Enc::Base64Url => base64_encode_str(bytes, true, false),
        Enc::Latin1 => JsStr::from_latin1(bytes),
        Enc::Ascii => ascii_decode(bytes),
        Enc::Utf16le => utf16le_decode(bytes),
    }
}

fn hexval(u: u16) -> Option<u8> {
    match u {
        0x30..=0x39 => Some((u - 0x30) as u8),
        0x41..=0x46 => Some((u - 0x41 + 10) as u8),
        0x61..=0x66 => Some((u - 0x61 + 10) as u8),
        _ => None,
    }
}

pub fn hex_encode(units: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(units.len() / 2);
    for p in units.chunks_exact(2) {
        match (hexval(p[0]), hexval(p[1])) {
            (Some(a), Some(b)) => out.push(a << 4 | b),
            _ => break,
        }
    }
    out
}

pub fn base64_encode_bytes(units: &[u16]) -> Vec<u8> {
    let mut out = vec![0u8; units.len() / 4 * 3 + 3];
    let n = base64_write(units, &mut out);
    out.truncate(n);
    out
}

pub fn base64_byte_length(units: &[u16]) -> usize {
    let mut len = units.len();
    if len == 0 {
        return 0;
    }
    if units[len - 1] == 0x3D {
        len -= 1;
        if len > 0 && units[len - 1] == 0x3D {
            len -= 1;
        }
    }
    (len * 3) >> 2
}

pub fn latin1_encode(units: &[u16]) -> Vec<u8> {
    units.iter().map(|&u| u as u8).collect()
}

pub fn utf16le_encode(units: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(units.len() * 2);
    for &u in units {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

pub fn encode(units: &[u16], enc: Enc) -> Vec<u8> {
    match enc {
        Enc::Utf8 => utf8_encode(units),
        Enc::Hex => hex_encode(units),
        Enc::Base64 | Enc::Base64Url => base64_encode_bytes(units),
        Enc::Latin1 | Enc::Ascii => latin1_encode(units),
        Enc::Utf16le => utf16le_encode(units),
    }
}

pub fn byte_length(units: &[u16], enc: Enc) -> usize {
    match enc {
        Enc::Utf8 => utf8_len(units),
        Enc::Hex => units.len() >> 1,
        Enc::Base64 | Enc::Base64Url => base64_byte_length(units),
        Enc::Latin1 | Enc::Ascii => units.len(),
        Enc::Utf16le => units.len() * 2,
    }
}
