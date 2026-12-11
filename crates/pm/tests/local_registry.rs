use flate2::write::GzEncoder;
use flate2::Compression;
use overture_pm::integrity::{digest_of, Algo};
use overture_pm::manifest::DepKind;
use overture_pm::{Flags, Project, Reporter, Settings};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

struct Quiet(Mutex<Vec<String>>);

impl Quiet {
    fn new() -> Quiet {
        Quiet(Mutex::new(vec![]))
    }
}

impl Reporter for Quiet {
    fn step(&self, label: &str, what: &str) {
        self.0.lock().unwrap().push(format!("{label} {what}"));
    }
    fn note(&self, _: &str) {}
    fn warn(&self, m: &str) {
        self.0.lock().unwrap().push(format!("warn {m}"));
    }
}

fn tgz(files: &[(&str, &str)]) -> Vec<u8> {
    let mut raw = Vec::new();
    {
        let mut b = tar::Builder::new(&mut raw);
        for (path, data) in files {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_entry_type(tar::EntryType::Regular);
            h.set_cksum();
            b.append_data(&mut h, path, data.as_bytes()).unwrap();
        }
        b.finish().unwrap();
    }
    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    gz.write_all(&raw).unwrap();
    gz.finish().unwrap()
}

struct Server {
    port: u16,
    routes: Arc<BTreeMap<String, (String, Vec<u8>)>>,
    hits: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

fn serve(routes: BTreeMap<String, (String, Vec<u8>)>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let (h2, s2) = (hits.clone(), stop.clone());
    let routes = Arc::new(routes);
    let shared = routes.clone();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            if s2.load(Ordering::SeqCst) {
                break;
            }
            let Ok(mut c) = conn else { continue };
            let routes = routes.clone();
            let h = h2.clone();
            let port = port;
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let mut req = Vec::new();
                loop {
                    let Ok(n) = c.read(&mut buf) else { return };
                    if n == 0 {
                        return;
                    }
                    req.extend_from_slice(&buf[..n]);
                    if req.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let text = String::from_utf8_lossy(&req).to_string();
                let path = text.split_whitespace().nth(1).unwrap_or("/").to_string();
                h.fetch_add(1, Ordering::SeqCst);
                match routes.get(&path) {
                    Some((ct, body)) => {
                        let body = if ct == "application/json" { String::from_utf8_lossy(body).replace("{PORT}", &port.to_string()).into_bytes() } else { body.clone() };
                        let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                        let _ = c.write_all(head.as_bytes());
                        let _ = c.write_all(&body);
                    }
                    None => {
                        let _ = c.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                }
            });
        }
    });
    Server { port, routes: shared, hits, stop }
}

impl Server {
    fn routes_body(&self, path: &str) -> Vec<u8> {
        self.routes[path].1.clone()
    }
}

fn packument(name: &str, version: &str, tarball: &[u8], deps: &str, extra: &str) -> (String, (String, Vec<u8>)) {
    let integrity = digest_of(Algo::Sha512, tarball);
    let body = format!(
        r#"{{"name":"{name}","dist-tags":{{"latest":"{version}"}},"versions":{{"{version}":{{"name":"{name}","version":"{version}",{deps}{extra}"dist":{{"tarball":"http://127.0.0.1:{{PORT}}/tarballs/{name}-{version}.tgz","integrity":"{integrity}"}}}}}}}}"#
    );
    (format!("/{name}"), ("application/json".to_string(), body.into_bytes()))
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("overture-pm-it-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn project(root: &Path, cache: &Path, port: u16, offline: bool, trusted: &[&str]) -> Project {
    Project {
        root: root.to_path_buf(),
        settings: Settings {
            registry: Some(format!("http://127.0.0.1:{port}")),
            cache_dir: Some(cache.to_path_buf()),
            trusted: trusted.iter().map(|s| s.to_string()).collect(),
            offline,
            ..Default::default()
        },
        member: None,
    }
}

struct Fixture {
    routes: BTreeMap<String, (String, Vec<u8>)>,
}

fn fixture(app_extra: &str, app_files: &[(&str, &str)]) -> Fixture {
    let app = tgz(app_files);
    let dep = tgz(&[("package/package.json", r#"{"name":"dep","version":"2.1.0"}"#), ("package/index.js", "module.exports = 7")]);
    let mut routes = BTreeMap::new();
    let (k, v) = packument("app", "1.0.0", &app, r#""dependencies":{"dep":"^2.0.0"},"bin":{"app":"bin/app.js"},"#, app_extra);
    routes.insert(k, v);
    let (k, v) = packument("dep", "2.1.0", &dep, "", "");
    routes.insert(k, v);
    routes.insert("/tarballs/app-1.0.0.tgz".into(), ("application/octet-stream".into(), app));
    routes.insert("/tarballs/dep-2.1.0.tgz".into(), ("application/octet-stream".into(), dep));
    Fixture { routes }
}

fn plain_files() -> Vec<(&'static str, &'static str)> {
    vec![
        ("package/package.json", r#"{"name":"app","version":"1.0.0"}"#),
        ("package/bin/app.js", "console.log('app')"),
        ("package/index.js", "module.exports = require('dep')"),
    ]
}

#[test]
fn add_installs_locks_caches_and_is_idempotent() {
    let server = serve(fixture("", &plain_files()).routes);
    let dir = scratch("add");
    let (root, cache) = (dir.join("proj"), dir.join("cache"));
    fs::create_dir_all(&root).unwrap();
    let rep = Quiet::new();
    let p = project(&root, &cache, server.port, false, &[]);
    let (summary, added) = overture_pm::add(&p, &["app".to_string()], DepKind::Prod, Flags::default(), &rep).unwrap();
    assert_eq!(summary.installed, 2);
    assert_eq!(added[0].version, "1.0.0");
    assert_eq!(added[0].range, "^1.0.0");
    assert_eq!(fs::read_to_string(root.join("node_modules/dep/index.js")).unwrap(), "module.exports = 7");
    assert!(root.join("node_modules/.bin/app").is_file());
    let manifest = fs::read_to_string(root.join("package.json")).unwrap();
    assert!(manifest.contains("\"app\": \"^1.0.0\""));
    let lock = fs::read_to_string(root.join("overture.lock")).unwrap();
    assert!(lock.contains("sha512-"));

    let hits = server.hits.load(Ordering::SeqCst);
    let again = overture_pm::install(&p, Flags::default(), &rep).unwrap();
    assert!(again.is_noop(), "{again:?}");
    assert_eq!(server.hits.load(Ordering::SeqCst), hits, "a current lockfile must not touch the network");
    assert_eq!(fs::read_to_string(root.join("overture.lock")).unwrap(), lock);

    fs::remove_dir_all(root.join("node_modules")).unwrap();
    let before = server.hits.load(Ordering::SeqCst);
    let offline = project(&root, &cache, server.port, true, &[]);
    let restored = overture_pm::install(&offline, Flags { frozen: true, ..Default::default() }, &rep).unwrap();
    assert_eq!(restored.installed, 2);
    assert_eq!(server.hits.load(Ordering::SeqCst), before, "reinstall must come from the cache");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn corrupted_download_fails_integrity_and_installs_nothing() {
    let mut f = fixture("", &plain_files());
    f.routes.insert("/tarballs/dep-2.1.0.tgz".into(), ("application/octet-stream".into(), tgz(&[("package/package.json", r#"{"name":"dep","version":"2.1.0"}"#), ("package/index.js", "evil")])));
    let server = serve(f.routes);
    let dir = scratch("integrity");
    let (root, cache) = (dir.join("proj"), dir.join("cache"));
    fs::create_dir_all(&root).unwrap();
    let p = project(&root, &cache, server.port, false, &[]);
    let err = overture_pm::add(&p, &["app".to_string()], DepKind::Prod, Flags::default(), &Quiet::new()).err().unwrap();
    let text = format!("{err:#}");
    assert!(text.contains("integrity check failed"), "{text}");
    assert!(!root.join("node_modules/dep/index.js").exists());
    assert!(!root.join("package.json").exists(), "a failed add must not leave a manifest behind");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn install_scripts_run_only_for_trusted_packages() {
    let mut files = plain_files();
    files[0] = ("package/package.json", r#"{"name":"app","version":"1.0.0","scripts":{"postinstall":"echo ran > ran.txt"}}"#);
    let server = serve(fixture(r#""hasInstallScript":true,"#, &files).routes);
    let dir = scratch("scripts");
    let cache = dir.join("cache");

    let denied = dir.join("denied");
    fs::create_dir_all(&denied).unwrap();
    let p = project(&denied, &cache, server.port, false, &[]);
    let (s, _) = overture_pm::add(&p, &["app".to_string()], DepKind::Prod, Flags::default(), &Quiet::new()).unwrap();
    assert_eq!(s.scripts_skipped, vec!["app@1.0.0".to_string()]);
    assert!(!denied.join("node_modules/app/ran.txt").exists());

    let allowed = dir.join("allowed");
    fs::create_dir_all(&allowed).unwrap();
    let p = project(&allowed, &cache, server.port, false, &["app"]);
    let (s, _) = overture_pm::add(&p, &["app".to_string()], DepKind::Prod, Flags::default(), &Quiet::new()).unwrap();
    assert!(s.scripts_skipped.is_empty());
    assert!(allowed.join("node_modules/app/ran.txt").is_file());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn imports_package_lock_json_without_the_network_for_resolution() {
    let server = serve(fixture("", &plain_files()).routes);
    let dir = scratch("npmlock");
    let (root, cache) = (dir.join("proj"), dir.join("cache"));
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("package.json"), r#"{"name":"x","dependencies":{"app":"^1.0.0"}}"#).unwrap();
    let port = server.port;
    let app_tgz = server.routes_body("/tarballs/app-1.0.0.tgz");
    let dep_tgz = server.routes_body("/tarballs/dep-2.1.0.tgz");
    let lock = format!(
        r#"{{"lockfileVersion":3,"packages":{{"":{{"dependencies":{{"app":"^1.0.0"}}}},
        "node_modules/app":{{"version":"1.0.0","resolved":"http://127.0.0.1:{port}/tarballs/app-1.0.0.tgz","integrity":"{}","dependencies":{{"dep":"^2.0.0"}}}},
        "node_modules/dep":{{"version":"2.1.0","resolved":"http://127.0.0.1:{port}/tarballs/dep-2.1.0.tgz","integrity":"{}"}}}}}}"#,
        digest_of(Algo::Sha512, &app_tgz),
        digest_of(Algo::Sha512, &dep_tgz)
    );
    fs::write(root.join("package-lock.json"), lock).unwrap();
    let p = project(&root, &cache, port, false, &[]);
    let s = overture_pm::install(&p, Flags::default(), &Quiet::new()).unwrap();
    assert_eq!(s.installed, 2);
    assert!(root.join("overture.lock").is_file());
    assert_eq!(server.hits.load(Ordering::SeqCst), 2, "only the two tarballs, no metadata requests");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn frozen_install_rejects_a_stale_lockfile() {
    let server = serve(fixture("", &plain_files()).routes);
    let dir = scratch("frozen");
    let (root, cache) = (dir.join("proj"), dir.join("cache"));
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("package.json"), r#"{"name":"x","dependencies":{"app":"^1.0.0"}}"#).unwrap();
    let p = project(&root, &cache, server.port, false, &[]);
    let err = overture_pm::install(&p, Flags { frozen: true, ..Default::default() }, &Quiet::new()).err().unwrap();
    assert!(format!("{err:#}").contains("out of date"));
    overture_pm::install(&p, Flags::default(), &Quiet::new()).unwrap();
    fs::write(root.join("package.json"), r#"{"name":"x","dependencies":{"app":"^1.0.0","dep":"^2.0.0"}}"#).unwrap();
    assert!(overture_pm::install(&p, Flags { frozen: true, ..Default::default() }, &Quiet::new()).is_err());
    let _ = fs::remove_dir_all(&dir);
}
