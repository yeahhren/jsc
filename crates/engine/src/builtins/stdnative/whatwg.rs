#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sch {
    Http,
    Https,
    Ws,
    Wss,
    Ftp,
    File,
    Other,
}

impl Sch {
    pub fn of(s: &[u8]) -> Sch {
        match s {
            b"http" => Sch::Http,
            b"https" => Sch::Https,
            b"ws" => Sch::Ws,
            b"wss" => Sch::Wss,
            b"ftp" => Sch::Ftp,
            b"file" => Sch::File,
            _ => Sch::Other,
        }
    }

    pub fn special(self) -> bool {
        self != Sch::Other
    }

    pub fn port(self) -> Option<u16> {
        match self {
            Sch::Http | Sch::Ws => Some(80),
            Sch::Https | Sch::Wss => Some(443),
            Sch::Ftp => Some(21),
            _ => None,
        }
    }
}

const fn bits(extra: &[u8], base: u128) -> u128 {
    let mut s = base;
    let mut i = 0;
    while i < extra.len() {
        s |= 1u128 << extra[i];
        i += 1;
    }
    s
}

pub const C0: u128 = (u32::MAX as u128) | (1u128 << 127);
pub const FRAGMENT: u128 = bits(b" \"<>`", C0);
pub const QUERY: u128 = bits(b" \"#<>", C0);
pub const SPECIAL_QUERY: u128 = bits(b"'", QUERY);
pub const PATH: u128 = bits(b"?^`{}", QUERY);
pub const USERINFO: u128 = bits(b"/:;=@[\\]|", PATH);
const FORBIDDEN_HOST: u128 = bits(b"\0\t\n\r #/:<>?@[\\]^|", 0);
const FORBIDDEN_DOMAIN: u128 = bits(b"%", FORBIDDEN_HOST | C0);

#[inline(always)]
fn has(set: u128, c: u32) -> bool {
    c < 128 && (set >> c) & 1 == 1
}

const HEX: &[u8; 16] = b"0123456789ABCDEF";

#[inline(always)]
fn pct(out: &mut Vec<u8>, b: u8) {
    out.extend_from_slice(&[b'%', HEX[(b >> 4) as usize], HEX[(b & 15) as usize]]);
}

#[inline]
fn push_enc(out: &mut Vec<u8>, s: &[u16], i: usize, set: u128) -> usize {
    let u = s[i] as u32;
    if u < 0x80 {
        if has(set, u) {
            pct(out, u as u8);
        } else {
            out.push(u as u8);
        }
        return i + 1;
    }
    let (cp, n) = if (0xD800..0xDC00).contains(&u) && i + 1 < s.len() && (0xDC00..0xE000).contains(&(s[i + 1] as u32)) {
        (0x10000 + ((u - 0xD800) << 10) + (s[i + 1] as u32 - 0xDC00), 2)
    } else if (0xD800..0xE000).contains(&u) {
        (0xFFFD, 1)
    } else {
        (u, 1)
    };
    let ch = char::from_u32(cp).unwrap_or('\u{FFFD}');
    let mut buf = [0u8; 4];
    for &b in ch.encode_utf8(&mut buf).as_bytes() {
        pct(out, b);
    }
    i + n
}

pub fn enc_all(out: &mut Vec<u8>, s: &[u16], set: u128) {
    let mut i = 0;
    while i < s.len() {
        i = push_enc(out, s, i, set);
    }
}

#[inline(always)]
fn alpha(c: u32) -> bool {
    (c | 0x20).wrapping_sub(b'a' as u32) < 26
}

#[inline(always)]
fn digit(c: u32) -> bool {
    c.wrapping_sub(b'0' as u32) < 10
}

fn scheme_char(c: u32) -> bool {
    alpha(c) || digit(c) || c == b'+' as u32 || c == b'-' as u32 || c == b'.' as u32
}

fn is_drive(s: &[u16]) -> bool {
    s.len() == 2 && alpha(s[0] as u32) && (s[1] == b':' as u16 || s[1] == b'|' as u16)
}

fn starts_with_drive(s: &[u16]) -> bool {
    s.len() >= 2 && is_drive(&s[..2]) && (s.len() == 2 || matches!(s[2], 0x2F | 0x5C | 0x3F | 0x23))
}

fn is_sd(s: &[u8]) -> bool {
    s == b"." || s.eq_ignore_ascii_case(b"%2e")
}

fn is_dd(s: &[u8]) -> bool {
    match s.len() {
        2 => s == b"..",
        4 => s.eq_ignore_ascii_case(b".%2e") || s.eq_ignore_ascii_case(b"%2e."),
        6 => s.eq_ignore_ascii_case(b"%2e%2e"),
        _ => false,
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Offs {
    pub scheme_end: usize,
    pub auth: bool,
    pub user: (usize, usize),
    pub pass: (usize, usize),
    pub host_start: usize,
    pub host_end: usize,
    pub port_end: usize,
    pub path_start: usize,
    pub path_end: usize,
    pub query_end: usize,
    pub len: usize,
}

impl Offs {
    pub fn opaque<T: Copy + Into<u32>>(&self, s: &[T]) -> bool {
        !self.auth && (self.path_start == self.len || s[self.path_start].into() != b'/' as u32)
    }
}

pub fn scan<T: Copy + Into<u32>>(s: &[T]) -> Offs {
    let len = s.len();
    let c = |i: usize| -> u32 { s[i].into() };
    let mut o = Offs { len, ..Offs::default() };
    let colon = (0..len).find(|&i| c(i) == b':' as u32).unwrap_or(len);
    o.scheme_end = colon;
    let mut i = (colon + 1).min(len);
    if i + 1 < len && c(i) == b'/' as u32 && c(i + 1) == b'/' as u32 {
        o.auth = true;
        let a = i + 2;
        let mut e = a;
        while e < len && !matches!(c(e), 0x2F | 0x3F | 0x23) {
            e += 1;
        }
        let hs = match (a..e).rev().find(|&k| c(k) == b'@' as u32) {
            Some(k) => {
                match (a..k).find(|&j| c(j) == b':' as u32) {
                    Some(j) => {
                        o.user = (a, j);
                        o.pass = (j + 1, k);
                    }
                    None => {
                        o.user = (a, k);
                        o.pass = (k, k);
                    }
                }
                k + 1
            }
            None => {
                o.user = (a, a);
                o.pass = (a, a);
                a
            }
        };
        o.host_start = hs;
        o.host_end = if hs < e && c(hs) == b'[' as u32 {
            (hs..e).find(|&j| c(j) == b']' as u32).map_or(e, |j| j + 1)
        } else {
            (hs..e).find(|&j| c(j) == b':' as u32).unwrap_or(e)
        };
        o.port_end = e;
        i = e;
    } else {
        o.user = (i, i);
        o.pass = (i, i);
        o.host_start = i;
        o.host_end = i;
        o.port_end = i;
        if i + 2 < len && c(i) == b'/' as u32 && c(i + 1) == b'.' as u32 && c(i + 2) == b'/' as u32 {
            i += 2;
        }
    }
    o.path_start = i;
    let mut e = i;
    while e < len && c(e) != b'?' as u32 && c(e) != b'#' as u32 {
        e += 1;
    }
    o.path_end = e;
    let mut q = e;
    if e < len && c(e) == b'?' as u32 {
        while q < len && c(q) != b'#' as u32 {
            q += 1;
        }
    }
    o.query_end = q;
    o
}

fn dot_seg(s: &[u16]) -> bool {
    if s.is_empty() || s.len() > 6 || s.iter().any(|&c| c >= 0x80) {
        return false;
    }
    let mut b = [0u8; 6];
    for (i, &c) in s.iter().enumerate() {
        b[i] = c as u8;
    }
    is_sd(&b[..s.len()]) || is_dd(&b[..s.len()])
}

fn clean_path(s: &[u16], mut p: usize) -> Option<usize> {
    let mut seg = p;
    while p < s.len() {
        let c = s[p] as u32;
        if c == b'?' as u32 || c == b'#' as u32 {
            break;
        }
        if c == b'/' as u32 {
            if dot_seg(&s[seg..p]) {
                return None;
            }
            seg = p + 1;
        } else if c >= 0x80 || c == b'\\' as u32 || has(PATH, c) {
            return None;
        }
        p += 1;
    }
    if dot_seg(&s[seg..p]) {
        return None;
    }
    Some(p)
}

fn clean_rest(s: &[u16], mut p: usize) -> bool {
    if p < s.len() && s[p] == QM {
        p += 1;
        while p < s.len() && s[p] != HS {
            let c = s[p] as u32;
            if c >= 0x80 || has(SPECIAL_QUERY, c) {
                return false;
            }
            p += 1;
        }
    }
    if p < s.len() {
        p += 1;
        while p < s.len() {
            let c = s[p] as u32;
            if c >= 0x80 || has(FRAGMENT, c) {
                return false;
            }
            p += 1;
        }
    }
    true
}

pub fn canonical(s: &[u16]) -> bool {
    let n = s.len();
    let mut i = 0;
    while i < n && (s[i] as u32).wrapping_sub(b'a' as u32) < 26 {
        i += 1;
    }
    if i + 2 >= n || s[i] != b':' as u16 || s[i + 1] != SL || s[i + 2] != SL {
        return false;
    }
    let mut sb = [0u8; 5];
    if i > 5 {
        return false;
    }
    for k in 0..i {
        sb[k] = s[k] as u8;
    }
    let sch = Sch::of(&sb[..i]);
    if !sch.special() || sch == Sch::File {
        return false;
    }
    let a = i + 3;
    let mut e = a;
    let mut at = None;
    while e < n && !matches!(s[e], SL | QM | HS) {
        if s[e] == b'@' as u16 {
            at = Some(e);
        }
        e += 1;
    }
    if e >= n || s[e] != SL {
        return false;
    }
    let hs = match at {
        Some(k) => {
            let col = (a..k).find(|&j| s[j] == b':' as u16);
            match col {
                Some(j) if j + 1 == k => return false,
                None if k == a => return false,
                _ => {}
            }
            for j in a..k {
                let c = s[j] as u32;
                if Some(j) == col {
                    continue;
                }
                if c >= 0x80 || has(USERINFO, c) {
                    return false;
                }
            }
            k + 1
        }
        None => a,
    };
    let mut he = hs;
    while he < e && s[he] != b':' as u16 {
        let c = s[he] as u32;
        if !((c.wrapping_sub(b'a' as u32) < 26) || digit(c) || c == b'-' as u32 || c == b'.' as u32 || c == b'_' as u32) {
            return false;
        }
        he += 1;
    }
    if he == hs {
        return false;
    }
    let mut hb = [0u8; 64];
    let host = &s[hs..he];
    if host.len() <= 64 {
        for (k, &c) in host.iter().enumerate() {
            hb[k] = c as u8;
        }
        let h = &hb[..host.len()];
        if ends_in_number(h) || h.windows(4).any(|w| w == b"xn--") {
            return false;
        }
    } else {
        let h: Vec<u8> = host.iter().map(|&c| c as u8).collect();
        if ends_in_number(&h) || h.windows(4).any(|w| w == b"xn--") {
            return false;
        }
    }
    if he < e {
        let ps = he + 1;
        if ps == e || e - ps > 5 || (s[ps] == b'0' as u16 && e - ps > 1) {
            return false;
        }
        let mut v = 0u32;
        for &c in &s[ps..e] {
            if !digit(c as u32) {
                return false;
            }
            v = v * 10 + (c as u32 - b'0' as u32);
        }
        if v > 65535 || sch.port() == Some(v as u16) {
            return false;
        }
    }
    match clean_path(s, e) {
        Some(p) => clean_rest(s, p),
        None => false,
    }
}

pub fn simple_rel(s: &[u16], base: &Base, out: &mut Vec<u8>) -> bool {
    if s.is_empty() || !base.o.auth || !base.sch.special() || base.sch == Sch::File {
        return false;
    }
    let c0 = s[0] as u32;
    if c0 <= 0x20 || matches!(s[0], SL | BS | QM | HS) || (s[s.len() - 1] as u32) <= 0x20 {
        return false;
    }
    if alpha(c0) {
        let mut k = 1;
        while k < s.len() && scheme_char(s[k] as u32) {
            k += 1;
        }
        if k < s.len() && s[k] == b':' as u16 {
            return false;
        }
    }
    if s.len() >= 2 && is_drive(&s[..2]) {
        return false;
    }
    let Some(p) = clean_path(s, 0) else { return false };
    let bp = base.path();
    let Some(last) = bp.iter().rposition(|&b| b == b'/') else { return false };
    out.clear();
    out.extend_from_slice(&base.s[..base.o.path_start + last + 1]);
    out.extend(s[..p].iter().map(|&c| c as u8));
    let mut i = p;
    if i < s.len() && s[i] == QM {
        out.push(b'?');
        i += 1;
        while i < s.len() && s[i] != HS {
            let c = s[i] as u32;
            if c == b'\t' as u32 || c == b'\n' as u32 || c == b'\r' as u32 {
                i += 1;
                continue;
            }
            i = push_enc(out, s, i, SPECIAL_QUERY);
        }
    }
    if i < s.len() {
        out.push(b'#');
        i += 1;
        while i < s.len() {
            let c = s[i] as u32;
            if c == b'\t' as u32 || c == b'\n' as u32 || c == b'\r' as u32 {
                i += 1;
                continue;
            }
            i = push_enc(out, s, i, FRAGMENT);
        }
    }
    true
}

pub struct Base<'a> {
    pub s: &'a [u8],
    pub o: Offs,
    pub sch: Sch,
}

impl<'a> Base<'a> {
    pub fn new(s: &'a [u8]) -> Base<'a> {
        let o = scan(s);
        Base { s, o, sch: Sch::of(&s[..o.scheme_end]) }
    }
    fn opaque(&self) -> bool {
        self.o.opaque(self.s)
    }
    fn auth(&self) -> &'a [u8] {
        if self.o.auth {
            &self.s[self.o.scheme_end + 1..self.o.port_end]
        } else {
            &[]
        }
    }
    fn path(&self) -> &'a [u8] {
        &self.s[self.o.path_start..self.o.path_end]
    }
    fn path_query(&self) -> &'a [u8] {
        &self.s[self.o.path_start..self.o.query_end]
    }
}

fn hexv(c: u32) -> Option<u32> {
    match c {
        0x30..=0x39 => Some(c - 0x30),
        0x41..=0x46 => Some(c - 0x41 + 10),
        0x61..=0x66 => Some(c - 0x61 + 10),
        _ => None,
    }
}

fn ipv4_num(p: &[u8]) -> Option<u64> {
    if p.is_empty() {
        return None;
    }
    let (r, d) = if p.len() >= 2 && p[0] == b'0' && (p[1] | 0x20) == b'x' {
        (16, &p[2..])
    } else if p.len() >= 2 && p[0] == b'0' {
        (8, &p[1..])
    } else {
        (10, p)
    };
    let mut v: u64 = 0;
    for &b in d {
        let x = match r {
            16 => hexv(b as u32)?,
            _ => {
                let x = (b as u32).wrapping_sub(b'0' as u32);
                if x >= r {
                    return None;
                }
                x
            }
        } as u64;
        v = v.saturating_mul(r as u64).saturating_add(x).min(1 << 40);
    }
    Some(v)
}

fn ends_in_number(d: &[u8]) -> bool {
    let d = d.strip_suffix(b".").unwrap_or(d);
    let last = match d.iter().rposition(|&b| b == b'.') {
        Some(i) => &d[i + 1..],
        None => d,
    };
    if !last.is_empty() && last.iter().all(|b| b.is_ascii_digit()) {
        return true;
    }
    ipv4_num(last).is_some()
}

fn ipv4(d: &[u8]) -> Option<u32> {
    let d = if d.len() > 1 && d.ends_with(b".") { &d[..d.len() - 1] } else { d };
    let mut nums = [0u64; 4];
    let mut k = 0;
    for part in d.split(|&b| b == b'.') {
        if k == 4 {
            return None;
        }
        nums[k] = ipv4_num(part)?;
        k += 1;
    }
    for &x in &nums[..k - 1] {
        if x > 255 {
            return None;
        }
    }
    if nums[k - 1] >= 1u64 << (8 * (5 - k)) {
        return None;
    }
    let mut v = nums[k - 1];
    for (i, &x) in nums[..k - 1].iter().enumerate() {
        v += x << (8 * (3 - i));
    }
    Some(v as u32)
}

fn write_num(out: &mut Vec<u8>, v: u32) {
    let mut buf = [0u8; 10];
    let mut i = buf.len();
    let mut v = v;
    loop {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    out.extend_from_slice(&buf[i..]);
}

fn ipv6(s: &[u16]) -> Option<[u16; 8]> {
    let mut a = [0u16; 8];
    let mut piece = 0usize;
    let mut compress: Option<usize> = None;
    let mut p = 0usize;
    let at = |i: usize| -> Option<u32> { s.get(i).map(|&c| c as u32) };
    let colon = b':' as u32;
    if at(0) == Some(colon) {
        if at(1) != Some(colon) {
            return None;
        }
        p = 2;
        piece = 1;
        compress = Some(1);
    }
    while at(p).is_some() {
        if piece == 8 {
            return None;
        }
        if at(p) == Some(colon) {
            if compress.is_some() {
                return None;
            }
            p += 1;
            piece += 1;
            compress = Some(piece);
            continue;
        }
        let mut value: u32 = 0;
        let mut length = 0;
        while length < 4 {
            match at(p).and_then(hexv) {
                Some(x) => {
                    value = value * 16 + x;
                    p += 1;
                    length += 1;
                }
                None => break,
            }
        }
        if at(p) == Some(b'.' as u32) {
            if length == 0 {
                return None;
            }
            p -= length;
            if piece > 6 {
                return None;
            }
            let mut seen = 0;
            while at(p).is_some() {
                let mut v4: Option<u32> = None;
                if seen > 0 {
                    if at(p) == Some(b'.' as u32) && seen < 4 {
                        p += 1;
                    } else {
                        return None;
                    }
                }
                if !at(p).is_some_and(digit) {
                    return None;
                }
                while let Some(c) = at(p).filter(|&c| digit(c)) {
                    let n = c - b'0' as u32;
                    v4 = match v4 {
                        None => Some(n),
                        Some(0) => return None,
                        Some(x) => Some(x * 10 + n),
                    };
                    if v4.unwrap_or(0) > 255 {
                        return None;
                    }
                    p += 1;
                }
                a[piece] = (a[piece] as u32 * 0x100 + v4.unwrap_or(0)) as u16;
                seen += 1;
                if seen == 2 || seen == 4 {
                    piece += 1;
                }
            }
            if seen != 4 {
                return None;
            }
            break;
        } else if at(p) == Some(colon) {
            p += 1;
            at(p)?;
        } else if at(p).is_some() {
            return None;
        }
        a[piece] = value as u16;
        piece += 1;
    }
    match compress {
        Some(c) => {
            let mut swaps = piece - c;
            piece = 7;
            while piece != 0 && swaps > 0 {
                a.swap(piece, c + swaps - 1);
                piece -= 1;
                swaps -= 1;
            }
        }
        None if piece != 8 => return None,
        None => {}
    }
    Some(a)
}

fn ser6(a: &[u16; 8], out: &mut Vec<u8>) {
    let (mut best, mut best_len) = (None, 1);
    let mut i = 0;
    while i < 8 {
        if a[i] == 0 {
            let mut j = i;
            while j < 8 && a[j] == 0 {
                j += 1;
            }
            if j - i > best_len {
                best = Some(i);
                best_len = j - i;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    let mut ignore0 = false;
    for (i, &x) in a.iter().enumerate() {
        if ignore0 && x == 0 {
            continue;
        }
        ignore0 = false;
        if best == Some(i) {
            out.extend_from_slice(if i == 0 { b"::" } else { b":" });
            ignore0 = true;
            continue;
        }
        let mut started = false;
        for k in (0..4).rev() {
            let n = (x >> (k * 4)) & 15;
            if n != 0 || started || k == 0 {
                started = true;
                out.push(b"0123456789abcdef"[n as usize]);
            }
        }
        if i != 7 {
            out.push(b':');
        }
    }
}

fn decode_pct(s: &[u16]) -> Vec<u8> {
    let mut utf = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let u = s[i] as u32;
        if u < 0x80 {
            utf.push(u as u8);
            i += 1;
        } else {
            let mut tmp = Vec::new();
            i = push_enc(&mut tmp, s, i, 0);
            let mut k = 0;
            while k < tmp.len() {
                let h = (hexv(tmp[k + 1] as u32).unwrap_or(0) << 4) | hexv(tmp[k + 2] as u32).unwrap_or(0);
                utf.push(h as u8);
                k += 3;
            }
        }
    }
    let mut out = Vec::with_capacity(utf.len());
    let mut i = 0;
    while i < utf.len() {
        if utf[i] == b'%' && i + 2 < utf.len() {
            if let (Some(h), Some(l)) = (hexv(utf[i + 1] as u32), hexv(utf[i + 2] as u32)) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(utf[i]);
        i += 1;
    }
    out
}

pub fn host_parse(buf: &[u16], opaque: bool, out: &mut Vec<u8>) -> Option<()> {
    if buf.first() == Some(&(b'[' as u16)) {
        if buf.len() < 2 || buf.last() != Some(&(b']' as u16)) {
            return None;
        }
        let a = ipv6(&buf[1..buf.len() - 1])?;
        out.push(b'[');
        ser6(&a, out);
        out.push(b']');
        return Some(());
    }
    if opaque {
        if buf.iter().any(|&c| has(FORBIDDEN_HOST, c as u32)) {
            return None;
        }
        enc_all(out, buf, C0);
        return Some(());
    }
    let m = out.len();
    if buf.iter().all(|&c| c < 0x80 && c != b'%' as u16) {
        out.extend(buf.iter().map(|&c| (c as u8).to_ascii_lowercase()));
    } else {
        let bytes = decode_pct(buf);
        if bytes.is_ascii() {
            out.extend(bytes.iter().map(|b| b.to_ascii_lowercase()));
        } else {
            let d = String::from_utf8_lossy(&bytes);
            let r = ::url::quirks::domain_to_ascii(&d);
            if r.is_empty() {
                return None;
            }
            out.extend_from_slice(r.as_bytes());
        }
    }
    if out.len() == m {
        return None;
    }
    if out[m..].iter().any(|&b| has(FORBIDDEN_DOMAIN, b as u32) || b >= 0x80) {
        return None;
    }
    if ends_in_number(&out[m..]) {
        let v = ipv4(&out[m..])?;
        out.truncate(m);
        for k in 0..4 {
            write_num(out, (v >> (24 - 8 * k)) & 255);
            if k < 3 {
                out.push(b'.');
            }
        }
    }
    Some(())
}

const SL: u16 = b'/' as u16;
const BS: u16 = b'\\' as u16;
const QM: u16 = b'?' as u16;
const HS: u16 = b'#' as u16;

fn shorten(out: &mut Vec<u8>, ps: usize, file: bool) {
    let path = &out[ps..];
    if file && path.len() == 3 && path[0] == b'/' && alpha(path[1] as u32) && path[2] == b':' {
        return;
    }
    if let Some(i) = path.iter().rposition(|&b| b == b'/') {
        out.truncate(ps + i);
    }
}

pub enum Stop {
    End,
    Query(usize),
    Fragment(usize),
}

pub fn path_run(out: &mut Vec<u8>, ps: usize, s: &[u16], mut p: usize, special: bool, file: bool, ovr: bool, drive: Option<&[u16]>) -> Stop {
    out.push(b'/');
    let mut seg = out.len();
    if let Some(d) = drive {
        out.extend(d.iter().map(|&c| c as u8));
    }
    loop {
        let c = s.get(p).copied();
        let slash = c == Some(SL) || (special && c == Some(BS));
        if c.is_none() || slash || (!ovr && (c == Some(QM) || c == Some(HS))) {
            if is_dd(&out[seg..]) {
                out.truncate(seg - 1);
                shorten(out, ps, file);
                if !slash {
                    out.push(b'/');
                }
            } else if is_sd(&out[seg..]) {
                out.truncate(seg - 1);
                if !slash {
                    out.push(b'/');
                }
            } else if file && seg - 1 == ps && out.len() - seg == 2 && alpha(out[seg] as u32) && (out[seg + 1] == b':' || out[seg + 1] == b'|') {
                out[seg + 1] = b':';
            }
            if slash {
                p += 1;
                out.push(b'/');
                seg = out.len();
                continue;
            }
            return match c {
                Some(QM) => Stop::Query(p + 1),
                Some(HS) => Stop::Fragment(p + 1),
                _ => Stop::End,
            };
        }
        let mut q = p;
        while q < s.len() {
            let u = s[q] as u32;
            if u >= 0x80 || has(PATH, u) || u == b'/' as u32 || u == b'\\' as u32 {
                break;
            }
            q += 1;
        }
        if q > p {
            out.extend(s[p..q].iter().map(|&c| c as u8));
            p = q;
            continue;
        }
        if c == Some(BS) {
            out.push(b'\\');
            p += 1;
            continue;
        }
        p = push_enc(out, s, p, PATH);
    }
}

fn run_enc(out: &mut Vec<u8>, s: &[u16], mut p: usize, set: u128, stop: Option<u16>) -> Option<usize> {
    while p < s.len() {
        let u = s[p];
        if Some(u) == stop {
            return Some(p + 1);
        }
        if u < 0x80 && !has(set, u as u32) {
            out.push(u as u8);
            p += 1;
        } else {
            p = push_enc(out, s, p, set);
        }
    }
    None
}

enum St {
    Rel,
    RelSlash,
    SpecRelOrAuth,
    PathOrAuth,
    AuthSlashes,
    AuthIgnore,
    Authority,
    Host,
    Port,
    File,
    FileSlash,
    FileHost,
    PathStart,
    Path(Option<(usize, usize)>),
    Opaque,
    Query,
    Fragment,
    Done,
}

pub fn trim(raw: &[u16]) -> std::borrow::Cow<'_, [u16]> {
    let mut a = 0;
    let mut b = raw.len();
    while a < b && raw[a] <= 0x20 {
        a += 1;
    }
    while b > a && raw[b - 1] <= 0x20 {
        b -= 1;
    }
    strip_tn(&raw[a..b])
}

pub fn strip_tn(t: &[u16]) -> std::borrow::Cow<'_, [u16]> {
    if t.iter().any(|&c| c == 9 || c == 10 || c == 13) {
        std::borrow::Cow::Owned(t.iter().copied().filter(|&c| !(c == 9 || c == 10 || c == 13)).collect())
    } else {
        std::borrow::Cow::Borrowed(t)
    }
}

pub fn parse(raw: &[u16], base: Option<&Base>, out: &mut Vec<u8>) -> bool {
    out.clear();
    let s = trim(raw);
    run(&s, base, out).is_some()
}

fn run(s: &[u16], base: Option<&Base>, out: &mut Vec<u8>) -> Option<()> {
    let n = s.len();
    let at = |i: usize| s.get(i).copied();
    let mut p;
    let mut st;
    let sch;
    let mut host = false;
    let mut opaque = false;
    let mut ps = usize::MAX;
    let mut q = 0;
    if n > 0 && alpha(s[0] as u32) {
        q = 1;
        while q < n && scheme_char(s[q] as u32) {
            q += 1;
        }
    }
    if q > 0 && q < n && s[q] == b':' as u16 {
        out.extend(s[..q].iter().map(|&c| (c as u8).to_ascii_lowercase()));
        sch = Sch::of(out);
        out.push(b':');
        p = q + 1;
        st = if sch == Sch::File {
            St::File
        } else if sch.special() {
            if base.is_some_and(|b| b.sch == sch) {
                St::SpecRelOrAuth
            } else {
                St::AuthSlashes
            }
        } else if at(p) == Some(SL) {
            p += 1;
            St::PathOrAuth
        } else {
            St::Opaque
        };
    } else {
        let b = base?;
        p = 0;
        sch = b.sch;
        if b.opaque() {
            if at(0) != Some(HS) {
                return None;
            }
            out.extend_from_slice(&b.s[..b.o.query_end]);
            out.push(b'#');
            p = 1;
            st = St::Fragment;
        } else {
            out.extend_from_slice(&b.s[..=b.o.scheme_end]);
            st = if sch == Sch::File { St::File } else { St::Rel };
        }
    }
    let special = sch.special();
    let file = sch == Sch::File;
    let is_slash = |c: Option<u16>| c == Some(SL) || (special && c == Some(BS));
    loop {
        match st {
            St::SpecRelOrAuth => {
                if at(p) == Some(SL) && at(p + 1) == Some(SL) {
                    p += 2;
                    st = St::AuthIgnore;
                } else {
                    st = St::Rel;
                }
            }
            St::PathOrAuth => {
                if at(p) == Some(SL) {
                    p += 1;
                    st = St::Authority;
                } else {
                    ps = out.len();
                    st = St::Path(None);
                }
            }
            St::Rel => {
                let b = base?;
                let c = at(p);
                if is_slash(c) {
                    p += 1;
                    st = St::RelSlash;
                    continue;
                }
                out.extend_from_slice(b.auth());
                host = b.o.auth;
                ps = out.len();
                match c {
                    Some(QM) => {
                        out.extend_from_slice(b.path());
                        out.push(b'?');
                        p += 1;
                        st = St::Query;
                    }
                    Some(HS) => {
                        out.extend_from_slice(b.path_query());
                        out.push(b'#');
                        p += 1;
                        st = St::Fragment;
                    }
                    Some(_) => {
                        out.extend_from_slice(b.path());
                        shorten(out, ps, file);
                        st = St::Path(None);
                    }
                    None => {
                        out.extend_from_slice(b.path_query());
                        st = St::Done;
                    }
                }
            }
            St::RelSlash => {
                let c = at(p);
                if special && (c == Some(SL) || c == Some(BS)) {
                    p += 1;
                    st = St::AuthIgnore;
                } else if c == Some(SL) {
                    p += 1;
                    st = St::Authority;
                } else {
                    let b = base?;
                    out.extend_from_slice(b.auth());
                    host = b.o.auth;
                    ps = out.len();
                    st = St::Path(None);
                }
            }
            St::AuthSlashes => {
                if at(p) == Some(SL) && at(p + 1) == Some(SL) {
                    p += 2;
                }
                st = St::AuthIgnore;
            }
            St::AuthIgnore => {
                while at(p) == Some(SL) || at(p) == Some(BS) {
                    p += 1;
                }
                st = St::Authority;
            }
            St::Authority => {
                out.extend_from_slice(b"//");
                host = true;
                let mut e = p;
                while e < n && !(s[e] == SL || s[e] == QM || s[e] == HS || (special && s[e] == BS)) {
                    e += 1;
                }
                if let Some(a) = (p..e).rev().find(|&k| s[k] == b'@' as u16) {
                    if a + 1 == e {
                        return None;
                    }
                    let ui = &s[p..a];
                    let (u, pw) = match ui.iter().position(|&c| c == b':' as u16) {
                        Some(k) => (&ui[..k], &ui[k + 1..]),
                        None => (ui, &ui[ui.len()..]),
                    };
                    let m = out.len();
                    enc_all(out, u, USERINFO);
                    if !pw.is_empty() {
                        out.push(b':');
                        enc_all(out, pw, USERINFO);
                    }
                    if out.len() > m {
                        out.push(b'@');
                    }
                    p = a + 1;
                }
                st = St::Host;
            }
            St::Host => {
                let hs = p;
                let mut q = p;
                let mut br = false;
                while q < n {
                    let c = s[q];
                    if c == b':' as u16 && !br {
                        break;
                    }
                    if c == SL || c == QM || c == HS || (special && c == BS) {
                        break;
                    }
                    if c == b'[' as u16 {
                        br = true;
                    } else if c == b']' as u16 {
                        br = false;
                    }
                    q += 1;
                }
                let buf = &s[hs..q];
                if at(q) == Some(b':' as u16) {
                    if buf.is_empty() {
                        return None;
                    }
                    host_parse(buf, !special, out)?;
                    p = q + 1;
                    st = St::Port;
                } else {
                    if special && buf.is_empty() {
                        return None;
                    }
                    host_parse(buf, !special, out)?;
                    p = q;
                    st = St::PathStart;
                }
            }
            St::Port => {
                let ds = p;
                let mut v: u32 = 0;
                while let Some(c) = at(p).filter(|&c| digit(c as u32)) {
                    v = v * 10 + (c - b'0' as u16) as u32;
                    if v > 65535 {
                        return None;
                    }
                    p += 1;
                }
                let c = at(p);
                if !(c.is_none() || c == Some(SL) || c == Some(QM) || c == Some(HS) || (special && c == Some(BS))) {
                    return None;
                }
                if p > ds && Some(v as u16) != sch.port() {
                    out.push(b':');
                    write_num(out, v);
                }
                st = St::PathStart;
            }
            St::File => {
                let c = at(p);
                if c == Some(SL) || c == Some(BS) {
                    p += 1;
                    st = St::FileSlash;
                } else if let Some(b) = base.filter(|b| b.sch == Sch::File) {
                    out.extend_from_slice(b.auth());
                    host = true;
                    ps = out.len();
                    match c {
                        Some(QM) => {
                            out.extend_from_slice(b.path());
                            out.push(b'?');
                            p += 1;
                            st = St::Query;
                        }
                        Some(HS) => {
                            out.extend_from_slice(b.path_query());
                            out.push(b'#');
                            p += 1;
                            st = St::Fragment;
                        }
                        Some(_) => {
                            if !starts_with_drive(&s[p..]) {
                                out.extend_from_slice(b.path());
                                shorten(out, ps, true);
                            }
                            st = St::Path(None);
                        }
                        None => {
                            out.extend_from_slice(b.path_query());
                            st = St::Done;
                        }
                    }
                } else {
                    out.extend_from_slice(b"//");
                    host = true;
                    ps = out.len();
                    st = St::Path(None);
                }
            }
            St::FileSlash => {
                let c = at(p);
                if c == Some(SL) || c == Some(BS) {
                    p += 1;
                    st = St::FileHost;
                } else {
                    match base.filter(|b| b.sch == Sch::File) {
                        Some(b) => {
                            out.extend_from_slice(b.auth());
                            ps = out.len();
                            let bp = b.path();
                            if !starts_with_drive(&s[p..]) && bp.len() >= 3 && bp[0] == b'/' && alpha(bp[1] as u32) && bp[2] == b':' && (bp.len() == 3 || bp[3] == b'/') {
                                out.extend_from_slice(&bp[..3]);
                            }
                        }
                        None => {
                            out.extend_from_slice(b"//");
                            ps = out.len();
                        }
                    }
                    host = true;
                    st = St::Path(None);
                }
            }
            St::FileHost => {
                let hs = p;
                let mut q = p;
                while q < n && !matches!(s[q], SL | BS | QM | HS) {
                    q += 1;
                }
                let buf = &s[hs..q];
                p = q;
                out.extend_from_slice(b"//");
                host = true;
                if is_drive(buf) {
                    ps = out.len();
                    st = St::Path(Some((hs, q)));
                } else {
                    if !buf.is_empty() {
                        let m = out.len();
                        host_parse(buf, false, out)?;
                        if &out[m..] == b"localhost" {
                            out.truncate(m);
                        }
                    }
                    st = St::PathStart;
                }
            }
            St::PathStart => {
                ps = out.len();
                let c = at(p);
                if special {
                    if c == Some(SL) || c == Some(BS) {
                        p += 1;
                    }
                    st = St::Path(None);
                } else if c == Some(QM) {
                    out.push(b'?');
                    p += 1;
                    st = St::Query;
                } else if c == Some(HS) {
                    out.push(b'#');
                    p += 1;
                    st = St::Fragment;
                } else if c.is_some() {
                    if c == Some(SL) {
                        p += 1;
                    }
                    st = St::Path(None);
                } else {
                    st = St::Done;
                }
            }
            St::Path(d) => {
                let drive = d.map(|(a, b)| &s[a..b]);
                st = match path_run(out, ps, s, p, special, file, false, drive) {
                    Stop::End => St::Done,
                    Stop::Query(np) => {
                        out.push(b'?');
                        p = np;
                        St::Query
                    }
                    Stop::Fragment(np) => {
                        out.push(b'#');
                        p = np;
                        St::Fragment
                    }
                };
            }
            St::Opaque => {
                opaque = true;
                ps = out.len();
                st = St::Done;
                while p < n {
                    let c = s[p];
                    if c == QM {
                        out.push(b'?');
                        p += 1;
                        st = St::Query;
                        break;
                    }
                    if c == HS {
                        out.push(b'#');
                        p += 1;
                        st = St::Fragment;
                        break;
                    }
                    if c == b' ' as u16 {
                        if at(p + 1) == Some(QM) || at(p + 1) == Some(HS) {
                            out.extend_from_slice(b"%20");
                        } else {
                            out.push(b' ');
                        }
                        p += 1;
                    } else {
                        p = push_enc(out, s, p, C0);
                    }
                }
            }
            St::Query => {
                let set = if special { SPECIAL_QUERY } else { QUERY };
                match run_enc(out, s, p, set, Some(HS)) {
                    Some(np) => {
                        out.push(b'#');
                        p = np;
                        st = St::Fragment;
                    }
                    None => st = St::Done,
                }
            }
            St::Fragment => {
                run_enc(out, s, p, FRAGMENT, None);
                st = St::Done;
            }
            St::Done => break,
        }
    }
    if !host && !opaque && ps != usize::MAX && out.len() >= ps + 2 && out[ps] == b'/' && out[ps + 1] == b'/' {
        out.splice(ps..ps, *b"/.");
    }
    Some(())
}

pub struct Parts {
    pub scheme: Vec<u8>,
    pub sch: Sch,
    pub user: Vec<u8>,
    pub pass: Vec<u8>,
    pub host: Option<Vec<u8>>,
    pub port: Option<u16>,
    pub path: Vec<u8>,
    pub opaque: bool,
    pub query: Option<Vec<u8>>,
    pub frag: Option<Vec<u8>>,
}

impl Parts {
    pub fn of(h: &[u8]) -> Parts {
        let o = scan(h);
        let port = if o.port_end > o.host_end + 1 { std::str::from_utf8(&h[o.host_end + 1..o.port_end]).ok().and_then(|p| p.parse().ok()) } else { None };
        Parts {
            scheme: h[..o.scheme_end].to_vec(),
            sch: Sch::of(&h[..o.scheme_end]),
            user: h[o.user.0..o.user.1].to_vec(),
            pass: h[o.pass.0..o.pass.1].to_vec(),
            host: o.auth.then(|| h[o.host_start..o.host_end].to_vec()),
            port,
            path: h[o.path_start..o.path_end].to_vec(),
            opaque: o.opaque(h),
            query: (o.path_end < o.len && h[o.path_end] == b'?').then(|| h[o.path_end + 1..o.query_end].to_vec()),
            frag: (o.query_end < o.len).then(|| h[o.query_end + 1..].to_vec()),
        }
    }

    pub fn ser(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.scheme.len() + self.path.len() + 16);
        out.extend_from_slice(&self.scheme);
        out.push(b':');
        match &self.host {
            Some(h) => {
                out.extend_from_slice(b"//");
                if !self.user.is_empty() || !self.pass.is_empty() {
                    out.extend_from_slice(&self.user);
                    if !self.pass.is_empty() {
                        out.push(b':');
                        out.extend_from_slice(&self.pass);
                    }
                    out.push(b'@');
                }
                out.extend_from_slice(h);
                if let Some(p) = self.port {
                    out.push(b':');
                    write_num(&mut out, p as u32);
                }
            }
            None if !self.opaque && self.path.starts_with(b"//") => out.extend_from_slice(b"/."),
            None => {}
        }
        out.extend_from_slice(&self.path);
        if let Some(q) = &self.query {
            out.push(b'?');
            out.extend_from_slice(q);
        }
        if let Some(f) = &self.frag {
            out.push(b'#');
            out.extend_from_slice(f);
        }
        out
    }

    fn no_creds(&self) -> bool {
        match &self.host {
            None => true,
            Some(h) => h.is_empty() || self.sch == Sch::File,
        }
    }
}

fn host_value(u: &mut Parts, v: &[u16], hostname: bool) -> Option<()> {
    if u.sch == Sch::File {
        let q = v.iter().position(|&c| matches!(c, SL | BS | QM | HS)).unwrap_or(v.len());
        let buf = &v[..q];
        if buf.is_empty() {
            u.host = Some(Vec::new());
            return Some(());
        }
        let mut h = Vec::new();
        host_parse(buf, false, &mut h)?;
        if h == b"localhost" {
            h.clear();
        }
        u.host = Some(h);
        return Some(());
    }
    let special = u.sch.special();
    let mut q = 0;
    let mut br = false;
    while q < v.len() {
        let c = v[q];
        if c == b':' as u16 && !br {
            break;
        }
        if c == SL || c == QM || c == HS || (special && c == BS) {
            break;
        }
        if c == b'[' as u16 {
            br = true;
        } else if c == b']' as u16 {
            br = false;
        }
        q += 1;
    }
    let buf = &v[..q];
    if v.get(q) == Some(&(b':' as u16)) {
        if buf.is_empty() || hostname {
            return None;
        }
        let mut h = Vec::new();
        host_parse(buf, !special, &mut h)?;
        u.host = Some(h);
        let mut p = q + 1;
        let mut val: u32 = 0;
        let ds = p;
        while let Some(&c) = v.get(p).filter(|&&c| digit(c as u32)) {
            val = val * 10 + (c - b'0' as u16) as u32;
            if val > 65535 {
                return None;
            }
            p += 1;
        }
        if p > ds {
            u.port = if Some(val as u16) == u.sch.port() { None } else { Some(val as u16) };
        }
        return Some(());
    }
    if special && buf.is_empty() {
        return None;
    }
    if buf.is_empty() && (!u.user.is_empty() || !u.pass.is_empty() || u.port.is_some()) {
        return None;
    }
    let mut h = Vec::new();
    host_parse(buf, !special, &mut h)?;
    u.host = Some(h);
    Some(())
}

pub fn update(href: &[u8], kind: i32, value: &[u16]) -> Option<Vec<u8>> {
    let mut u = Parts::of(href);
    let v = strip_tn(value);
    let v: &[u16] = &v;
    match kind {
        1 => {
            if v.is_empty() || !alpha(v[0] as u32) {
                return None;
            }
            let mut q = 1;
            while q < v.len() && scheme_char(v[q] as u32) {
                q += 1;
            }
            if q < v.len() && v[q] != b':' as u16 {
                return None;
            }
            let ns: Vec<u8> = v[..q].iter().map(|&c| (c as u8).to_ascii_lowercase()).collect();
            let nsch = Sch::of(&ns);
            if u.sch.special() != nsch.special() {
                return None;
            }
            if (!u.user.is_empty() || !u.pass.is_empty() || u.port.is_some()) && nsch == Sch::File {
                return None;
            }
            if u.sch == Sch::File && u.host.as_deref() == Some(b"") {
                return None;
            }
            u.scheme = ns;
            u.sch = nsch;
            if u.port.is_some() && u.port == nsch.port() {
                u.port = None;
            }
        }
        2 | 3 => {
            if u.no_creds() {
                return None;
            }
            let mut e = Vec::new();
            enc_all(&mut e, v, USERINFO);
            if kind == 2 {
                u.user = e;
            } else {
                u.pass = e;
            }
        }
        4 | 5 => {
            if u.opaque {
                return None;
            }
            let before = u.ser();
            if host_value(&mut u, v, kind == 5).is_none() {
                let after = u.ser();
                return (after != before).then_some(after);
            }
        }
        6 => {
            if u.no_creds() {
                return None;
            }
            if v.is_empty() {
                u.port = None;
            } else {
                let mut p = 0;
                let mut val: u32 = 0;
                while let Some(&c) = v.get(p).filter(|&&c| digit(c as u32)) {
                    val = val * 10 + (c - b'0' as u16) as u32;
                    if val > 65535 {
                        return None;
                    }
                    p += 1;
                }
                if p == 0 {
                    return None;
                }
                u.port = if Some(val as u16) == u.sch.port() { None } else { Some(val as u16) };
            }
        }
        7 => {
            if u.opaque {
                return None;
            }
            let special = u.sch.special();
            let mut out = Vec::new();
            let c = v.first().copied();
            if special {
                let p = usize::from(c == Some(SL) || c == Some(BS));
                path_run(&mut out, 0, v, p, special, u.sch == Sch::File, true, None);
            } else if c.is_some() {
                let p = usize::from(c == Some(SL));
                path_run(&mut out, 0, v, p, special, false, true, None);
            } else if u.host.is_none() {
                out.push(b'/');
            }
            u.path = out;
        }
        8 => {
            if value.is_empty() {
                u.query = None;
            } else {
                let w = if value[0] == QM { &value[1..] } else { value };
                let w = strip_tn(w);
                let mut e = Vec::new();
                enc_all(&mut e, &w, if u.sch.special() { SPECIAL_QUERY } else { QUERY });
                u.query = Some(e);
            }
        }
        9 => {
            if value.is_empty() {
                u.frag = None;
            } else {
                let w = if value[0] == HS { &value[1..] } else { value };
                let w = strip_tn(w);
                let mut e = Vec::new();
                enc_all(&mut e, &w, FRAGMENT);
                u.frag = Some(e);
            }
        }
        _ => return None,
    }
    let out = u.ser();
    (out != href).then_some(out)
}
