use crate::cache::Cache;
use crate::integrity::{Algo, Hasher, Integrity};
use crate::meta::PackageMeta;
use crate::semver::Version;
use crate::settings::Config;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

const ACCEPT: &str = "application/vnd.npm.install-v1+json; q=1.0, application/json; q=0.8, */*";
const FRESH_SECS: u64 = 300;
const ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, Default)]
pub struct Packument {
    pub name: String,
    pub tags: BTreeMap<String, String>,
    pub versions: BTreeMap<Version, PackageMeta>,
}

impl Packument {
    pub fn from_json(name: &str, v: &Value) -> Packument {
        let tags = v
            .get("dist-tags")
            .and_then(|t| t.as_object())
            .map(|m| m.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))).collect())
            .unwrap_or_default();
        let mut versions = BTreeMap::new();
        if let Some(m) = v.get("versions").and_then(|m| m.as_object()) {
            for (k, mv) in m {
                let Some(ver) = Version::parse(k) else { continue };
                let Some(mut meta) = PackageMeta::from_manifest(mv) else { continue };
                if meta.name != name {
                    meta.name = name.to_string();
                }
                versions.insert(ver, meta);
            }
        }
        Packument { name: name.to_string(), tags, versions }
    }
}

enum Fail {
    Retry(anyhow::Error),
    Fatal(anyhow::Error),
}

pub struct Registry {
    pub config: Config,
    pub cache: Cache,
    agent: ureq::Agent,
    store: Mutex<HashMap<String, Arc<Packument>>>,
    seq: AtomicUsize,
}

pub fn encode_name(name: &str) -> String {
    name.replace('/', "%2f")
}

impl Registry {
    pub fn new(config: Config) -> Registry {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout_read(Duration::from_secs(60))
            .user_agent(&format!("overture-pm/{}", env!("CARGO_PKG_VERSION")))
            .build();
        let cache = Cache::new(&config.cache_dir);
        Registry { config, cache, agent, store: Mutex::new(HashMap::new()), seq: AtomicUsize::new(0) }
    }

    fn request(&self, url: &str, accept: &str) -> ureq::Request {
        let mut r = self.agent.get(url).set("Accept", accept);
        if let Some(t) = self.config.token_for(url) {
            r = r.set("Authorization", &format!("Bearer {t}"));
        }
        r
    }

    fn call(&self, req: ureq::Request) -> std::result::Result<ureq::Response, Fail> {
        match req.call() {
            Ok(r) => Ok(r),
            Err(ureq::Error::Status(code, _)) if code == 429 || code >= 500 => Err(Fail::Retry(anyhow!("server answered {code}"))),
            Err(ureq::Error::Status(code, _)) => Err(Fail::Fatal(anyhow!("server answered {code}"))),
            Err(e) => Err(Fail::Retry(anyhow!("{e}"))),
        }
    }

    fn with_retries<T>(&self, mut f: impl FnMut() -> std::result::Result<T, Fail>) -> Result<T> {
        let mut last = None;
        for attempt in 0..ATTEMPTS {
            match f() {
                Ok(v) => return Ok(v),
                Err(Fail::Fatal(e)) => return Err(e),
                Err(Fail::Retry(e)) => {
                    last = Some(e);
                    if attempt + 1 < ATTEMPTS {
                        std::thread::sleep(Duration::from_millis(400 * (attempt as u64 + 1)));
                    }
                }
            }
        }
        Err(last.unwrap_or_else(|| anyhow!("request failed")))
    }

    pub fn packument(&self, name: &str) -> Result<Arc<Packument>> {
        if let Some(p) = self.store.lock().unwrap().get(name) {
            return Ok(p.clone());
        }
        let body = self.packument_body(name)?;
        let v: Value = serde_json::from_slice(&body).with_context(|| format!("registry returned malformed metadata for `{name}`"))?;
        let p = Arc::new(Packument::from_json(name, &v));
        self.store.lock().unwrap().insert(name.to_string(), p.clone());
        overture_base::progress::advance(1);
        overture_base::progress::item(name);
        Ok(p)
    }

    fn packument_body(&self, name: &str) -> Result<Vec<u8>> {
        let path = self.cache.packument_path(name);
        let etag_path = self.cache.etag_path(name);
        let cached = fs::read(&path).ok();
        let age = fs::metadata(&path).ok().and_then(|m| m.modified().ok()).and_then(|t| SystemTime::now().duration_since(t).ok()).map(|d| d.as_secs());
        if let (Some(body), Some(age)) = (&cached, age) {
            if self.config.offline || age < FRESH_SECS {
                return Ok(body.clone());
            }
        }
        if self.config.offline {
            bail!("`{name}` is not in the local cache and offline mode is on");
        }
        let url = format!("{}/{}", self.config.registry_for(name), encode_name(name));
        let etag = if cached.is_some() { fs::read_to_string(&etag_path).ok() } else { None };
        let res = self.with_retries(|| {
            let mut req = self.request(&url, ACCEPT);
            if let Some(e) = &etag {
                req = req.set("If-None-Match", e.trim());
            }
            self.call(req)
        });
        let resp = match res {
            Ok(r) => r,
            Err(e) => {
                if let Some(body) = cached {
                    return Ok(body);
                }
                let text = format!("{e}");
                if text.contains("404") {
                    bail!("package `{name}` was not found in the registry ({})", self.config.registry_for(name));
                }
                if text.contains("401") || text.contains("403") {
                    bail!("the registry refused access to `{name}` ({text}); set an auth token with NPM_TOKEN or in .npmrc");
                }
                return Err(e).with_context(|| format!("cannot fetch metadata for `{name}` from {url}"));
            }
        };
        if resp.status() == 304 {
            if let Some(body) = cached {
                let _ = fs::write(&path, &body);
                return Ok(body);
            }
        }
        let new_etag = resp.header("ETag").map(String::from);
        let mut body = Vec::new();
        resp.into_reader().read_to_end(&mut body).with_context(|| format!("connection dropped while reading metadata for `{name}`"))?;
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let tmp = path.with_extension(format!("tmp{}", std::process::id()));
        if fs::write(&tmp, &body).is_ok() && fs::rename(&tmp, &path).is_err() {
            let _ = fs::remove_file(&tmp);
        }
        match new_etag {
            Some(e) => {
                let _ = fs::write(&etag_path, e);
            }
            None => {
                let _ = fs::remove_file(&etag_path);
            }
        }
        Ok(body)
    }

    pub fn prefetch(&self, names: &[String]) {
        let todo: Vec<&String> = {
            let store = self.store.lock().unwrap();
            let mut seen = std::collections::BTreeSet::new();
            names.iter().filter(|n| !store.contains_key(*n) && seen.insert((*n).clone())).collect()
        };
        if todo.len() < 2 {
            for n in todo {
                let _ = self.packument(n);
            }
            return;
        }
        let next = AtomicUsize::new(0);
        let workers = self.config.concurrency.min(todo.len());
        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(n) = todo.get(i) else { break };
                    let _ = self.packument(n);
                });
            }
        });
    }

    pub fn fetch_tarball(&self, name: &str, url: &str, expected: Option<&Integrity>) -> Result<(PathBuf, Integrity)> {
        if let Some(e) = expected {
            let p = self.cache.tarball_path(e);
            if p.is_file() {
                return Ok((p, e.clone()));
            }
        }
        if self.config.offline {
            bail!("`{name}` is not in the local cache and offline mode is on");
        }
        self.with_retries(|| self.download_once(url, expected))
            .with_context(|| format!("cannot download `{name}` from {url}"))
            .and_then(|r| {
                if let Some(e) = expected {
                    if &r.1 != e {
                        bail!("integrity check failed for `{name}`: expected {e}, got {}", r.1);
                    }
                }
                Ok(r)
            })
    }

    fn download_once(&self, url: &str, expected: Option<&Integrity>) -> std::result::Result<(PathBuf, Integrity), Fail> {
        let algo = expected.map(|e| e.algo).unwrap_or(Algo::Sha512);
        let resp = self.call(self.request(url, "application/octet-stream"))?;
        let tmp_dir = self.cache.temp_dir();
        fs::create_dir_all(&tmp_dir).map_err(|e| Fail::Fatal(anyhow!("cannot create {}: {e}", tmp_dir.display())))?;
        let tmp = tmp_dir.join(format!("{}-{}.part", std::process::id(), self.seq.fetch_add(1, Ordering::Relaxed)));
        let result = (|| -> std::result::Result<Integrity, Fail> {
            let mut file = fs::File::create(&tmp).map_err(|e| Fail::Fatal(anyhow!("cannot write {}: {e}", tmp.display())))?;
            let mut reader = resp.into_reader();
            let mut hasher = Hasher::new(algo);
            let mut buf = vec![0u8; 128 * 1024];
            loop {
                let n = reader.read(&mut buf).map_err(|e| Fail::Retry(anyhow!("connection dropped: {e}")))?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                file.write_all(&buf[..n]).map_err(|e| Fail::Fatal(anyhow!("cannot write {}: {e}", tmp.display())))?;
            }
            file.flush().map_err(|e| Fail::Fatal(anyhow!("{e}")))?;
            Ok(hasher.finish())
        })();
        let got = match result {
            Ok(g) => g,
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(e);
            }
        };
        if let Some(e) = expected {
            if &got != e {
                let _ = fs::remove_file(&tmp);
                return Err(Fail::Fatal(anyhow!("integrity check failed: expected {e}, got {got}")));
            }
        }
        let dest = self.cache.tarball_path(&got);
        if let Some(dir) = dest.parent() {
            fs::create_dir_all(dir).map_err(|e| Fail::Fatal(anyhow!("cannot create {}: {e}", dir.display())))?;
        }
        if dest.is_file() {
            let _ = fs::remove_file(&tmp);
        } else if let Err(e) = fs::rename(&tmp, &dest) {
            let _ = fs::remove_file(&tmp);
            if !dest.is_file() {
                return Err(Fail::Fatal(anyhow!("cannot store {}: {e}", dest.display())));
            }
        }
        Ok((dest, got))
    }

    pub fn seed(&self, p: Packument) {
        self.store.lock().unwrap().insert(p.name.clone(), Arc::new(p));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_scoped_names() {
        assert_eq!(encode_name("@discordjs/rest"), "@discordjs%2frest");
        assert_eq!(encode_name("left-pad"), "left-pad");
    }

    #[test]
    fn parses_abbreviated_packument() {
        let v: Value = serde_json::from_str(
            r#"{"name":"p","dist-tags":{"latest":"1.1.0"},"versions":{
            "1.0.0":{"name":"p","version":"1.0.0","dist":{"tarball":"https://r/p-1.0.0.tgz","integrity":"sha1-qZk+NkcGgWq6PiVxeFDCbJzQ2J0="}},
            "1.1.0":{"name":"p","version":"1.1.0","dependencies":{"q":"^1"},"dist":{"tarball":"https://r/p-1.1.0.tgz"}},
            "bogus":{"name":"p","version":"bogus"}}}"#,
        )
        .unwrap();
        let p = Packument::from_json("p", &v);
        assert_eq!(p.tags["latest"], "1.1.0");
        assert_eq!(p.versions.len(), 2);
        let newest = p.versions.iter().next_back().unwrap().1;
        assert_eq!(newest.deps["q"], "^1");
        assert!(newest.integrity.is_none());
    }
}
