use super::ops::io_fault;
use super::{Data, Fault, OpResult};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub trait TlsSession: Send {
    fn tls_read(&mut self, buf: &mut [u8]) -> std::io::Result<usize>;
    fn tls_write(&mut self, data: &[u8]) -> std::io::Result<()>;
    fn tls_feed(&mut self, data: &[u8]) -> std::io::Result<()>;
    fn tls_wants_write(&self) -> bool;
    fn tls_flush(&mut self, sock: &mut &TcpStream) -> std::io::Result<usize>;
    fn tls_close(&mut self);
}

type Session = Box<dyn TlsSession>;

pub struct Conn {
    sock: TcpStream,
    tls: Option<Mutex<Session>>,
    nb: AtomicBool,
    draining: AtomicBool,
}

impl Conn {
    fn plain(sock: TcpStream) -> Conn {
        Conn { sock, tls: None, nb: AtomicBool::new(false), draining: AtomicBool::new(false) }
    }

    fn secure(sock: TcpStream, tls: Session) -> Conn {
        Conn { sock, tls: Some(Mutex::new(tls)), nb: AtomicBool::new(false), draining: AtomicBool::new(false) }
    }

    fn ensure_nb(&self) {
        if !self.nb.load(Ordering::Relaxed) {
            let _ = self.sock.set_nonblocking(true);
            self.nb.store(true, Ordering::Relaxed);
        }
    }

    pub fn recv_nb(&self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.ensure_nb();
        loop {
            match (&self.sock).read(buf) {
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                r => return r,
            }
        }
    }

    pub fn send_vec_nb(&self, parts: &[std::io::IoSlice<'_>]) -> std::io::Result<usize> {
        self.ensure_nb();
        loop {
            match (&self.sock).write_vectored(parts) {
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                r => return r,
            }
        }
    }

    pub fn drain_close(self: &Arc<Self>, out: Vec<u8>) {
        self.draining.store(true, Ordering::SeqCst);
        let c = self.clone();
        let _ = std::thread::Builder::new().name("sock-drain".into()).spawn(move || {
            let _ = c.sock.set_nonblocking(false);
            let _ = c.sock.set_write_timeout(Some(Duration::from_secs(30)));
            let _ = (&c.sock).write_all(&out);
            let _ = c.sock.shutdown(Shutdown::Both);
        });
    }

    pub fn send_nb(&self, data: &[u8]) -> std::io::Result<usize> {
        self.ensure_nb();
        loop {
            match (&self.sock).write(data) {
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                r => return r,
            }
        }
    }

    fn read(&self, buf: &mut [u8]) -> std::io::Result<usize> {
        let Some(m) = &self.tls else {
            return (&self.sock).read(buf);
        };
        loop {
            {
                let mut t = m.lock().unwrap_or_else(|e| e.into_inner());
                match t.tls_read(buf) {
                    Ok(n) => return Ok(n),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(0),
                    Err(e) => return Err(e),
                }
            }
            let mut tmp = [0u8; 16384];
            let n = (&self.sock).read(&mut tmp)?;
            if n == 0 {
                return Ok(0);
            }
            let mut t = m.lock().unwrap_or_else(|e| e.into_inner());
            t.tls_feed(&tmp[..n])?;
            while t.tls_wants_write() {
                t.tls_flush(&mut &self.sock)?;
            }
        }
    }

    fn write_all(&self, data: &[u8]) -> std::io::Result<()> {
        let Some(m) = &self.tls else {
            if !self.nb.load(Ordering::Relaxed) {
                return (&self.sock).write_all(data);
            }
            let mut off = 0;
            while off < data.len() {
                match (&self.sock).write(&data[off..]) {
                    Ok(n) => off += n,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_micros(200)),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(e) => return Err(e),
                }
            }
            return Ok(());
        };
        let mut t = m.lock().unwrap_or_else(|e| e.into_inner());
        t.tls_write(data)?;
        while t.tls_wants_write() {
            t.tls_flush(&mut &self.sock)?;
        }
        Ok(())
    }

    fn shutdown_write(&self) {
        if let Some(m) = &self.tls {
            let mut t = m.lock().unwrap_or_else(|e| e.into_inner());
            t.tls_close();
            while t.tls_wants_write() {
                if t.tls_flush(&mut &self.sock).is_err() {
                    break;
                }
            }
        }
        let _ = self.sock.shutdown(Shutdown::Write);
    }

    fn close(&self) {
        if self.draining.load(Ordering::SeqCst) {
            return;
        }
        if let Some(m) = &self.tls {
            let mut t = m.lock().unwrap_or_else(|e| e.into_inner());
            t.tls_close();
            let _ = t.tls_flush(&mut &self.sock);
        }
        let _ = self.sock.shutdown(Shutdown::Both);
    }
}

enum Handle {
    Stream(Arc<Conn>),
    Listener(Arc<Listener>),
    Udp(Arc<UdpSocket>),
}

pub struct Listener {
    inner: TcpListener,
    addr: SocketAddr,
    closed: AtomicBool,
    nb: AtomicBool,
}

pub enum Source {
    Stream(Arc<Conn>),
    Listener(Arc<Listener>),
    Udp(Arc<UdpSocket>),
}

impl Source {
    pub fn add_level(&self, p: &polling::Poller, ev: polling::Event) -> std::io::Result<()> {
        let m = polling::PollMode::Level;
        unsafe {
            match self {
                Source::Stream(c) => p.add_with_mode(&c.sock, ev, m),
                Source::Listener(l) => p.add_with_mode(&l.inner, ev, m),
                Source::Udp(u) => p.add_with_mode(&**u, ev, m),
            }
        }
    }

    pub fn modify_level(&self, p: &polling::Poller, ev: polling::Event) -> std::io::Result<()> {
        let m = polling::PollMode::Level;
        match self {
            Source::Stream(c) => p.modify_with_mode(&c.sock, ev, m),
            Source::Listener(l) => p.modify_with_mode(&l.inner, ev, m),
            Source::Udp(u) => p.modify_with_mode(&**u, ev, m),
        }
    }

    pub fn delete(&self, p: &polling::Poller) -> std::io::Result<()> {
        match self {
            Source::Stream(c) => p.delete(&c.sock),
            Source::Listener(l) => p.delete(&l.inner),
            Source::Udp(u) => p.delete(&**u),
        }
    }
}

static HANDLES: Mutex<Option<HashMap<u32, Handle>>> = Mutex::new(None);
static NEXT: AtomicU32 = AtomicU32::new(1);

fn table<R>(f: impl FnOnce(&mut HashMap<u32, Handle>) -> R) -> R {
    let mut g = HANDLES.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(HashMap::new))
}

fn insert(h: Handle) -> u32 {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    table(|t| t.insert(id, h));
    id
}

fn arg(a: &[Data], i: usize) -> &Data {
    a.get(i).unwrap_or(&Data::Undef)
}

pub fn net_fault(e: &std::io::Error, syscall: &str) -> Fault {
    let mut f = io_fault(e, syscall, None);
    if f.code == "EIO" {
        match e.kind() {
            std::io::ErrorKind::ConnectionAborted => {
                f.code = "ECONNRESET".into();
                f.message = format!("ECONNRESET: connection reset by peer, {syscall}");
                f.errno = -104;
            }
            std::io::ErrorKind::NotConnected => {
                f.code = "EPIPE".into();
                f.message = format!("EPIPE: broken pipe, {syscall}");
                f.errno = -32;
            }
            _ => {}
        }
    }
    f
}

pub fn bad_fd(syscall: &str) -> Fault {
    bad(syscall)
}

fn bad(syscall: &str) -> Fault {
    Fault { kind: 0, code: "EBADF".into(), message: format!("EBADF: bad file descriptor, {syscall}"), syscall: syscall.into(), path: None, errno: -9 }
}

fn stream(id: u32, syscall: &str) -> Result<Arc<Conn>, Fault> {
    table(|t| match t.get(&id) {
        Some(Handle::Stream(s)) => Some(s.clone()),
        _ => None,
    })
    .ok_or_else(|| bad(syscall))
}

fn resolve(host: &str, port: u16) -> Result<Vec<SocketAddr>, Fault> {
    let host = if host.is_empty() { "localhost" } else { host };
    (host, port).to_socket_addrs().map(|i| i.collect()).map_err(|e| {
        let mut f = io_fault(&e, "getaddrinfo", None);
        f.code = "ENOTFOUND".into();
        f.message = format!("getaddrinfo ENOTFOUND {host}");
        f.errno = -3008;
        f
    })
}

fn addr_data(a: SocketAddr) -> Data {
    Data::List(vec![
        Data::Str(a.ip().to_string()),
        Data::Num(a.port() as f64),
        Data::Str(if a.is_ipv4() { "IPv4" } else { "IPv6" }.into()),
    ])
}

pub fn lookup(a: &[Data]) -> OpResult {
    let host = arg(a, 0).str()?;
    let addrs = resolve(host, 0)?;
    Ok(Data::List(addrs.into_iter().map(addr_data).collect()))
}

pub fn connect(a: &[Data]) -> OpResult {
    let host = arg(a, 0).str()?;
    let port = arg(a, 1).num()? as u16;
    let timeout = match arg(a, 2) {
        Data::Num(n) if *n > 0.0 => Some(Duration::from_millis(*n as u64)),
        _ => None,
    };
    let addrs = resolve(host, port)?;
    let mut last = None;
    for addr in addrs {
        let r = match timeout {
            Some(t) => TcpStream::connect_timeout(&addr, t),
            None => TcpStream::connect(addr),
        };
        match r {
            Ok(s) => {
                let _ = s.set_nodelay(true);
                let local = s.local_addr().ok();
                let peer = s.peer_addr().ok();
                let id = insert(Handle::Stream(Arc::new(Conn::plain(s))));
                return Ok(Data::List(vec![
                    Data::Num(id as f64),
                    local.map(addr_data).unwrap_or(Data::Undef),
                    peer.map(addr_data).unwrap_or(Data::Undef),
                ]));
            }
            Err(e) => last = Some(e),
        }
    }
    let e = last.unwrap_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound));
    let mut f = io_fault(&e, "connect", None);
    f.message = format!("connect {} {host}:{port}", f.code);
    Err(f)
}

pub fn listen(a: &[Data]) -> OpResult {
    let host = match arg(a, 0) {
        Data::Str(s) if !s.is_empty() => s.as_str(),
        _ => "0.0.0.0",
    };
    let port = match arg(a, 1) {
        Data::Num(n) => *n as u16,
        _ => 0,
    };
    let addrs = resolve(host, port)?;
    let mut last = None;
    for addr in addrs {
        match TcpListener::bind(addr) {
            Ok(l) => {
                let bound = l.local_addr().unwrap_or(addr);
                let id = insert(Handle::Listener(Arc::new(Listener { inner: l, addr: bound, closed: AtomicBool::new(false), nb: AtomicBool::new(false) })));
                return Ok(Data::List(vec![Data::Num(id as f64), addr_data(bound)]));
            }
            Err(e) => last = Some(e),
        }
    }
    let e = last.unwrap_or_else(|| std::io::Error::from(std::io::ErrorKind::AddrInUse));
    let mut f = io_fault(&e, "listen", None);
    f.message = format!("listen {} {host}:{port}", f.code);
    Err(f)
}

pub fn accept(a: &[Data]) -> OpResult {
    let id = arg(a, 0).num()? as u32;
    let l = table(|t| match t.get(&id) {
        Some(Handle::Listener(l)) => Some(l.clone()),
        _ => None,
    })
    .ok_or_else(|| bad("accept"))?;
    loop {
        let (s, peer) = l.inner.accept().map_err(|e| io_fault(&e, "accept", None))?;
        if l.closed.load(Ordering::SeqCst) {
            return Ok(Data::Undef);
        }
        let _ = s.set_nodelay(true);
        let local = s.local_addr().ok();
        let sid = insert(Handle::Stream(Arc::new(Conn::plain(s))));
        return Ok(Data::List(vec![Data::Num(sid as f64), addr_data(peer), local.map(addr_data).unwrap_or(Data::Undef)]));
    }
}

pub fn read(a: &[Data]) -> OpResult {
    let id = arg(a, 0).num()? as u32;
    let max = match arg(a, 1) {
        Data::Num(n) => (*n as usize).clamp(1, 1 << 20),
        _ => 65536,
    };
    let s = stream(id, "read")?;
    let mut buf = vec![0u8; max];
    let n = s.read(&mut buf).map_err(|e| io_fault(&e, "read", None))?;
    buf.truncate(n);
    Ok(Data::Bytes(buf))
}

pub fn write(a: &[Data]) -> OpResult {
    let id = arg(a, 0).num()? as u32;
    let data = arg(a, 1).bytes()?;
    let s = stream(id, "write")?;
    s.write_all(&data).map_err(|e| io_fault(&e, "write", None))?;
    Ok(Data::Num(data.len() as f64))
}

thread_local! {
    static SCRATCH: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn num_arg(v: Option<&crate::value::Value>) -> Option<f64> {
    match v.map(|x| x.view()) {
        Some(crate::value::View::Num(n)) => Some(n),
        _ => None,
    }
}

pub fn try_read_native(vm: &mut crate::vm::Vm, _: &crate::value::Value, args: &[crate::value::Value], _: Option<&crate::object::Obj>) -> crate::value::JsResult<crate::value::Value> {
    let id = num_arg(args.first()).unwrap_or(0.0) as u32;
    let max = num_arg(args.get(1)).map(|n| (n as usize).clamp(1, 1 << 20)).unwrap_or(65536);
    let s = match stream(id, "read") {
        Ok(s) => s,
        Err(f) => return Err(vm.fault_value(f)),
    };
    s.ensure_nb();
    let r = SCRATCH.with(|b| {
        let mut b = b.borrow_mut();
        if b.len() < max {
            b.resize(max, 0);
        }
        loop {
            match (&s.sock).read(&mut b[..max]) {
                Ok(n) => return Ok(Some(b[..n].to_vec())),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(None),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(net_fault(&e, "read")),
            }
        }
    });
    match r {
        Ok(Some(bytes)) => vm.u8_value(&bytes),
        Ok(None) => Ok(crate::value::Value::Undefined),
        Err(f) => Err(vm.fault_value(f)),
    }
}

thread_local! {
    static WSCRATCH: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn try_write_native(vm: &mut crate::vm::Vm, _: &crate::value::Value, args: &[crate::value::Value], _: Option<&crate::object::Obj>) -> crate::value::JsResult<crate::value::Value> {
    use crate::value::{Value, View};
    let id = num_arg(args.first()).unwrap_or(0.0) as u32;
    let data = args.get(1).cloned().unwrap_or(Value::Undefined);
    let s = match stream(id, "write") {
        Ok(s) => s,
        Err(f) => return Err(vm.fault_value(f)),
    };
    s.ensure_nb();
    let r = if let Some(b) = crate::builtins::stdnative::bytes_of(&data) {
        write_nb(&s, b, false)
    } else if data.as_object().is_some_and(|o| matches!(o.borrow().class, crate::object::Class::Array)) {
        Err(Fault::type_error("expected a string or byte array argument"))
    } else {
        let js = match data.view() {
            View::Str(x) => x.clone(),
            _ => vm.to_string(&data)?,
        };
        WSCRATCH.with(|w| {
            let mut w = w.borrow_mut();
            w.clear();
            crate::builtins::stdnative::codec::utf8_encode_into(&js.units(), &mut w);
            write_nb(&s, &w, true)
        })
    };
    match r {
        Ok(n) => Ok(Value::Num(n)),
        Err(f) => Err(vm.fault_value(f)),
    }
}

fn write_nb(s: &Conn, data: &[u8], text: bool) -> Result<f64, Fault> {
    if data.is_empty() {
        return Ok(if text { -1.0 } else { 0.0 });
    }
    loop {
        match (&s.sock).write(data) {
            Ok(n) if text && n == data.len() => return Ok(-(n as f64) - 1.0),
            Ok(n) => return Ok(n as f64),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(0.0),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(net_fault(&e, "write")),
        }
    }
}

pub fn try_accept(a: &[Data]) -> OpResult {
    let id = arg(a, 0).num()? as u32;
    let l = listener(id, "accept")?;
    if !l.nb.load(Ordering::Relaxed) {
        let _ = l.inner.set_nonblocking(true);
        l.nb.store(true, Ordering::Relaxed);
    }
    loop {
        match l.inner.accept() {
            Ok((s, peer)) => {
                let _ = s.set_nonblocking(true);
                let _ = s.set_nodelay(true);
                let local = s.local_addr().ok();
                let conn = Conn::plain(s);
                conn.nb.store(true, Ordering::Relaxed);
                let sid = insert(Handle::Stream(Arc::new(conn)));
                return Ok(Data::List(vec![Data::Num(sid as f64), addr_data(peer), local.map(addr_data).unwrap_or(Data::Undef)]));
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(Data::Undef),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::ConnectionAborted | std::io::ErrorKind::ConnectionReset) => continue,
            Err(e) => return Err(io_fault(&e, "accept", None)),
        }
    }
}

fn listener(id: u32, syscall: &str) -> Result<Arc<Listener>, Fault> {
    table(|t| match t.get(&id) {
        Some(Handle::Listener(l)) => Some(l.clone()),
        _ => None,
    })
    .ok_or_else(|| bad(syscall))
}

pub fn source(id: u32, syscall: &str) -> Result<Source, Fault> {
    table(|t| match t.get(&id) {
        Some(Handle::Stream(c)) => Some(Source::Stream(c.clone())),
        Some(Handle::Listener(l)) => Some(Source::Listener(l.clone())),
        Some(Handle::Udp(u)) => Some(Source::Udp(u.clone())),
        None => None,
    })
    .ok_or_else(|| bad(syscall))
}

pub fn shutdown(a: &[Data]) -> OpResult {
    let id = arg(a, 0).num()? as u32;
    let s = stream(id, "shutdown")?;
    s.shutdown_write();
    Ok(Data::Undef)
}

pub fn close(a: &[Data]) -> OpResult {
    let id = arg(a, 0).num()? as u32;
    match table(|t| t.remove(&id)) {
        Some(Handle::Stream(s)) => s.close(),
        Some(Handle::Listener(l)) => {
            l.closed.store(true, Ordering::SeqCst);
            if l.nb.load(Ordering::Relaxed) {
                return Ok(Data::Undef);
            }
            let wake = if l.addr.ip().is_unspecified() {
                SocketAddr::new(if l.addr.is_ipv4() { std::net::Ipv4Addr::LOCALHOST.into() } else { std::net::Ipv6Addr::LOCALHOST.into() }, l.addr.port())
            } else {
                l.addr
            };
            let _ = TcpStream::connect_timeout(&wake, Duration::from_millis(500));
        }
        Some(Handle::Udp(_)) | None => {}
    }
    Ok(Data::Undef)
}

pub fn set_nodelay(a: &[Data]) -> OpResult {
    let s = stream(arg(a, 0).num()? as u32, "setNoDelay")?;
    let _ = s.sock.set_nodelay(matches!(arg(a, 1), Data::Bool(true)));
    Ok(Data::Undef)
}

pub fn set_keepalive(_: &[Data]) -> OpResult {
    Ok(Data::Undef)
}

pub fn udp_bind(a: &[Data]) -> OpResult {
    let host = match arg(a, 0) {
        Data::Str(s) if !s.is_empty() => s.as_str(),
        _ => "0.0.0.0",
    };
    let port = match arg(a, 1) {
        Data::Num(n) => *n as u16,
        _ => 0,
    };
    let addrs = resolve(host, port)?;
    let s = UdpSocket::bind(addrs[0]).map_err(|e| io_fault(&e, "bind", None))?;
    let bound = s.local_addr().map_err(|e| io_fault(&e, "bind", None))?;
    let id = insert(Handle::Udp(Arc::new(s)));
    Ok(Data::List(vec![Data::Num(id as f64), addr_data(bound)]))
}

fn udp(id: u32, syscall: &str) -> Result<Arc<UdpSocket>, Fault> {
    table(|t| match t.get(&id) {
        Some(Handle::Udp(s)) => Some(s.clone()),
        _ => None,
    })
    .ok_or_else(|| bad(syscall))
}

pub fn udp_send(a: &[Data]) -> OpResult {
    let s = udp(arg(a, 0).num()? as u32, "send")?;
    let data = arg(a, 1).bytes()?;
    let addrs = resolve(arg(a, 2).str()?, arg(a, 3).num()? as u16)?;
    let n = s.send_to(&data, addrs[0]).map_err(|e| io_fault(&e, "send", None))?;
    Ok(Data::Num(n as f64))
}

pub fn udp_recv(a: &[Data]) -> OpResult {
    let s = udp(arg(a, 0).num()? as u32, "recv")?;
    let mut buf = vec![0u8; 65536];
    let (n, from) = s.recv_from(&mut buf).map_err(|e| io_fault(&e, "recv", None))?;
    buf.truncate(n);
    Ok(Data::List(vec![Data::Bytes(buf), addr_data(from)]))
}

pub fn udp_close(a: &[Data]) -> OpResult {
    let id = arg(a, 0).num()? as u32;
    table(|t| t.remove(&id));
    Ok(Data::Undef)
}

pub fn is_blocking(name: &str) -> bool {
    name.starts_with("net.") || matches!(name, "child.read" | "child.wait")
}

#[cfg(feature = "tls")]
#[path = "tls.rs"]
mod tls;
#[cfg(feature = "tls")]
pub use tls::{tls_connect, tls_server};
