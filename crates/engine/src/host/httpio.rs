use super::http::{parse_head, skip_blank, Captured, Chunked, Parsed, Span, Step, B_BODY, B_UPGRADE};
use crate::object::{Class, Obj};
use crate::value::{JsResult, Value, View};
use crate::vm::Vm;

pub const EV_HEAD: u32 = 16;
pub const EV_BODY: u32 = 32;
pub const EV_END: u32 = 64;
pub const EV_ERROR: u32 = 128;
pub const EV_UPGRADE: u32 = 256;

pub enum Body {
    None,
    Length(u64),
    Chunked(Chunked),
}

pub struct HttpState {
    pub pending: Vec<u8>,
    pub body: Body,
    pub failed: bool,
    pub drop_rest: bool,
    pub fields: Vec<(Span, Span)>,
}

impl Default for HttpState {
    fn default() -> Self {
        HttpState { pending: Vec::new(), body: Body::None, failed: false, drop_rest: false, fields: Vec::new() }
    }
}

pub enum Fed {
    Consumed(usize),
    Gone,
    Upgraded,
}

impl Vm {
    fn http_emit(&mut self, cb: &Value, this: &Value, ctx: &Value, args: &[Value]) -> JsResult<Value> {
        let prev = std::mem::replace(&mut self.async_ctx, ctx.clone());
        let r = self.call(cb, this, args);
        self.async_ctx = prev;
        r
    }

    fn http_buf(&mut self, b: &[u8]) -> Value {
        crate::builtins::stdnative::buffer::new_buffer(self, b.to_vec())
    }

    pub(super) fn http_feed(&mut self, st: &mut HttpState, cb: &Value, this: &Value, ctx: &Value, input: &[u8], still: &mut dyn FnMut(&Vm) -> Option<bool>) -> JsResult<Fed> {
        let mut pos = 0;
        if st.failed {
            return Ok(Fed::Consumed(input.len()));
        }
        loop {
            match still(self) {
                None => return Ok(Fed::Gone),
                Some(false) => return Ok(Fed::Consumed(pos)),
                Some(true) => {}
            }
            match &mut st.body {
                Body::Length(rem) => {
                    if pos == input.len() {
                        return Ok(Fed::Consumed(pos));
                    }
                    let k = ((input.len() - pos) as u64).min(*rem) as usize;
                    *rem -= k as u64;
                    let last = *rem == 0;
                    if last {
                        st.body = Body::None;
                    }
                    let b = self.http_buf(&input[pos..pos + k]);
                    pos += k;
                    let ev = if last { EV_BODY | EV_END } else { EV_BODY };
                    self.http_emit(cb, this, ctx, &[Value::Num(ev as f64), b])?;
                    if last && st.drop_rest {
                        st.drop_rest = false;
                        return Ok(Fed::Consumed(input.len()));
                    }
                }
                Body::Chunked(c) => {
                    if pos == input.len() {
                        return Ok(Fed::Consumed(pos));
                    }
                    match c.step(input, pos) {
                        Step::Data(a, e) => {
                            pos = e;
                            if e > a {
                                let b = self.http_buf(&input[a..e]);
                                self.http_emit(cb, this, ctx, &[Value::Num(EV_BODY as f64), b])?;
                            }
                        }
                        Step::Need => return Ok(Fed::Consumed(input.len())),
                        Step::Done(p) => {
                            pos = p;
                            st.body = Body::None;
                            self.http_emit(cb, this, ctx, &[Value::Num(EV_END as f64)])?;
                            if st.drop_rest {
                                st.drop_rest = false;
                                return Ok(Fed::Consumed(input.len()));
                            }
                        }
                        Step::Error(code) => {
                            st.failed = true;
                            st.body = Body::None;
                            st.drop_rest = false;
                            self.http_emit(cb, this, ctx, &[Value::Num(EV_ERROR as f64), Value::str(code)])?;
                            return Ok(Fed::Consumed(input.len()));
                        }
                    }
                }
                Body::None => {
                    pos += skip_blank(&input[pos..]);
                    if pos == input.len() {
                        return Ok(Fed::Consumed(pos));
                    }
                    let head = &input[pos..];
                    let h = match parse_head(head, &mut st.fields) {
                        Parsed::Partial => return Ok(Fed::Consumed(pos)),
                        Parsed::Error(code) => {
                            st.failed = true;
                            self.http_emit(cb, this, ctx, &[Value::Num(EV_ERROR as f64), Value::str(code)])?;
                            return Ok(Fed::Consumed(input.len()));
                        }
                        Parsed::Done(h) => h,
                    };
                    let method = self.http_method(h.method_id, h.method.of(head));
                    let url = Value::Str(crate::string::JsStr::from_latin1(h.target.of(head)));
                    let cap = Obj::new(None, Class::Host(Box::new(Captured::new(head, &st.fields))));
                    let bits = h.bits;
                    pos += h.used;
                    if bits & B_UPGRADE != 0 {
                        let rest = self.http_buf(&input[pos..]);
                        let r = self.http_emit(cb, this, ctx, &[Value::Num(EV_UPGRADE as f64), method, url, Value::Num(bits as f64), Value::Obj(cap), rest])?;
                        if !matches!(r.view(), View::Bool(true)) {
                            return Ok(Fed::Upgraded);
                        }
                        if bits & B_BODY == 0 {
                            return Ok(Fed::Consumed(input.len()));
                        }
                        st.body = if h.chunked { Body::Chunked(Chunked::default()) } else { Body::Length(h.content_length.unwrap_or(0)) };
                        st.drop_rest = true;
                        continue;
                    }
                    if bits & B_BODY != 0 {
                        st.body = if h.chunked { Body::Chunked(Chunked::default()) } else { Body::Length(h.content_length.unwrap_or(0)) };
                    }
                    self.http_emit(cb, this, ctx, &[Value::Num(EV_HEAD as f64), method, url, Value::Num(bits as f64), Value::Obj(cap)])?;
                }
            }
        }
    }
}

pub const F_DATE: u32 = 1;
pub const F_KA: u32 = 2;
pub const F_CLOSE: u32 = 4;
pub const F_CL: u32 = 8;
pub const F_TE: u32 = 16;
pub const F_FRAME: u32 = 32;
pub const F_NOBODY: u32 = 64;
pub const F_LAST: u32 = 128;

const CORK_COPY: usize = 16 * 1024;

fn latin1_into(units: &[u16], out: &mut Vec<u8>) {
    out.extend(units.iter().map(|&u| u as u8));
}

fn push_num(out: &mut Vec<u8>, n: u64) {
    let mut tmp = [0u8; 20];
    let mut i = tmp.len();
    let mut v = n;
    loop {
        i -= 1;
        tmp[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    out.extend_from_slice(&tmp[i..]);
}

fn push_hex(out: &mut Vec<u8>, n: usize) {
    out.extend_from_slice(format!("{n:x}\r\n").as_bytes());
}

impl Vm {
    fn http_str_into(&mut self, v: &Value, out: &mut Vec<u8>) -> JsResult<()> {
        match v.view() {
            View::Str(s) => latin1_into(&s.units(), out),
            _ => {
                let s = self.to_string(v)?;
                latin1_into(&s.units(), out);
            }
        }
        Ok(())
    }

    fn http_lines_into(&mut self, lines: &Value, out: &mut Vec<u8>) -> JsResult<()> {
        match lines.view() {
            View::Undefined | View::Null => Ok(()),
            View::Str(s) => {
                latin1_into(&s.units(), out);
                Ok(())
            }
            _ => {
                let Some(o) = lines.as_object() else {
                    return Ok(());
                };
                let len = self.get_str(&o, "length")?;
                let n = self.to_number(&len)? as u32;
                let mut i = 0;
                while i + 1 < n {
                    let k = self.get(&o, &crate::property::PropKey::Index(i))?;
                    let v = self.get(&o, &crate::property::PropKey::Index(i + 1))?;
                    self.http_str_into(&k, out)?;
                    out.extend_from_slice(b": ");
                    self.http_str_into(&v, out)?;
                    out.extend_from_slice(b"\r\n");
                    i += 2;
                }
                Ok(())
            }
        }
    }

    fn http_render(&mut self, args: &[Value], out: &mut Vec<u8>, enc: &mut Vec<u8>) -> JsResult<(u32, Value)> {
        let a = |i: usize| args.get(i).cloned().unwrap_or(Value::Undefined);
        let code = self.to_number(&a(1))? as u32;
        let msg = a(2);
        let flags = self.to_number(&a(5))? as u32;
        let ka = match a(6).view() {
            View::Num(n) => n,
            _ => 5.0,
        };
        out.extend_from_slice(b"HTTP/1.1 ");
        push_num(out, code as u64);
        out.push(b' ');
        match msg.view() {
            View::Str(s) if !s.units().is_empty() => latin1_into(&s.units(), out),
            View::Undefined | View::Null | View::Str(_) => out.extend_from_slice(super::http::status_text(code).unwrap_or("unknown").as_bytes()),
            _ => self.http_str_into(&msg, out)?,
        }
        out.extend_from_slice(b"\r\n");
        self.http_lines_into(&a(3), out)?;
        if flags & F_DATE != 0 {
            out.extend_from_slice(self.host.io.date.line());
        }
        if flags & F_KA != 0 {
            out.extend_from_slice(b"Connection: keep-alive\r\n");
            if ka >= 0.0 {
                out.extend_from_slice(b"Keep-Alive: timeout=");
                push_num(out, ka as u64);
                out.extend_from_slice(b"\r\n");
            }
        } else if flags & F_CLOSE != 0 {
            out.extend_from_slice(b"Connection: close\r\n");
        }
        let body = a(4);
        match body.view() {
            View::Undefined | View::Null => {}
            View::Str(s) => crate::builtins::stdnative::codec::utf8_encode_into(&s.units(), enc),
            _ => {
                if crate::builtins::stdnative::bytes_of(&body).is_none() {
                    return self.type_error("expected a string or Uint8Array body");
                }
            }
        }
        let blen = match body.view() {
            View::Str(_) => enc.len(),
            _ => crate::builtins::stdnative::bytes_of(&body).map(|b| b.len()).unwrap_or(0),
        };
        if flags & F_CL != 0 {
            out.extend_from_slice(b"Content-Length: ");
            push_num(out, blen as u64);
            out.extend_from_slice(b"\r\n");
        }
        if flags & F_TE != 0 {
            out.extend_from_slice(b"Transfer-Encoding: chunked\r\n");
        }
        out.extend_from_slice(b"\r\n");
        if flags & F_NOBODY == 0 && blen > 0 && flags & (F_TE | F_FRAME) != 0 {
            push_hex(out, blen);
        }
        Ok((flags, body))
    }

    pub fn http_end(&mut self, args: &[Value]) -> JsResult<Value> {
        let key = match args.first().map(|v| v.view()) {
            Some(View::Num(n)) if n >= 0.0 => Some(n as u32),
            _ => None,
        };
        let mut out = std::mem::take(&mut self.host.io.cork);
        out.clear();
        let mut enc = std::mem::take(&mut self.host.io.wbuf);
        enc.clear();
        let r = self.http_render(args, &mut out, &mut enc);
        let (flags, body) = match r {
            Ok(x) => x,
            Err(e) => {
                self.host.io.cork = out;
                self.host.io.wbuf = enc;
                return Err(e);
            }
        };
        let body_bytes: &[u8] = match body.view() {
            View::Str(_) => &enc,
            _ => crate::builtins::stdnative::bytes_of(&body).map(|b| unsafe { std::slice::from_raw_parts(b.as_ptr(), b.len()) }).unwrap_or(&[]),
        };
        let send_body = flags & F_NOBODY == 0;
        let framed = send_body && flags & (F_TE | F_FRAME) != 0;
        let mut after: Vec<u8> = Vec::new();
        if framed {
            if !body_bytes.is_empty() {
                after.extend_from_slice(b"\r\n");
            }
            if flags & F_LAST != 0 {
                after.extend_from_slice(b"0\r\n\r\n");
            }
        }
        let big = send_body && body_bytes.len() > CORK_COPY;
        let tail: &[u8] = if big { body_bytes } else { &[] };
        if send_body && !big {
            out.extend_from_slice(body_bytes);
        }
        if !big {
            out.extend_from_slice(&after);
            after.clear();
        }
        let r = match key {
            None => {
                let mut all = Vec::with_capacity(out.len() + tail.len() + after.len());
                all.extend_from_slice(&out);
                all.extend_from_slice(tail);
                all.extend_from_slice(&after);
                Ok(crate::builtins::stdnative::buffer::new_buffer(self, all))
            }
            Some(key) => self.http_send(key, &out, tail, &after),
        };
        if out.capacity() > 256 * 1024 {
            out = Vec::new();
        }
        if enc.capacity() > 256 * 1024 {
            enc = Vec::new();
        }
        self.host.io.cork = out;
        self.host.io.wbuf = enc;
        r
    }

    fn http_send(&mut self, key: u32, head: &[u8], tail: &[u8], after: &[u8]) -> JsResult<Value> {
        let Some(conn) = self.host.io.stream_of(key) else {
            return Err(self.fault_value(super::net::bad_fd("write")));
        };
        let total = head.len() + tail.len() + after.len();
        let sent = match self.host.io.route(key, total) {
            super::reactor::Route::Queued => {
                let o = self.host.io.outbox(key);
                o.reserve(total);
                o.extend_from_slice(head);
                o.extend_from_slice(tail);
                o.extend_from_slice(after);
                return Ok(Value::Num(total as f64));
            }
            super::reactor::Route::Blocked => 0,
            super::reactor::Route::Direct => self.http_sendv(&conn, head, tail, after)?,
        };
        if sent >= total {
            return Ok(Value::Num(total as f64));
        }
        let mut rest = Vec::with_capacity(total - sent);
        let mut skip = sent;
        for p in [head, tail, after] {
            if skip >= p.len() {
                skip -= p.len();
                continue;
            }
            rest.extend_from_slice(&p[skip..]);
            skip = 0;
        }
        let b = crate::builtins::stdnative::buffer::new_buffer(self, rest);
        Ok(Value::Obj(self.new_array(vec![Value::Num(sent as f64), b])))
    }

    fn http_sendv(&mut self, conn: &super::net::Conn, head: &[u8], tail: &[u8], after: &[u8]) -> JsResult<usize> {
        let parts = [std::io::IoSlice::new(head), std::io::IoSlice::new(tail), std::io::IoSlice::new(after)];
        let used = if tail.is_empty() && after.is_empty() { 1 } else { 3 };
        match conn.send_vec_nb(&parts[..used]) {
            Ok(n) => Ok(n),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(0),
            Err(e) => Err(self.fault_value(super::net::net_fault(&e, "write"))),
        }
    }
}
