use crate::integrity::Integrity;
use crate::semver::Version;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PackageMeta {
    pub name: String,
    pub version: String,
    pub tarball: String,
    pub integrity: Option<String>,
    pub deps: BTreeMap<String, String>,
    pub optional: BTreeMap<String, String>,
    pub peers: BTreeMap<String, String>,
    pub peers_optional: BTreeSet<String>,
    pub bin: BTreeMap<String, String>,
    pub os: Vec<String>,
    pub cpu: Vec<String>,
    pub has_install_script: bool,
    pub deprecated: Option<String>,
    pub link: Option<String>,
    pub dev: BTreeMap<String, String>,
}

fn string_map(v: Option<&Value>) -> BTreeMap<String, String> {
    v.and_then(|v| v.as_object())
        .map(|m| m.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))).collect())
        .unwrap_or_default()
}

fn string_list(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
        Some(Value::String(s)) => vec![s.clone()],
        _ => vec![],
    }
}

pub fn normalize_bin(name: &str, v: Option<&Value>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    match v {
        Some(Value::String(p)) => {
            let base = name.rsplit('/').next().unwrap_or(name);
            out.insert(base.to_string(), clean_rel(p));
        }
        Some(Value::Object(m)) => {
            for (k, p) in m {
                if let Some(p) = p.as_str() {
                    out.insert(k.rsplit('/').next().unwrap_or(k).to_string(), clean_rel(p));
                }
            }
        }
        _ => {}
    }
    out
}

pub fn clean_rel(p: &str) -> String {
    p.trim_start_matches("./").trim_start_matches('/').replace('\\', "/")
}

impl PackageMeta {
    pub fn from_manifest(v: &Value) -> Option<PackageMeta> {
        let name = v.get("name")?.as_str()?.to_string();
        let version = v.get("version")?.as_str()?.to_string();
        Version::parse(&version)?;
        let dist = v.get("dist")?;
        let tarball = dist.get("tarball")?.as_str()?.to_string();
        let integrity = dist
            .get("integrity")
            .and_then(|i| i.as_str())
            .and_then(Integrity::parse)
            .or_else(|| dist.get("shasum").and_then(|s| s.as_str()).and_then(Integrity::from_shasum))
            .map(|i| i.to_string());
        let optional = string_map(v.get("optionalDependencies"));
        let mut deps = string_map(v.get("dependencies"));
        for k in optional.keys() {
            deps.remove(k);
        }
        let peers = string_map(v.get("peerDependencies"));
        let peers_optional = v
            .get("peerDependenciesMeta")
            .and_then(|m| m.as_object())
            .map(|m| m.iter().filter(|(_, x)| x.get("optional").and_then(|o| o.as_bool()).unwrap_or(false)).map(|(k, _)| k.clone()).collect())
            .unwrap_or_default();
        let scripts = v.get("scripts").and_then(|s| s.as_object());
        let has_install_script = v.get("hasInstallScript").and_then(|b| b.as_bool()).unwrap_or(false)
            || scripts.map(|s| ["preinstall", "install", "postinstall"].iter().any(|k| s.contains_key(*k))).unwrap_or(false);
        Some(PackageMeta {
            bin: normalize_bin(&name, v.get("bin")),
            name,
            version,
            tarball,
            integrity,
            deps,
            optional,
            peers,
            peers_optional,
            os: string_list(v.get("os")),
            cpu: string_list(v.get("cpu")),
            has_install_script,
            deprecated: v.get("deprecated").and_then(|d| d.as_str()).map(String::from),
            link: None,
            dev: BTreeMap::new(),
        })
    }

    pub fn parsed_version(&self) -> Option<Version> {
        Version::parse(&self.version)
    }

    pub fn supports_platform(&self) -> bool {
        platform_ok(&self.os, current_os()) && platform_ok(&self.cpu, current_cpu())
    }
}

pub fn current_os() -> &'static str {
    match std::env::consts::OS {
        "windows" => "win32",
        "macos" => "darwin",
        other => other,
    }
}

pub fn current_cpu() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "ia32",
        other => other,
    }
}

pub fn platform_ok(list: &[String], current: &str) -> bool {
    if list.is_empty() {
        return true;
    }
    let mut positive = false;
    for e in list {
        if let Some(neg) = e.strip_prefix('!') {
            if neg == current {
                return false;
            }
        } else {
            positive = true;
            if e == current {
                return true;
            }
        }
    }
    !positive
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_lists() {
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(platform_ok(&[], "linux"));
        assert!(platform_ok(&l(&["linux", "darwin"]), "linux"));
        assert!(!platform_ok(&l(&["linux"]), "win32"));
        assert!(!platform_ok(&l(&["!win32"]), "win32"));
        assert!(platform_ok(&l(&["!win32"]), "linux"));
    }

    #[test]
    fn reads_registry_manifest() {
        let v: Value = serde_json::from_str(
            r#"{"name":"@a/b","version":"1.2.3","dependencies":{"x":"^1","y":"2"},"optionalDependencies":{"y":"2"},
            "peerDependencies":{"p":"*"},"peerDependenciesMeta":{"p":{"optional":true}},"bin":"./cli.js","os":["linux"],
            "hasInstallScript":true,"dist":{"tarball":"https://r/a/-/b-1.2.3.tgz","shasum":"a9993e364706816aba3e25717850c26c9cd0d89d"}}"#,
        )
        .unwrap();
        let m = PackageMeta::from_manifest(&v).unwrap();
        assert_eq!(m.name, "@a/b");
        assert_eq!(m.deps.keys().collect::<Vec<_>>(), vec!["x"]);
        assert_eq!(m.optional.keys().collect::<Vec<_>>(), vec!["y"]);
        assert!(m.peers_optional.contains("p"));
        assert_eq!(m.bin["b"], "cli.js");
        assert!(m.has_install_script);
        assert!(m.integrity.unwrap().starts_with("sha1-"));
    }

    #[test]
    fn skips_manifests_without_dist() {
        let v: Value = serde_json::from_str(r#"{"name":"a","version":"1.0.0"}"#).unwrap();
        assert!(PackageMeta::from_manifest(&v).is_none());
    }
}
