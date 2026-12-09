use super::{Data, Fault, OpResult};

fn arg(a: &[Data], i: usize) -> &Data {
    a.get(i).unwrap_or(&Data::Undef)
}

fn view(d: &Data) -> Result<&[u8], Fault> {
    match d {
        Data::Bytes(b) => Ok(b),
        Data::Str(s) => Ok(s.as_bytes()),
        _ => Err(Fault::type_error("expected a string or byte array argument")),
    }
}

pub fn latin1(a: &[Data]) -> OpResult {
    let b = view(arg(a, 0))?;
    let mask = match arg(a, 1) {
        Data::Num(n) => *n as u8,
        _ => 255,
    };
    let mut s = String::with_capacity(b.len());
    for &c in b {
        s.push((c & mask) as char);
    }
    Ok(Data::Str(s))
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return Some(from.min(hay.len()));
    }
    if from >= hay.len() || hay.len() - from < needle.len() {
        return None;
    }
    let first = needle[0];
    let last = hay.len() - needle.len();
    let mut i = from;
    while i <= last {
        match hay[i..=last].iter().position(|&c| c == first) {
            Some(p) => i += p,
            None => return None,
        }
        if &hay[i..i + needle.len()] == needle {
            return Some(i);
        }
        i += 1;
    }
    None
}

pub fn index_of(a: &[Data]) -> OpResult {
    let hay = view(arg(a, 0))?;
    let needle = view(arg(a, 1))?;
    let from = match arg(a, 2) {
        Data::Num(n) if *n > 0.0 => *n as usize,
        _ => 0,
    };
    Ok(Data::Num(find(hay, needle, from).map(|i| i as f64).unwrap_or(-1.0)))
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t')
}

fn trim(s: &[u8]) -> &[u8] {
    let mut a = 0;
    let mut b = s.len();
    while a < b && is_space(s[a]) {
        a += 1;
    }
    while b > a && is_space(s[b - 1]) {
        b -= 1;
    }
    &s[a..b]
}

fn lat(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

fn contains_ci(hay: &[u8], needle: &[u8]) -> bool {
    hay.len() >= needle.len() && hay.windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle))
}

fn digit(c: u8) -> Option<u32> {
    if c.is_ascii_digit() {
        Some((c - b'0') as u32)
    } else {
        None
    }
}

fn parse_request_line(l: &[u8]) -> Option<(String, String, u32, u32)> {
    let sp = l.iter().position(|&c| c == b' ')?;
    let method = &l[..sp];
    if method.is_empty() || !method[0].is_ascii_uppercase() || !method.iter().all(|&c| c.is_ascii_uppercase() || c == b'-') {
        return None;
    }
    let rest = &l[sp + 1..];
    let sp2 = rest.iter().position(|&c| c == b' ')?;
    let url = &rest[..sp2];
    if url.is_empty() || url.iter().any(|&c| c.is_ascii_whitespace()) {
        return None;
    }
    let ver = &rest[sp2 + 1..];
    if ver.len() != 8 || &ver[..5] != b"HTTP/" || ver[6] != b'.' {
        return None;
    }
    Some((lat(method), lat(url), digit(ver[5])?, digit(ver[7])?))
}

fn parse_status_line(l: &[u8]) -> Option<(u32, String, u32, u32)> {
    if l.len() < 12 || &l[..5] != b"HTTP/" || l[6] != b'.' || l[8] != b' ' {
        return None;
    }
    let major = digit(l[5])?;
    let minor = digit(l[7])?;
    let status = digit(l[9])? * 100 + digit(l[10])? * 10 + digit(l[11])?;
    let text = if l.len() == 12 {
        String::new()
    } else if l[12] == b' ' {
        lat(&l[13..])
    } else {
        return None;
    };
    Some((status, text, major, minor))
}

pub fn parse_head(a: &[Data]) -> OpResult {
    let b = view(arg(a, 0))?;
    let request = arg(a, 1).bool();
    let Some(end) = b.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Ok(Data::Num(-1.0));
    };
    let head = &b[..end];
    let mut lines = head.split(|&c| c == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l));
    let first = lines.next().unwrap_or(&[]);
    let mut headers = Vec::new();
    let mut lower = Vec::new();
    let mut cl = -1.0f64;
    let mut chunked = false;
    let mut upgrade = false;
    let mut conn_upgrade = false;
    for l in lines {
        let Some(c) = l.iter().position(|&c| c == b':') else {
            return Ok(Data::Str("HPE_INVALID_HEADER_TOKEN".into()));
        };
        if c == 0 {
            return Ok(Data::Str("HPE_INVALID_HEADER_TOKEN".into()));
        }
        let name = trim(&l[..c]);
        let value = trim(&l[c + 1..]);
        if name.eq_ignore_ascii_case(b"content-length") {
            let digits: Vec<u8> = value.iter().copied().take_while(|c| c.is_ascii_digit()).collect();
            cl = if digits.is_empty() { -1.0 } else { lat(&digits).parse::<f64>().unwrap_or(-1.0) };
        } else if name.eq_ignore_ascii_case(b"transfer-encoding") {
            if contains_ci(value, b"chunked") {
                chunked = true;
            }
        } else if name.eq_ignore_ascii_case(b"upgrade") {
            upgrade = true;
        } else if name.eq_ignore_ascii_case(b"connection") && contains_ci(value, b"upgrade") {
            conn_upgrade = true;
        }
        lower.push(Data::Str(lat(&name.to_ascii_lowercase())));
        headers.push(Data::Str(lat(name)));
        headers.push(Data::Str(lat(value)));
    }
    let (x, y, major, minor) = if request {
        match parse_request_line(first) {
            Some((m, u, a, b)) => (Data::Str(m), Data::Str(u), a, b),
            None => return Ok(Data::Str("HPE_INVALID_METHOD".into())),
        }
    } else {
        match parse_status_line(first) {
            Some((s, t, a, b)) => (Data::Num(s as f64), Data::Str(t), a, b),
            None => return Ok(Data::Str("HPE_INVALID_CONSTANT".into())),
        }
    };
    Ok(Data::List(vec![
        Data::Num((end + 4) as f64),
        x,
        y,
        Data::Num(major as f64),
        Data::Num(minor as f64),
        Data::List(headers),
        Data::Num(cl),
        Data::Bool(chunked),
        Data::Bool(upgrade && conn_upgrade),
        Data::List(lower),
    ]))
}

pub fn utf8_len(a: &[Data]) -> OpResult {
    Ok(Data::Num(view(arg(a, 0))?.len() as f64))
}

pub fn bad_value(a: &[Data]) -> OpResult {
    let s = arg(a, 0).str()?;
    Ok(Data::Bool(s.chars().any(|c| !(c == '\t' || ('\u{20}'..='\u{7e}').contains(&c) || ('\u{80}'..='\u{ff}').contains(&c)))))
}

pub fn bad_name(a: &[Data]) -> OpResult {
    let s = arg(a, 0).str()?;
    Ok(Data::Bool(s.is_empty() || !s.bytes().all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c))))
}
