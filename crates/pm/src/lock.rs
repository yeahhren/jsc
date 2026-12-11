use crate::json::Json;
use crate::manifest::Requirements;
use crate::meta::{normalize_bin, PackageMeta};
use anyhow::{anyhow, bail, Result};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub const LOCKFILE_VERSION: u64 = 3;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LockEntry {
    pub meta: PackageMeta,
    pub dev: bool,
    pub optional: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lock {
    pub root: Requirements,
    pub packages: BTreeMap<String, LockEntry>,
}

fn map_json(m: &BTreeMap<String, String>) -> Json {
    Json::Obj(m.iter().map(|(k, v)| (k.clone(), Json::Str(v.clone()))).collect())
}

fn list_json(l: &[String]) -> Json {
    Json::Arr(l.iter().map(|s| Json::Str(s.clone())).collect())
}

pub fn dir_name(path: &str) -> &str {
    match path.rfind("node_modules/") {
        Some(i) => &path[i + "node_modules/".len()..],
        None => path,
    }
}

impl Lock {
    pub fn render(&self) -> String {
        let mut root = Vec::new();
        for (k, m) in [("dependencies", &self.root.deps), ("devDependencies", &self.root.dev), ("optionalDependencies", &self.root.optional)] {
            if !m.is_empty() {
                root.push((k.to_string(), map_json(m)));
            }
        }
        if !self.root.workspaces.is_empty() {
            let w: Vec<String> = self.root.workspaces.iter().cloned().collect();
            root.push(("workspaces".into(), list_json(&w)));
        }
        let mut pk: Vec<(String, Json)> = vec![(String::new(), Json::Obj(root))];
        let mut members: Vec<(String, Json)> = Vec::new();
        for (path, e) in &self.packages {
            let m = &e.meta;
            if let Some(target) = &m.link {
                pk.push((path.clone(), Json::Obj(vec![("resolved".into(), Json::Str(target.clone())), ("link".into(), Json::Bool(true))])));
                let mut o: Vec<(String, Json)> = vec![("name".into(), Json::Str(m.name.clone())), ("version".into(), Json::Str(m.version.clone()))];
                for (k, map) in [("bin", &m.bin), ("dependencies", &m.deps), ("devDependencies", &m.dev), ("optionalDependencies", &m.optional), ("peerDependencies", &m.peers)] {
                    if !map.is_empty() {
                        o.push((k.into(), map_json(map)));
                    }
                }
                members.push((target.clone(), Json::Obj(o)));
                continue;
            }
            let mut o: Vec<(String, Json)> = Vec::new();
            if m.name != dir_name(path) {
                o.push(("name".into(), Json::Str(m.name.clone())));
            }
            o.push(("version".into(), Json::Str(m.version.clone())));
            o.push(("resolved".into(), Json::Str(m.tarball.clone())));
            if let Some(i) = &m.integrity {
                o.push(("integrity".into(), Json::Str(i.clone())));
            }
            if e.dev {
                o.push(("dev".into(), Json::Bool(true)));
            }
            if e.optional {
                o.push(("optional".into(), Json::Bool(true)));
            }
            if m.has_install_script {
                o.push(("hasInstallScript".into(), Json::Bool(true)));
            }
            if !m.bin.is_empty() {
                o.push(("bin".into(), map_json(&m.bin)));
            }
            if !m.deps.is_empty() {
                o.push(("dependencies".into(), map_json(&m.deps)));
            }
            if !m.optional.is_empty() {
                o.push(("optionalDependencies".into(), map_json(&m.optional)));
            }
            if !m.peers.is_empty() {
                o.push(("peerDependencies".into(), map_json(&m.peers)));
            }
            if !m.peers_optional.is_empty() {
                let meta = m.peers_optional.iter().map(|k| (k.clone(), Json::Obj(vec![("optional".into(), Json::Bool(true))]))).collect();
                o.push(("peerDependenciesMeta".into(), Json::Obj(meta)));
            }
            if !m.os.is_empty() {
                o.push(("os".into(), list_json(&m.os)));
            }
            if !m.cpu.is_empty() {
                o.push(("cpu".into(), list_json(&m.cpu)));
            }
            if let Some(d) = &m.deprecated {
                o.push(("deprecated".into(), Json::Str(d.clone())));
            }
            pk.push((path.clone(), Json::Obj(o)));
        }
        members.sort_by(|a, b| a.0.cmp(&b.0));
        pk.extend(members);
        let doc = Json::Obj(vec![
            ("lockfileVersion".into(), Json::Num(LOCKFILE_VERSION.to_string())),
            ("requires".into(), Json::Bool(true)),
            ("packages".into(), Json::Obj(pk)),
        ]);
        let mut s = doc.write("  ");
        s.push('\n');
        s
    }

    pub fn parse(text: &str) -> Result<Lock> {
        let v: Value = serde_json::from_str(text).map_err(|e| anyhow!("{e}"))?;
        let version = v.get("lockfileVersion").and_then(|x| x.as_u64()).unwrap_or(0);
        if version < 2 {
            bail!("lockfileVersion {version} is not supported (need 2 or 3)");
        }
        let pk = v.get("packages").and_then(|p| p.as_object()).ok_or_else(|| anyhow!("missing `packages`"))?;
        let strs = |o: Option<&Value>| -> BTreeMap<String, String> {
            o.and_then(|m| m.as_object()).map(|m| m.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))).collect()).unwrap_or_default()
        };
        let list = |o: Option<&Value>| -> Vec<String> {
            match o {
                Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
                Some(Value::String(s)) => vec![s.clone()],
                _ => vec![],
            }
        };
        let mut lock = Lock::default();
        if let Some(r) = pk.get("") {
            lock.root = Requirements {
                deps: strs(r.get("dependencies")),
                dev: strs(r.get("devDependencies")),
                optional: strs(r.get("optionalDependencies")),
                workspaces: list(r.get("workspaces")).into_iter().collect(),
            };
        }
        for (path, e) in pk {
            if !path.starts_with("node_modules/") {
                continue;
            }
            if e.get("link").and_then(|l| l.as_bool()).unwrap_or(false) {
                let Some(target) = e.get("resolved").and_then(|r| r.as_str()) else { continue };
                let Some(w) = pk.get(target) else { continue };
                let name = w.get("name").and_then(|n| n.as_str()).unwrap_or_else(|| dir_name(path)).to_string();
                let meta = PackageMeta {
                    bin: normalize_bin(&name, w.get("bin")),
                    name,
                    version: w.get("version").and_then(|v| v.as_str()).unwrap_or("0.0.0").to_string(),
                    deps: strs(w.get("dependencies")),
                    dev: strs(w.get("devDependencies")),
                    optional: strs(w.get("optionalDependencies")),
                    peers: strs(w.get("peerDependencies")),
                    link: Some(target.to_string()),
                    ..Default::default()
                };
                lock.packages.insert(path.clone(), LockEntry { meta, dev: false, optional: false });
                continue;
            }
            let (Some(version), Some(resolved)) = (e.get("version").and_then(|x| x.as_str()), e.get("resolved").and_then(|x| x.as_str())) else { continue };
            if !resolved.starts_with("http://") && !resolved.starts_with("https://") {
                continue;
            }
            let name = e.get("name").and_then(|n| n.as_str()).unwrap_or_else(|| dir_name(path)).to_string();
            let peers_optional: BTreeSet<String> = e
                .get("peerDependenciesMeta")
                .and_then(|m| m.as_object())
                .map(|m| m.iter().filter(|(_, x)| x.get("optional").and_then(|o| o.as_bool()).unwrap_or(false)).map(|(k, _)| k.clone()).collect())
                .unwrap_or_default();
            let meta = PackageMeta {
                bin: normalize_bin(&name, e.get("bin")),
                name,
                version: version.to_string(),
                tarball: resolved.to_string(),
                integrity: e.get("integrity").and_then(|i| i.as_str()).map(String::from),
                deps: strs(e.get("dependencies")),
                optional: strs(e.get("optionalDependencies")),
                peers: strs(e.get("peerDependencies")),
                peers_optional,
                os: list(e.get("os")),
                cpu: list(e.get("cpu")),
                has_install_script: e.get("hasInstallScript").and_then(|b| b.as_bool()).unwrap_or(false),
                deprecated: e.get("deprecated").and_then(|d| d.as_str()).map(String::from),
                link: None,
                dev: BTreeMap::new(),
            };
            lock.packages.insert(
                path.clone(),
                LockEntry {
                    meta,
                    dev: e.get("dev").and_then(|b| b.as_bool()).unwrap_or(false),
                    optional: e.get("optional").and_then(|b| b.as_bool()).unwrap_or(false),
                },
            );
        }
        Ok(lock)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Lock {
        let mut l = Lock::default();
        l.root.deps.insert("a".into(), "^1.0.0".into());
        l.root.dev.insert("@s/t".into(), "~2.0.0".into());
        let a = PackageMeta {
            name: "a".into(),
            version: "1.2.3".into(),
            tarball: "https://r.example/a/-/a-1.2.3.tgz".into(),
            integrity: Some("sha512-AAAA".into()),
            deps: [("b".to_string(), "^2".to_string())].into(),
            bin: [("a".to_string(), "bin/a.js".to_string())].into(),
            has_install_script: true,
            ..Default::default()
        };
        let b = PackageMeta {
            name: "b".into(),
            version: "2.0.0".into(),
            tarball: "https://r.example/b/-/b-2.0.0.tgz".into(),
            peers: [("p".to_string(), "*".to_string())].into(),
            peers_optional: ["p".to_string()].into(),
            os: vec!["linux".into(), "!win32".into()],
            cpu: vec!["x64".into()],
            deprecated: Some("use c".into()),
            optional: [("o".to_string(), "1".to_string())].into(),
            ..Default::default()
        };
        let t = PackageMeta { name: "@s/t".into(), version: "2.0.1".into(), tarball: "https://r.example/t.tgz".into(), ..Default::default() };
        let alias = PackageMeta { name: "real".into(), version: "1.0.0".into(), tarball: "https://r.example/real.tgz".into(), ..Default::default() };
        l.packages.insert("node_modules/a".into(), LockEntry { meta: a, dev: false, optional: false });
        l.packages.insert("node_modules/a/node_modules/b".into(), LockEntry { meta: b, dev: false, optional: true });
        l.packages.insert("node_modules/@s/t".into(), LockEntry { meta: t, dev: true, optional: false });
        l.packages.insert("node_modules/alias".into(), LockEntry { meta: alias, dev: false, optional: false });
        l.root.workspaces.insert("packages/w".into());
        let w = PackageMeta {
            name: "@s/w".into(),
            version: "0.3.0".into(),
            deps: [("a".to_string(), "workspace:*".to_string())].into(),
            dev: [("t".to_string(), "^2".to_string())].into(),
            link: Some("packages/w".into()),
            ..Default::default()
        };
        l.packages.insert("node_modules/@s/w".into(), LockEntry { meta: w, dev: false, optional: false });
        l
    }

    #[test]
    fn roundtrips_exactly() {
        let l = sample();
        let text = l.render();
        let back = Lock::parse(&text).unwrap();
        assert_eq!(back, l);
        assert_eq!(back.render(), text);
    }

    #[test]
    fn rendering_is_deterministic_and_sorted() {
        let l = sample();
        let again = Lock::parse(&l.render()).unwrap();
        assert_eq!(l.render(), again.render());
        let text = l.render();
        let a = text.find("\"node_modules/@s/t\"").unwrap();
        let b = text.find("\"node_modules/a\"").unwrap();
        let c = text.find("\"node_modules/a/node_modules/b\"").unwrap();
        assert!(a < b && b < c);
        assert!(text.ends_with("}\n"));
        assert!(text.contains("\"name\": \"real\""));
    }

    #[test]
    fn reads_npm_package_lock_v3() {
        let text = r#"{
          "name": "demo", "version": "1.0.0", "lockfileVersion": 3, "requires": true,
          "packages": {
            "": {"name":"demo","version":"1.0.0","dependencies":{"left-pad":"^1.3.0"},"devDependencies":{"tiny":"*"}},
            "node_modules/left-pad": {"version":"1.3.0","resolved":"https://registry.npmjs.org/left-pad/-/left-pad-1.3.0.tgz","integrity":"sha512-XI5MPzVNApjAyhQzphX8BkmKsKUxD4LdyK24iZeQGinBN9yTQT3bFlCBy/aVx2HrNcqQGsdot8ghrjyrvMCoEA==","deprecated":"no longer maintained","engines":{"node":">=0.4"}},
            "node_modules/tiny": {"version":"0.1.0","resolved":"https://registry.npmjs.org/tiny/-/tiny-0.1.0.tgz","dev":true},
            "node_modules/local": {"resolved":"packages/local","link":true},
            "packages/local": {"version":"1.0.0"},
            "node_modules/bundled": {"version":"1.0.0","inBundle":true}
          }
        }"#;
        let l = Lock::parse(text).unwrap();
        assert_eq!(l.root.deps["left-pad"], "^1.3.0");
        assert_eq!(l.root.dev["tiny"], "*");
        assert_eq!(l.packages.len(), 3);
        assert_eq!(l.packages["node_modules/local"].meta.link.as_deref(), Some("packages/local"));
        let lp = &l.packages["node_modules/left-pad"];
        assert_eq!(lp.meta.version, "1.3.0");
        assert!(lp.meta.integrity.as_ref().unwrap().starts_with("sha512-"));
        assert!(l.packages["node_modules/tiny"].dev);
    }

    #[test]
    fn rejects_v1_lockfiles() {
        assert!(Lock::parse(r#"{"lockfileVersion":1,"dependencies":{}}"#).is_err());
        assert!(Lock::parse("not json").is_err());
    }
}
