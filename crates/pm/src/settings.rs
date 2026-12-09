use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const DEFAULT_REGISTRY: &str = "https://registry.npmjs.org";

#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub registry: Option<String>,
    pub trusted: Vec<String>,
    pub cache_dir: Option<PathBuf>,
    pub concurrency: Option<usize>,
    pub offline: bool,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub registry: String,
    pub scoped: BTreeMap<String, String>,
    pub tokens: Vec<(String, String)>,
    pub trusted: Vec<String>,
    pub cache_dir: PathBuf,
    pub concurrency: usize,
    pub offline: bool,
}

impl Config {
    pub fn resolve(root: &Path, s: &Settings) -> Config {
        let mut registry = None;
        let mut scoped = BTreeMap::new();
        let mut tokens = Vec::new();
        let mut files = Vec::new();
        if let Some(h) = home_dir() {
            files.push(h.join(".npmrc"));
        }
        files.push(root.join(".npmrc"));
        for f in files {
            if let Ok(text) = std::fs::read_to_string(f) {
                apply_npmrc(&text, &mut registry, &mut scoped, &mut tokens);
            }
        }
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let registry = s
            .registry
            .clone()
            .or_else(|| env("OVERTURE_REGISTRY"))
            .or_else(|| env("NPM_CONFIG_REGISTRY"))
            .or(registry)
            .unwrap_or_else(|| DEFAULT_REGISTRY.to_string());
        let registry = registry.trim_end_matches('/').to_string();
        if let Some(t) = env("OVERTURE_AUTH_TOKEN").or_else(|| env("NPM_TOKEN")) {
            tokens.push((strip_scheme(&registry).to_string(), t));
        }
        let cache_dir = s.cache_dir.clone().or_else(|| env("OVERTURE_CACHE_DIR").map(PathBuf::from)).unwrap_or_else(default_cache_dir);
        let concurrency = s.concurrency.unwrap_or_else(|| std::thread::available_parallelism().map(|n| n.get() * 2).unwrap_or(8).clamp(4, 24)).max(1);
        Config { registry, scoped, tokens, trusted: s.trusted.clone(), cache_dir, concurrency, offline: s.offline }
    }

    pub fn registry_for(&self, name: &str) -> &str {
        if let Some(rest) = name.strip_prefix('@') {
            let scope = rest.split('/').next().unwrap_or("");
            if let Some(r) = self.scoped.get(&format!("@{scope}")) {
                return r;
            }
        }
        &self.registry
    }

    pub fn token_for(&self, url: &str) -> Option<&str> {
        let bare = strip_scheme(url);
        self.tokens.iter().filter(|(prefix, _)| bare.starts_with(prefix.trim_end_matches('/'))).max_by_key(|(p, _)| p.len()).map(|(_, t)| t.as_str())
    }

    pub fn is_trusted(&self, name: &str) -> bool {
        self.trusted.iter().any(|t| t == "*" || t == name)
    }
}

fn strip_scheme(url: &str) -> &str {
    url.split_once("://").map(|(_, r)| r).unwrap_or(url.trim_start_matches("//"))
}

fn expand_env(v: &str) -> String {
    let mut out = String::new();
    let mut rest = v;
    while let Some(i) = rest.find("${") {
        out.push_str(&rest[..i]);
        match rest[i + 2..].find('}') {
            Some(j) => {
                let key = &rest[i + 2..i + 2 + j];
                out.push_str(&std::env::var(key).unwrap_or_default());
                rest = &rest[i + 2 + j + 1..];
            }
            None => {
                out.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn apply_npmrc(text: &str, registry: &mut Option<String>, scoped: &mut BTreeMap<String, String>, tokens: &mut Vec<(String, String)>) {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim(), expand_env(v.trim().trim_matches('"')));
        if k == "registry" {
            *registry = Some(v);
        } else if let Some(scope) = k.strip_suffix(":registry") {
            if scope.starts_with('@') {
                scoped.insert(scope.to_string(), v.trim_end_matches('/').to_string());
            }
        } else if let Some(prefix) = k.strip_suffix(":_authToken") {
            if prefix.starts_with("//") && !v.is_empty() {
                tokens.push((prefix.trim_start_matches("//").to_string(), v));
            }
        }
    }
}

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub fn default_cache_dir() -> PathBuf {
    if cfg!(windows) {
        if let Some(d) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            return PathBuf::from(d).join("overture").join("cache");
        }
    } else if cfg!(target_os = "macos") {
        if let Some(h) = home_dir() {
            return h.join("Library").join("Caches").join("overture");
        }
    } else if let Some(d) = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(d).join("overture");
    }
    home_dir().unwrap_or_else(std::env::temp_dir).join(".overture").join("cache")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_npmrc() {
        let mut reg = None;
        let mut scoped = BTreeMap::new();
        let mut tokens = vec![];
        apply_npmrc(
            "# c\nregistry=https://r.example/\n@acme:registry=https://acme.example/npm/\n//acme.example/npm/:_authToken=abc\n",
            &mut reg,
            &mut scoped,
            &mut tokens,
        );
        assert_eq!(reg.as_deref(), Some("https://r.example/"));
        assert_eq!(scoped["@acme"], "https://acme.example/npm");
        assert_eq!(tokens, vec![("acme.example/npm/".to_string(), "abc".to_string())]);
    }

    #[test]
    fn selects_registry_and_token_per_package() {
        let mut c = Config::resolve(Path::new("."), &Settings { registry: Some("https://main.example".into()), ..Default::default() });
        c.scoped.insert("@acme".into(), "https://acme.example/npm".into());
        c.tokens = vec![("acme.example/npm".into(), "t".into())];
        assert_eq!(c.registry_for("left-pad"), "https://main.example");
        assert_eq!(c.registry_for("@acme/x"), "https://acme.example/npm");
        assert_eq!(c.token_for("https://acme.example/npm/@acme%2fx"), Some("t"));
        assert_eq!(c.token_for("https://main.example/left-pad"), None);
    }

    #[test]
    fn trust_list() {
        let mut c = Config::resolve(Path::new("."), &Settings::default());
        c.trusted = vec!["esbuild".into()];
        assert!(c.is_trusted("esbuild"));
        assert!(!c.is_trusted("sharp"));
        c.trusted = vec!["*".into()];
        assert!(c.is_trusted("sharp"));
    }
}
