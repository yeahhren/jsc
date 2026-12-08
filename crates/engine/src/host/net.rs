use super::ops::io_fault;
use super::{Data, Fault, OpResult};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Conn {
    sock: TcpStream,
    tls: Option<Mutex<rustls::Connection>>,
}

fn tls_io(e: rustls::Error) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string())
}

impl Conn {
    fn plain(sock: TcpStream) -> Conn {
        Conn { sock, tls: None }
    }

    fn read(&self, buf: &mut [u8]) -> std::io::Result<usize> {
        let Some(m) = &self.tls else {
            return (&self.sock).read(buf);
        };
        loop {
            {
                let mut t = m.lock().unwrap_or_else(|e| e.into_inner());
                match t.reader().read(buf) {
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
            let mut cur = &tmp[..n];
            while !cur.is_empty() {
                t.read_tls(&mut cur)?;
                t.process_new_packets().map_err(tls_io)?;
            }
            while t.wants_write() {
                t.write_tls(&mut &self.sock)?;
            }
        }
    }

    fn write_all(&self, data: &[u8]) -> std::io::Result<()> {
        let Some(m) = &self.tls else {
            return (&self.sock).write_all(data);
        };
        let mut t = m.lock().unwrap_or_else(|e| e.into_inner());
        t.writer().write_all(data)?;
        while t.wants_write() {
            t.write_tls(&mut &self.sock)?;
        }
        Ok(())
    }

    fn shutdown_write(&self) {
        if let Some(m) = &self.tls {
            let mut t = m.lock().unwrap_or_else(|e| e.into_inner());
            t.send_close_notify();
            while t.wants_write() {
                if t.write_tls(&mut &self.sock).is_err() {
                    break;
                }
            }
        }
        let _ = self.sock.shutdown(Shutdown::Write);
    }

    fn close(&self) {
        if let Some(m) = &self.tls {
            let mut t = m.lock().unwrap_or_else(|e| e.into_inner());
            t.send_close_notify();
            let _ = t.write_tls(&mut &self.sock);
        }
        let _ = self.sock.shutdown(Shutdown::Both);
    }
}

enum Handle {
    Stream(Arc<Conn>),
    Listener(Arc<Listener>),
    Udp(Arc<UdpSocket>),
}

struct Listener {
    inner: TcpListener,
    addr: SocketAddr,
    closed: AtomicBool,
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
                let id = insert(Handle::Listener(Arc::new(Listener { inner: l, addr: bound, closed: AtomicBool::new(false) })));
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

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

#[derive(Debug)]
struct NoVerify(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for NoVerify {
    fn verify_server_cert(
        &self,
        _: &rustls_pki_types::CertificateDer<'_>,
        _: &[rustls_pki_types::CertificateDer<'_>],
        _: &rustls_pki_types::ServerName<'_>,
        _: &[u8],
        _: rustls_pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &rustls_pki_types::CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &rustls_pki_types::CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn pem_certs(pem: &str) -> Result<Vec<rustls_pki_types::CertificateDer<'static>>, Fault> {
    use rustls_pki_types::pem::PemObject;
    rustls_pki_types::CertificateDer::pem_slice_iter(pem.as_bytes())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| Fault::new("ERR_OSSL_PEM_NO_START_LINE", format!("invalid certificate PEM: {e}")))
}

fn handshake(conn: &mut rustls::Connection, sock: &TcpStream) -> std::io::Result<()> {
    let mut s = sock;
    while conn.is_handshaking() {
        conn.complete_io(&mut s)?;
    }
    while conn.wants_write() {
        conn.write_tls(&mut s)?;
    }
    Ok(())
}

pub fn tls_connect(a: &[Data]) -> OpResult {
    let host = arg(a, 0).str()?;
    let port = arg(a, 1).num()? as u16;
    let servername = match arg(a, 2) {
        Data::Str(s) if !s.is_empty() => s.clone(),
        _ => host.to_string(),
    };
    let verify = !matches!(arg(a, 3), Data::Bool(false));
    let extra_ca = match arg(a, 4) {
        Data::Str(s) if !s.is_empty() => Some(s.clone()),
        _ => None,
    };
    let alpn: Vec<Vec<u8>> = match arg(a, 5) {
        Data::List(l) => l.iter().filter_map(|d| if let Data::Str(s) = d { Some(s.clone().into_bytes()) } else { None }).collect(),
        _ => Vec::new(),
    };
    let prov = provider();
    let builder = rustls::ClientConfig::builder_with_provider(prov.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| Fault::new("ERR_TLS", e.to_string()))?;
    let mut cfg = if verify {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        if let Some(pem) = &extra_ca {
            for c in pem_certs(pem)? {
                let _ = roots.add(c);
            }
        }
        builder.with_root_certificates(roots).with_no_client_auth()
    } else {
        builder.dangerous().with_custom_certificate_verifier(Arc::new(NoVerify(prov))).with_no_client_auth()
    };
    cfg.alpn_protocols = alpn;
    let name = rustls_pki_types::ServerName::try_from(servername.clone())
        .map_err(|_| Fault::new("ERR_INVALID_ARG_VALUE", format!("invalid servername {servername}")))?;
    let mut conn: rustls::Connection =
        rustls::ClientConnection::new(Arc::new(cfg), name).map_err(|e| Fault::new("ERR_TLS", e.to_string()))?.into();
    let addrs = resolve(host, port)?;
    let mut last = None;
    let mut sock = None;
    for addr in addrs {
        match TcpStream::connect(addr) {
            Ok(s) => {
                sock = Some(s);
                break;
            }
            Err(e) => last = Some(e),
        }
    }
    let Some(sock) = sock else {
        let e = last.unwrap_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound));
        let mut f = io_fault(&e, "connect", None);
        f.message = format!("connect {} {host}:{port}", f.code);
        return Err(f);
    };
    let _ = sock.set_nodelay(true);
    if let Err(e) = handshake(&mut conn, &sock) {
        let msg = e.to_string();
        let code = if msg.contains("UnknownIssuer") {
            "UNABLE_TO_VERIFY_LEAF_SIGNATURE"
        } else if msg.contains("NotValidForName") {
            "ERR_TLS_CERT_ALTNAME_INVALID"
        } else if msg.contains("Expired") {
            "CERT_HAS_EXPIRED"
        } else {
            "ERR_SSL_PROTOCOL_ERROR"
        };
        return Err(Fault::new(code, if code == "UNABLE_TO_VERIFY_LEAF_SIGNATURE" { "unable to verify the first certificate".to_string() } else { msg }));
    }
    let protocol = conn.protocol_version().map(|v| format!("{v:?}")).unwrap_or_default();
    let negotiated = conn.alpn_protocol().map(|p| String::from_utf8_lossy(p).to_string());
    let local = sock.local_addr().ok();
    let peer = sock.peer_addr().ok();
    let id = insert(Handle::Stream(Arc::new(Conn { sock, tls: Some(Mutex::new(conn)) })));
    Ok(Data::List(vec![
        Data::Num(id as f64),
        local.map(addr_data).unwrap_or(Data::Undef),
        peer.map(addr_data).unwrap_or(Data::Undef),
        Data::Str(protocol),
        negotiated.map(Data::Str).unwrap_or(Data::Undef),
    ]))
}

pub fn tls_server(a: &[Data]) -> OpResult {
    use rustls_pki_types::pem::PemObject;
    let id = arg(a, 0).num()? as u32;
    let cert = pem_certs(arg(a, 1).str()?)?;
    let key = rustls_pki_types::PrivateKeyDer::from_pem_slice(arg(a, 2).str()?.as_bytes())
        .map_err(|e| Fault::new("ERR_OSSL_PEM_NO_START_LINE", format!("invalid private key PEM: {e}")))?;
    let alpn: Vec<Vec<u8>> = match arg(a, 3) {
        Data::List(l) => l.iter().filter_map(|d| if let Data::Str(s) = d { Some(s.clone().into_bytes()) } else { None }).collect(),
        _ => Vec::new(),
    };
    let mut cfg = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| Fault::new("ERR_TLS", e.to_string()))?
        .with_no_client_auth()
        .with_single_cert(cert, key)
        .map_err(|e| Fault::new("ERR_TLS_CERT", e.to_string()))?;
    cfg.alpn_protocols = alpn;
    let old = table(|t| t.remove(&id)).ok_or_else(|| bad("tls"))?;
    let Handle::Stream(c) = old else {
        return Err(bad("tls"));
    };
    let c = Arc::try_unwrap(c).map_err(|_| bad("tls"))?;
    let mut conn: rustls::Connection =
        rustls::ServerConnection::new(Arc::new(cfg)).map_err(|e| Fault::new("ERR_TLS", e.to_string()))?.into();
    handshake(&mut conn, &c.sock).map_err(|e| Fault::new("ERR_SSL_PROTOCOL_ERROR", e.to_string()))?;
    let negotiated = conn.alpn_protocol().map(|p| String::from_utf8_lossy(p).to_string());
    let sock = c.sock;
    table(|t| t.insert(id, Handle::Stream(Arc::new(Conn { sock, tls: Some(Mutex::new(conn)) }))));
    Ok(Data::List(vec![Data::Num(id as f64), negotiated.map(Data::Str).unwrap_or(Data::Undef)]))
}
