use super::*;
use std::sync::Arc;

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

impl TlsSession for rustls::Connection {
    fn tls_read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.reader().read(buf)
    }

    fn tls_write(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.writer().write_all(data)
    }

    fn tls_feed(&mut self, data: &[u8]) -> std::io::Result<()> {
        let mut cur = data;
        while !cur.is_empty() {
            self.read_tls(&mut cur)?;
            self.process_new_packets().map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
        }
        Ok(())
    }

    fn tls_wants_write(&self) -> bool {
        self.wants_write()
    }

    fn tls_flush(&mut self, sock: &mut &TcpStream) -> std::io::Result<usize> {
        self.write_tls(sock)
    }

    fn tls_close(&mut self) {
        self.send_close_notify()
    }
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
    let id = insert(Handle::Stream(Arc::new(Conn { sock, tls: Some(Mutex::new(Box::new(conn))) })));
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
    table(|t| t.insert(id, Handle::Stream(Arc::new(Conn { sock, tls: Some(Mutex::new(Box::new(conn))) }))));
    Ok(Data::List(vec![Data::Num(id as f64), negotiated.map(Data::Str).unwrap_or(Data::Undef)]))
}
