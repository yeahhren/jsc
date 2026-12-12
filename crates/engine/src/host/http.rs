pub const MAX_HEAD: usize = 16 * 1024 + 4 * 200 + 64;
pub const MAX_FIELDS: usize = 200;

pub const B_HTTP10: u32 = 1;
pub const B_CLOSE: u32 = 2;
pub const B_KEEPALIVE: u32 = 4;
pub const B_UPGRADE: u32 = 8;
pub const B_EXPECT: u32 = 16;
pub const B_BODY: u32 = 32;
pub const B_CONNECT: u32 = 64;
pub const B_HOST: u32 = 128;
pub const B_EXPECT_OTHER: u32 = 256;
pub const B_HTTP20: u32 = 512;
pub const B_HTTP09: u32 = 1024;

pub const METHODS: [&str; 35] = [
    "ACL", "BIND", "CHECKOUT", "CONNECT", "COPY", "DELETE", "GET", "HEAD", "LINK", "LOCK", "M-SEARCH", "MERGE", "MKACTIVITY", "MKCALENDAR", "MKCOL", "MOVE", "NOTIFY", "OPTIONS", "PATCH", "POST", "PROPFIND", "PROPPATCH", "PURGE", "PUT", "QUERY", "REBIND", "REPORT", "SEARCH", "SOURCE", "SUBSCRIBE", "TRACE", "UNBIND", "UNLINK", "UNLOCK", "UNSUBSCRIBE",
];

macro_rules! table {
    ($f:ident) => {{
        let mut t = [false; 256];
        let mut i = 0;
        while i < 256 {
            t[i] = $f(i as u8);
            i += 1;
        }
        t
    }};
}

const fn is_tchar(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~')
}

const fn is_vchar(c: u8) -> bool {
    c == b'\t' || (c >= 0x20 && c != 0x7f)
}

const fn is_target(c: u8) -> bool {
    c > 0x20 && c != 0x7f
}

static TOKEN: [bool; 256] = table!(is_tchar);
static VALUE: [bool; 256] = table!(is_vchar);
static TARGET: [bool; 256] = table!(is_target);

#[inline]
fn scan(b: &[u8], from: usize, set: &[bool; 256]) -> usize {
    let mut i = from;
    while i < b.len() && set[b[i] as usize] {
        i += 1;
    }
    i
}

#[derive(Clone, Copy)]
pub struct Span {
    pub at: u32,
    pub len: u32,
}

impl Span {
    pub fn of<'a>(&self, b: &'a [u8]) -> &'a [u8] {
        &b[self.at as usize..(self.at + self.len) as usize]
    }
}

pub struct Head {
    pub used: usize,
    pub method: Span,
    pub method_id: u8,
    pub target: Span,
    pub bits: u32,
    pub content_length: Option<u64>,
    pub chunked: bool,
}

pub enum Parsed {
    Partial,
    Error(&'static str),
    Done(Head),
}

fn has_token(v: &[u8], tok: &[u8]) -> bool {
    v.split(|&c| c == b',').any(|p| {
        let p = trim(p);
        p.eq_ignore_ascii_case(tok)
    })
}

fn trim(s: &[u8]) -> &[u8] {
    let mut a = 0;
    let mut b = s.len();
    while a < b && (s[a] == b' ' || s[a] == b'\t') {
        a += 1;
    }
    while b > a && (s[b - 1] == b' ' || s[b - 1] == b'\t') {
        b -= 1;
    }
    &s[a..b]
}

fn method_id(m: &[u8]) -> Option<u8> {
    METHODS.iter().position(|k| k.as_bytes() == m).map(|i| i as u8)
}

pub fn skip_blank(b: &[u8]) -> usize {
    let mut i = 0;
    while i < b.len() && (b[i] == b'\r' || b[i] == b'\n') {
        i += 1;
    }
    i
}

pub fn parse_head(b: &[u8], fields: &mut Vec<(Span, Span)>) -> Parsed {
    fields.clear();
    let partial = |n: usize| if n >= MAX_HEAD { Parsed::Error("HPE_HEADER_OVERFLOW") } else { Parsed::Partial };
    let m_end = scan(b, 0, &TOKEN);
    if m_end == b.len() {
        return partial(b.len());
    }
    if m_end == 0 || b[m_end] != b' ' {
        return Parsed::Error("HPE_INVALID_METHOD");
    }
    let Some(mid) = method_id(&b[..m_end]) else {
        return Parsed::Error("HPE_INVALID_METHOD");
    };
    let t_start = m_end + 1;
    let t_end = scan(b, t_start, &TARGET);
    if t_end == b.len() {
        return partial(b.len());
    }
    if t_end == t_start || b[t_end] != b' ' {
        return Parsed::Error("HPE_INVALID_URL");
    }
    let v = t_end + 1;
    const V11: &[u8] = b"HTTP/1.1\r\n";
    const V10: &[u8] = b"HTTP/1.0\r\n";
    const V20: &[u8] = b"HTTP/2.0\r\n";
    const V09: &[u8] = b"HTTP/0.9\r\n";
    let avail = &b[v..];
    let take = avail.len().min(V11.len());
    if avail[..take] != V11[..take] && avail[..take] != V10[..take] && avail[..take] != V20[..take] && avail[..take] != V09[..take] {
        if avail.len() >= 5 && &avail[..5] != b"HTTP/" {
            return Parsed::Error("HPE_INVALID_CONSTANT");
        }
        if avail.len() >= 8 {
            return Parsed::Error("HPE_INVALID_VERSION");
        }
        if !b"HTTP/".starts_with(&avail[..avail.len().min(5)]) {
            return Parsed::Error("HPE_INVALID_CONSTANT");
        }
    }
    if avail.len() < V11.len() {
        return partial(b.len());
    }
    let mut bits = match (avail[5], avail[7]) {
        (b'1', b'0') => B_HTTP10,
        (b'2', _) => B_HTTP20,
        (b'0', _) => B_HTTP09,
        _ => 0,
    };
    let mut i = v + V11.len();
    let mut content_length: Option<u64> = None;
    let mut chunked = false;
    let mut te = false;
    let mut upgrade_hdr = false;
    let mut conn_upgrade = false;
    loop {
        if i >= b.len() {
            return partial(b.len());
        }
        if b[i] == b'\r' {
            if i + 1 >= b.len() {
                return partial(b.len());
            }
            if b[i + 1] != b'\n' {
                return Parsed::Error("HPE_LF_EXPECTED");
            }
            i += 2;
            break;
        }
        if fields.len() >= MAX_FIELDS {
            return Parsed::Error("HPE_HEADER_OVERFLOW");
        }
        let n_end = scan(b, i, &TOKEN);
        if n_end == b.len() {
            return partial(b.len());
        }
        if n_end == i || b[n_end] != b':' {
            return Parsed::Error("HPE_INVALID_HEADER_TOKEN");
        }
        let mut vs = n_end + 1;
        while vs < b.len() && (b[vs] == b' ' || b[vs] == b'\t') {
            vs += 1;
        }
        let ve = scan(b, vs, &VALUE);
        if ve == b.len() {
            return partial(b.len());
        }
        if b[ve] != b'\r' {
            return Parsed::Error("HPE_INVALID_HEADER_TOKEN");
        }
        if ve + 1 >= b.len() {
            return partial(b.len());
        }
        if b[ve + 1] != b'\n' {
            return Parsed::Error("HPE_LF_EXPECTED");
        }
        let mut vt = ve;
        while vt > vs && (b[vt - 1] == b' ' || b[vt - 1] == b'\t') {
            vt -= 1;
        }
        let name = &b[i..n_end];
        let value = &b[vs..vt];
        match name.len() {
            4 if name.eq_ignore_ascii_case(b"host") => bits |= B_HOST,
            6 if name.eq_ignore_ascii_case(b"expect") => {
                if value.windows(12).any(|w| w.eq_ignore_ascii_case(b"100-continue")) {
                    bits |= B_EXPECT;
                } else {
                    bits |= B_EXPECT_OTHER;
                }
            }
            7 if name.eq_ignore_ascii_case(b"upgrade") => upgrade_hdr = true,
            10 if name.eq_ignore_ascii_case(b"connection") => {
                if has_token(value, b"close") {
                    bits |= B_CLOSE;
                }
                if has_token(value, b"keep-alive") {
                    bits |= B_KEEPALIVE;
                }
                if has_token(value, b"upgrade") {
                    conn_upgrade = true;
                }
            }
            14 if name.eq_ignore_ascii_case(b"content-length") => {
                if value.is_empty() || value.len() > 18 || !value.iter().all(|c| c.is_ascii_digit()) {
                    return Parsed::Error("HPE_INVALID_CONTENT_LENGTH");
                }
                let n: u64 = value.iter().fold(0u64, |a, &c| a * 10 + (c - b'0') as u64);
                if content_length.is_some_and(|c| c != n) {
                    return Parsed::Error("HPE_UNEXPECTED_CONTENT_LENGTH");
                }
                content_length = Some(n);
            }
            17 if name.eq_ignore_ascii_case(b"transfer-encoding") => {
                te = true;
                let last = value.rsplit(|&c| c == b',').next().map(trim).unwrap_or(&[]);
                chunked = last.eq_ignore_ascii_case(b"chunked");
            }
            _ => {}
        }
        fields.push((Span { at: i as u32, len: (n_end - i) as u32 }, Span { at: vs as u32, len: (vt - vs) as u32 }));
        i = ve + 2;
        if i >= MAX_HEAD {
            return Parsed::Error("HPE_HEADER_OVERFLOW");
        }
    }
    if te && content_length.is_some() {
        return Parsed::Error("HPE_UNEXPECTED_CONTENT_LENGTH");
    }
    if te && !chunked {
        return Parsed::Error("HPE_INVALID_TRANSFER_ENCODING");
    }
    let connect = METHODS[mid as usize] == "CONNECT";
    if connect {
        bits |= B_CONNECT | B_UPGRADE;
    } else if upgrade_hdr && conn_upgrade {
        bits |= B_UPGRADE;
    }
    if !connect && (chunked || content_length.is_some_and(|n| n > 0)) {
        bits |= B_BODY;
    }
    Parsed::Done(Head {
        used: i,
        method: Span { at: 0, len: m_end as u32 },
        method_id: mid,
        target: Span { at: t_start as u32, len: (t_end - t_start) as u32 },
        bits,
        content_length: if chunked { None } else { content_length },
        chunked,
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Chunk {
    Size,
    Ext,
    SizeLf,
    Data,
    DataCr,
    DataLf,
    Trailer,
    TrailerLf,
    TrailerLine,
    TrailerLineLf,
    Done,
}

pub struct Chunked {
    pub state: Chunk,
    pub size: u64,
    pub digits: u32,
    pub ext: usize,
}

impl Default for Chunked {
    fn default() -> Self {
        Chunked { state: Chunk::Size, size: 0, digits: 0, ext: 0 }
    }
}

pub enum Step {
    Data(usize, usize),
    Need,
    Done(usize),
    Error(&'static str),
}

impl Chunked {
    pub fn step(&mut self, b: &[u8], mut i: usize) -> Step {
        while i < b.len() {
            let c = b[i];
            match self.state {
                Chunk::Size => {
                    if let Some(d) = (c as char).to_digit(16) {
                        if self.digits >= 16 {
                            return Step::Error("HPE_INVALID_CHUNK_SIZE");
                        }
                        self.size = self.size * 16 + d as u64;
                        self.digits += 1;
                        i += 1;
                    } else if self.digits == 0 {
                        return Step::Error("HPE_INVALID_CHUNK_SIZE");
                    } else if c == b';' || c == b' ' || c == b'\t' {
                        self.state = Chunk::Ext;
                        self.ext = 0;
                        i += 1;
                    } else if c == b'\r' {
                        self.state = Chunk::SizeLf;
                        i += 1;
                    } else {
                        return Step::Error("HPE_INVALID_CHUNK_SIZE");
                    }
                }
                Chunk::Ext => {
                    if c == b'\r' {
                        self.state = Chunk::SizeLf;
                    } else if c == b'\n' || (c < 0x20 && c != b'\t') || c == 0x7f {
                        return Step::Error("HPE_INVALID_CHUNK_SIZE");
                    } else {
                        self.ext += 1;
                        if self.ext > 16 * 1024 {
                            return Step::Error("HPE_CHUNK_EXTENSIONS_OVERFLOW");
                        }
                    }
                    i += 1;
                }
                Chunk::SizeLf => {
                    if c != b'\n' {
                        return Step::Error("HPE_LF_EXPECTED");
                    }
                    i += 1;
                    self.digits = 0;
                    self.state = if self.size == 0 { Chunk::Trailer } else { Chunk::Data };
                }
                Chunk::Data => {
                    let n = ((b.len() - i) as u64).min(self.size) as usize;
                    self.size -= n as u64;
                    if self.size == 0 {
                        self.state = Chunk::DataCr;
                    }
                    return Step::Data(i, i + n);
                }
                Chunk::DataCr => {
                    if c != b'\r' {
                        return Step::Error("HPE_CR_EXPECTED");
                    }
                    self.state = Chunk::DataLf;
                    i += 1;
                }
                Chunk::DataLf => {
                    if c != b'\n' {
                        return Step::Error("HPE_LF_EXPECTED");
                    }
                    self.state = Chunk::Size;
                    self.size = 0;
                    i += 1;
                }
                Chunk::Trailer => {
                    if c == b'\r' {
                        self.state = Chunk::TrailerLf;
                    } else {
                        self.state = Chunk::TrailerLine;
                    }
                    i += 1;
                }
                Chunk::TrailerLf => {
                    if c != b'\n' {
                        return Step::Error("HPE_LF_EXPECTED");
                    }
                    self.state = Chunk::Done;
                    return Step::Done(i + 1);
                }
                Chunk::TrailerLine => {
                    if c == b'\r' {
                        self.state = Chunk::TrailerLineLf;
                    } else if c == b'\n' {
                        return Step::Error("HPE_CR_EXPECTED");
                    }
                    i += 1;
                }
                Chunk::TrailerLineLf => {
                    if c != b'\n' {
                        return Step::Error("HPE_LF_EXPECTED");
                    }
                    self.state = Chunk::Trailer;
                    i += 1;
                }
                Chunk::Done => return Step::Done(i),
            }
        }
        Step::Need
    }
}

pub fn status_text(code: u32) -> Option<&'static str> {
    Some(match code {
        100 => "Continue",
        101 => "Switching Protocols",
        102 => "Processing",
        103 => "Early Hints",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        203 => "Non-Authoritative Information",
        204 => "No Content",
        205 => "Reset Content",
        206 => "Partial Content",
        207 => "Multi-Status",
        208 => "Already Reported",
        226 => "IM Used",
        300 => "Multiple Choices",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        305 => "Use Proxy",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        406 => "Not Acceptable",
        407 => "Proxy Authentication Required",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        411 => "Length Required",
        412 => "Precondition Failed",
        413 => "Payload Too Large",
        414 => "URI Too Long",
        415 => "Unsupported Media Type",
        416 => "Range Not Satisfiable",
        417 => "Expectation Failed",
        418 => "I'm a Teapot",
        421 => "Misdirected Request",
        422 => "Unprocessable Entity",
        423 => "Locked",
        424 => "Failed Dependency",
        425 => "Too Early",
        426 => "Upgrade Required",
        428 => "Precondition Required",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        451 => "Unavailable For Legal Reasons",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        505 => "HTTP Version Not Supported",
        506 => "Variant Also Negotiates",
        507 => "Insufficient Storage",
        508 => "Loop Detected",
        509 => "Bandwidth Limit Exceeded",
        510 => "Not Extended",
        511 => "Network Authentication Required",
        _ => return None,
    })
}

pub struct DateCache {
    sec: u64,
    line: [u8; 37],
}

impl Default for DateCache {
    fn default() -> Self {
        DateCache { sec: u64::MAX, line: [0; 37] }
    }
}

impl DateCache {
    pub fn line(&mut self) -> &[u8] {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        if now != self.sec {
            self.sec = now;
            self.render(now);
        }
        &self.line
    }

    fn render(&mut self, t: u64) {
        const DAYS: [&[u8; 3]; 7] = [b"Thu", b"Fri", b"Sat", b"Sun", b"Mon", b"Tue", b"Wed"];
        const MONTHS: [&[u8; 3]; 12] = [b"Jan", b"Feb", b"Mar", b"Apr", b"May", b"Jun", b"Jul", b"Aug", b"Sep", b"Oct", b"Nov", b"Dec"];
        let days = t / 86400;
        let secs = t % 86400;
        let wd = DAYS[(days % 7) as usize];
        let z = days as i64 + 719468;
        let era = z.div_euclid(146097);
        let doe = z - era * 146097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = if m <= 2 { y + 1 } else { y };
        let l = &mut self.line;
        l[..6].copy_from_slice(b"Date: ");
        l[6..9].copy_from_slice(wd);
        l[9..11].copy_from_slice(b", ");
        l[11] = b'0' + (d / 10) as u8;
        l[12] = b'0' + (d % 10) as u8;
        l[13] = b' ';
        l[14..17].copy_from_slice(MONTHS[(m - 1) as usize]);
        l[17] = b' ';
        let y = y as u32;
        l[18] = b'0' + (y / 1000 % 10) as u8;
        l[19] = b'0' + (y / 100 % 10) as u8;
        l[20] = b'0' + (y / 10 % 10) as u8;
        l[21] = b'0' + (y % 10) as u8;
        l[22] = b' ';
        let (hh, mm, ss) = (secs / 3600, secs / 60 % 60, secs % 60);
        l[23] = b'0' + (hh / 10) as u8;
        l[24] = b'0' + (hh % 10) as u8;
        l[25] = b':';
        l[26] = b'0' + (mm / 10) as u8;
        l[27] = b'0' + (mm % 10) as u8;
        l[28] = b':';
        l[29] = b'0' + (ss / 10) as u8;
        l[30] = b'0' + (ss % 10) as u8;
        l[31..35].copy_from_slice(b" GMT");
        l[35..37].copy_from_slice(b"\r\n");
    }
}

use crate::property::{PropKey, ALL};
use crate::string::JsStr;
use crate::value::{JsResult, Value, View};
use crate::vm::Vm;

const CAP_INLINE: usize = 232;

pub struct Captured {
    len: usize,
    inl: [u8; CAP_INLINE],
    heap: Vec<u8>,
}

impl Default for Captured {
    fn default() -> Self {
        Captured { len: 0, inl: [0; CAP_INLINE], heap: Vec::new() }
    }
}

crate::host_leaf!(Captured);

pub fn with_captured<R>(v: &Value, f: impl FnOnce(&mut Captured) -> R) -> Option<R> {
    let View::Obj(o) = v.view() else {
        return None;
    };
    let mut d = o.borrow_mut();
    match &mut d.class {
        crate::object::Class::Host(h) => h.downcast_mut::<Captured>().map(f),
        _ => None,
    }
}

impl Captured {
    pub fn new(buf: &[u8], fields: &[(Span, Span)]) -> Captured {
        let total: usize = fields.iter().map(|(n, v)| 4 + n.len as usize + v.len as usize).sum();
        let mut c = Captured { len: total, inl: [0; CAP_INLINE], heap: Vec::new() };
        if total <= CAP_INLINE {
            let mut i = 0;
            for (n, v) in fields {
                let (a, b) = (n.of(buf), v.of(buf));
                c.inl[i..i + 2].copy_from_slice(&(n.len as u16).to_le_bytes());
                c.inl[i + 2..i + 4].copy_from_slice(&(v.len as u16).to_le_bytes());
                i += 4;
                c.inl[i..i + a.len()].copy_from_slice(a);
                i += a.len();
                c.inl[i..i + b.len()].copy_from_slice(b);
                i += b.len();
            }
            return c;
        }
        let data = &mut c.heap;
        data.reserve_exact(total);
        for (n, v) in fields {
            data.extend_from_slice(&(n.len as u16).to_le_bytes());
            data.extend_from_slice(&(v.len as u16).to_le_bytes());
            data.extend_from_slice(n.of(buf));
            data.extend_from_slice(v.of(buf));
        }
        c
    }

    fn data(&self) -> &[u8] {
        if self.len <= CAP_INLINE {
            &self.inl[..self.len]
        } else {
            &self.heap
        }
    }

    fn each(&self, mut f: impl FnMut(&[u8], &[u8])) {
        let d = self.data();
        let mut i = 0;
        while i + 4 <= d.len() {
            let nl = u16::from_le_bytes([d[i], d[i + 1]]) as usize;
            let vl = u16::from_le_bytes([d[i + 2], d[i + 3]]) as usize;
            let n = &d[i + 4..i + 4 + nl];
            let v = &d[i + 4 + nl..i + 4 + nl + vl];
            f(n, v);
            i += 4 + nl + vl;
        }
    }
}

const K_JOIN: u8 = 0;
const K_FIRST: u8 = 1;
const K_COOKIE_SET: u8 = 2;
const K_COOKIE: u8 = 3;
const K_SKIP: u8 = 4;

const KEEP_FIRST: [&str; 18] = [
    "age", "authorization", "content-length", "content-type", "etag", "expires", "from", "host", "if-modified-since", "if-unmodified-since", "last-modified", "location", "max-forwards", "proxy-authorization", "referer", "retry-after", "server", "user-agent",
];

struct NameEntry {
    raw: Box<[u8]>,
    raw_s: JsStr,
    lower: JsStr,
    kind: u8,
    last: Vec<u8>,
    last_s: Option<JsStr>,
}

#[derive(Default)]
pub struct Names {
    names: Vec<NameEntry>,
    methods: Vec<Option<JsStr>>,
}

fn widen(b: &[u8]) -> Vec<u16> {
    b.iter().map(|&c| c as u16).collect()
}

impl Names {
    pub fn trace(&self, t: &mut dyn crate::gc::trace::Tracer) {
        use crate::gc::trace::Trace;
        for e in &self.names {
            e.raw_s.trace(t);
            e.lower.trace(t);
            e.last_s.trace(t);
        }
        self.methods.trace(t);
    }

    fn find(&mut self, raw: &[u8]) -> usize {
        if let Some(i) = self.names.iter().position(|e| &*e.raw == raw) {
            return i;
        }
        let lower: Vec<u8> = raw.to_ascii_lowercase();
        let lower_s = JsStr::intern(&widen(&lower));
        let raw_s = if lower == raw { lower_s.clone() } else { JsStr::intern(&widen(raw)) };
        let ls = std::str::from_utf8(&lower).unwrap_or("");
        let kind = if ls == "set-cookie" {
            K_COOKIE_SET
        } else if ls == "cookie" {
            K_COOKIE
        } else if ls == "__proto__" {
            K_SKIP
        } else if KEEP_FIRST.contains(&ls) {
            K_FIRST
        } else {
            K_JOIN
        };
        let e = NameEntry { raw: raw.into(), raw_s, lower: lower_s, kind, last: Vec::new(), last_s: None };
        if self.names.len() >= 128 {
            self.names.truncate(64);
        }
        self.names.push(e);
        self.names.len() - 1
    }

    fn value(&mut self, i: usize, v: &[u8]) -> JsStr {
        let e = &mut self.names[i];
        if let Some(s) = &e.last_s {
            if e.last == v {
                return s.clone();
            }
        }
        let s = JsStr::from_latin1(v);
        if v.len() <= 256 {
            e.last.clear();
            e.last.extend_from_slice(v);
            e.last_s = Some(s.clone());
        }
        s
    }

    pub fn method(&mut self, id: u8, bytes: &[u8]) -> JsStr {
        let i = id as usize;
        if self.methods.len() <= i {
            self.methods.resize(i + 1, None);
        }
        if let Some(s) = &self.methods[i] {
            return s.clone();
        }
        let s = JsStr::intern(&widen(bytes));
        self.methods[i] = Some(s.clone());
        s
    }
}

impl Vm {
    pub fn http_headers(&mut self, c: &Captured) -> JsResult<Value> {
        let o = self.new_object();
        let mut names = std::mem::take(&mut self.host.http_names);
        let mut sets: Vec<(PropKey, Vec<Value>)> = Vec::new();
        c.each(|n, v| {
            let i = names.find(n);
            let kind = names.names[i].kind;
            if kind == K_SKIP {
                return;
            }
            let key = PropKey::from_jsstr(names.names[i].lower.clone());
            let val = names.value(i, v);
            if kind == K_COOKIE_SET {
                match sets.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, l)) => l.push(Value::Str(val)),
                    None => {
                        o.set_raw(key.clone(), Value::Undefined, ALL);
                        sets.push((key, vec![Value::Str(val)]));
                    }
                }
                return;
            }
            let cur = o.get_own(&key).and_then(|p| p.val().cloned());
            match cur {
                None => o.set_raw(key, Value::Str(val), ALL),
                Some(_) if kind == K_FIRST => {}
                Some(cur) => {
                    let sep: [u16; 2] = if kind == K_COOKIE { [b';' as u16, b' ' as u16] } else { [b',' as u16, b' ' as u16] };
                    let joined = match cur.view() {
                        View::Str(s) => {
                            let mut u = s.units().to_vec();
                            u.extend_from_slice(&sep);
                            u.extend_from_slice(&val.units());
                            JsStr::new(u)
                        }
                        _ => val,
                    };
                    o.set_raw(key, Value::Str(joined), ALL);
                }
            }
        });
        self.host.http_names = names;
        for (k, l) in sets {
            let a = self.new_array(l);
            o.set_raw(k, Value::Obj(a), ALL);
        }
        Ok(Value::Obj(o))
    }

    pub fn http_raw_headers(&mut self, c: &Captured) -> Value {
        let mut names = std::mem::take(&mut self.host.http_names);
        let mut out = Vec::new();
        c.each(|n, v| {
            let i = names.find(n);
            out.push(Value::Str(names.names[i].raw_s.clone()));
            out.push(Value::Str(names.value(i, v)));
        });
        self.host.http_names = names;
        Value::Obj(self.new_array(out))
    }

    pub fn http_method(&mut self, id: u8, bytes: &[u8]) -> Value {
        Value::Str(self.host.http_names.method(id, bytes))
    }
}
