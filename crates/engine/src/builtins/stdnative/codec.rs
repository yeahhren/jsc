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

pub fn utf8_len(units: &[u16]) -> usize {
    let mut n = 0usize;
    let mut i = 0;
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
    let start = units.iter().position(|&u| u >= 0x80).unwrap_or(units.len());
    out.reserve(units.len());
    out.extend(units[..start].iter().map(|&u| u as u8));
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
    let lim = units.len().min(cap);
    let ascii = units[..lim].iter().position(|&u| u >= 0x80).unwrap_or(lim);
    for (d, &u) in dst[..ascii].iter_mut().zip(&units[..ascii]) {
        *d = u as u8;
    }
    let mut w = ascii;
    let mut i = ascii;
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
    let mut out: Vec<u16> = Vec::with_capacity(bytes.len());
    utf8_decode_into(bytes, &mut out);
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
        for (i, &b) in bytes.iter().enumerate() {
            d[i * 2] = HEX[(b >> 4) as usize] as u16;
            d[i * 2 + 1] = HEX[(b & 15) as usize] as u16;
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
        let mut o = 0;
        let mut chunks = bytes.chunks_exact(3);
        for c in &mut chunks {
            let v = (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
            d[o] = a[(v >> 18) as usize & 63] as u16;
            d[o + 1] = a[(v >> 12) as usize & 63] as u16;
            d[o + 2] = a[(v >> 6) as usize & 63] as u16;
            d[o + 3] = a[v as usize & 63] as u16;
            o += 4;
        }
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

fn b64val(u: u16) -> Option<u8> {
    match u {
        0x41..=0x5A => Some((u - 0x41) as u8),
        0x61..=0x7A => Some((u - 0x61 + 26) as u8),
        0x30..=0x39 => Some((u - 0x30 + 52) as u8),
        0x2B | 0x2D => Some(62),
        0x2F | 0x5F => Some(63),
        _ => None,
    }
}

pub fn base64_encode_bytes(units: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(units.len() / 4 * 3 + 3);
    let mut acc = 0u32;
    let mut bits = 0u32;
    for &u in units {
        if u == 0x3D {
            break;
        }
        let Some(v) = b64val(u) else { continue };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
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
