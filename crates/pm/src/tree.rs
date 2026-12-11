use crate::manifest::Requirements;
use crate::meta::PackageMeta;
use crate::semver::Version;
use crate::spec::{self, Spec, Want};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub fn node_key(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        format!("node_modules/{name}")
    } else {
        format!("{dir}/node_modules/{name}")
    }
}

pub fn chain(from: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    if from.is_empty() {
        return out;
    }
    let marker = "/node_modules/";
    let mut start = 0;
    while let Some(i) = from[start..].find(marker) {
        let at = start + i;
        out.push(from[..at].to_string());
        start = at + 1;
    }
    out.push(from.to_string());
    out
}

pub fn in_subtree(path: &str, dir: &str) -> bool {
    dir.is_empty() || path == dir || path.starts_with(&format!("{dir}/node_modules/"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeKind {
    Prod,
    Dev,
    Optional,
    Peer,
}

#[derive(Clone, Debug)]
pub struct Edge {
    pub from: String,
    pub key: String,
    pub spec: String,
    pub kind: EdgeKind,
    pub to: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Tree {
    pub nodes: BTreeMap<String, PackageMeta>,
}

#[derive(Clone, Debug, Default)]
pub struct Analysis {
    pub dev: BTreeSet<String>,
    pub optional: BTreeSet<String>,
    pub install: BTreeSet<String>,
}

pub fn requirement_edges(m: &PackageMeta) -> Vec<(String, String, EdgeKind)> {
    let mut v: Vec<(String, String, EdgeKind)> = Vec::new();
    for (k, s) in &m.deps {
        v.push((k.clone(), s.clone(), EdgeKind::Prod));
    }
    for (k, s) in &m.optional {
        v.push((k.clone(), s.clone(), EdgeKind::Optional));
    }
    if m.link.is_some() {
        for (k, s) in &m.dev {
            v.push((k.clone(), s.clone(), EdgeKind::Dev));
        }
    }
    for (k, s) in &m.peers {
        if !m.peers_optional.contains(k) && !m.deps.contains_key(k) && !m.optional.contains_key(k) {
            v.push((k.clone(), s.clone(), EdgeKind::Peer));
        }
    }
    v
}

impl Tree {
    pub fn find(&self, from: &str, key: &str) -> Option<String> {
        for d in chain(from).iter().rev() {
            let p = node_key(d, key);
            if self.nodes.contains_key(&p) {
                return Some(p);
            }
        }
        None
    }

    pub fn edges(&self, root: &Requirements) -> Vec<Edge> {
        let mut out = Vec::new();
        let mut push = |from: &str, key: &str, spec: &str, kind: EdgeKind| {
            out.push(Edge { from: from.to_string(), key: key.to_string(), spec: spec.to_string(), kind, to: self.find(from, key) });
        };
        for (k, s) in &root.deps {
            push("", k, s, EdgeKind::Prod);
        }
        for (k, s) in &root.dev {
            push("", k, s, EdgeKind::Dev);
        }
        for (k, s) in &root.optional {
            push("", k, s, EdgeKind::Optional);
        }
        for (path, m) in &self.nodes {
            if m.link.is_some() && !path.contains("/node_modules/") {
                push("", crate::lock::dir_name(path), "workspace:*", EdgeKind::Prod);
            }
        }
        for (path, m) in &self.nodes {
            for (k, s, kind) in requirement_edges(m) {
                push(path, &k, &s, kind);
            }
        }
        out
    }

    pub fn validate(&self, root: &Requirements) -> Result<(), String> {
        for e in self.edges(root) {
            let Some(to) = &e.to else {
                if matches!(e.kind, EdgeKind::Optional | EdgeKind::Peer) {
                    continue;
                }
                return Err(format!("`{}` needs `{}` but it is not in the lockfile", display_from(&e.from), e.key));
            };
            let node = &self.nodes[to];
            if let Spec::Workspace(_) = spec::parse(&e.spec) {
                if node.link.is_none() {
                    return Err(format!("`{}` wants the workspace `{}` but the lockfile has a registry copy", display_from(&e.from), e.key));
                }
                continue;
            }
            if let Spec::Registry { alias_of, want: Want::Range(r) } = spec::parse(&e.spec) {
                let name_ok = alias_of.map(|n| n == node.name).unwrap_or(true) || e.key == node.name;
                let ver_ok = Version::parse(&node.version).map(|v| r.satisfies(&v)).unwrap_or(false);
                if !name_ok || (!ver_ok && e.kind != EdgeKind::Peer) {
                    return Err(format!("`{}` wants `{}@{}` but the lockfile has {}", display_from(&e.from), e.key, e.spec, node.version));
                }
            }
        }
        Ok(())
    }

    pub fn analyze(&self, root: &Requirements, production: bool) -> Analysis {
        let edges = self.edges(root);
        let mut by_from: BTreeMap<&str, Vec<&Edge>> = BTreeMap::new();
        for e in &edges {
            by_from.entry(e.from.as_str()).or_default().push(e);
        }
        let reach = |follow: &dyn Fn(&Edge) -> bool| -> BTreeSet<String> {
            let mut seen = BTreeSet::new();
            let mut q: VecDeque<&str> = VecDeque::new();
            q.push_back("");
            while let Some(p) = q.pop_front() {
                for e in by_from.get(p).map(|v| v.as_slice()).unwrap_or(&[]) {
                    if !follow(e) {
                        continue;
                    }
                    if let Some(to) = &e.to {
                        if seen.insert(to.clone()) {
                            q.push_back(to.as_str());
                        }
                    }
                }
            }
            seen
        };
        let non_dev = reach(&|e| e.kind != EdgeKind::Dev);
        let non_optional = reach(&|e| e.kind != EdgeKind::Optional);
        let dev: BTreeSet<String> = self.nodes.keys().filter(|p| !non_dev.contains(*p)).cloned().collect();
        let optional: BTreeSet<String> = self.nodes.keys().filter(|p| !non_optional.contains(*p)).cloned().collect();
        let mut install = BTreeSet::new();
        let mut q: VecDeque<String> = VecDeque::new();
        q.push_back(String::new());
        let mut visited: BTreeSet<String> = BTreeSet::new();
        while let Some(p) = q.pop_front() {
            for e in by_from.get(p.as_str()).map(|v| v.as_slice()).unwrap_or(&[]) {
                if production && e.kind == EdgeKind::Dev {
                    continue;
                }
                let Some(to) = &e.to else { continue };
                let node = &self.nodes[to];
                if !node.supports_platform() && (e.kind == EdgeKind::Optional || optional.contains(to)) {
                    continue;
                }
                install.insert(to.clone());
                if visited.insert(to.clone()) {
                    q.push_back(to.clone());
                }
            }
        }
        Analysis { dev, optional, install }
    }
}

fn display_from(from: &str) -> String {
    if from.is_empty() {
        "package.json".to_string()
    } else {
        crate::lock::dir_name(from).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkg(name: &str, version: &str, deps: &[(&str, &str)]) -> PackageMeta {
        PackageMeta {
            name: name.into(),
            version: version.into(),
            tarball: format!("https://r/{name}-{version}.tgz"),
            deps: deps.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn chains_follow_nesting() {
        assert_eq!(chain(""), vec![""]);
        assert_eq!(chain("node_modules/a"), vec!["", "node_modules/a"]);
        assert_eq!(chain("node_modules/@s/a/node_modules/b"), vec!["", "node_modules/@s/a", "node_modules/@s/a/node_modules/b"]);
    }

    #[test]
    fn find_walks_up() {
        let mut t = Tree::default();
        t.nodes.insert("node_modules/x".into(), pkg("x", "1.0.0", &[]));
        t.nodes.insert("node_modules/a".into(), pkg("a", "1.0.0", &[]));
        t.nodes.insert("node_modules/a/node_modules/x".into(), pkg("x", "2.0.0", &[]));
        assert_eq!(t.find("node_modules/a", "x").unwrap(), "node_modules/a/node_modules/x");
        assert_eq!(t.find("node_modules/other", "x").unwrap(), "node_modules/x");
        assert!(t.find("node_modules/a", "nope").is_none());
    }

    #[test]
    fn analysis_marks_dev_optional_and_platform() {
        let mut t = Tree::default();
        t.nodes.insert("node_modules/app".into(), pkg("app", "1.0.0", &[("shared", "^1")]));
        t.nodes.insert("node_modules/shared".into(), pkg("shared", "1.2.0", &[]));
        t.nodes.insert("node_modules/tool".into(), pkg("tool", "1.0.0", &[("tool-dep", "*")]));
        t.nodes.insert("node_modules/tool-dep".into(), pkg("tool-dep", "1.0.0", &[]));
        let mut native = pkg("native", "1.0.0", &[]);
        native.os = vec!["definitely-not-an-os".into()];
        t.nodes.insert("node_modules/native".into(), native);
        let mut root = Requirements::default();
        root.deps.insert("app".into(), "^1".into());
        root.dev.insert("tool".into(), "*".into());
        root.optional.insert("native".into(), "*".into());
        let a = t.analyze(&root, false);
        assert!(a.dev.contains("node_modules/tool") && a.dev.contains("node_modules/tool-dep"));
        assert!(!a.dev.contains("node_modules/shared"));
        assert!(a.optional.contains("node_modules/native"));
        assert!(!a.install.contains("node_modules/native"));
        assert!(a.install.contains("node_modules/tool-dep"));
        let p = t.analyze(&root, true);
        assert!(!p.install.contains("node_modules/tool"));
        assert!(p.install.contains("node_modules/shared"));
    }

    #[test]
    fn validate_flags_stale_lock() {
        let mut t = Tree::default();
        t.nodes.insert("node_modules/a".into(), pkg("a", "1.5.0", &[]));
        let mut root = Requirements::default();
        root.deps.insert("a".into(), "^1.0.0".into());
        assert!(t.validate(&root).is_ok());
        root.deps.insert("a".into(), "^2.0.0".into());
        assert!(t.validate(&root).is_err());
        root.deps.insert("a".into(), "^1.0.0".into());
        root.deps.insert("missing".into(), "*".into());
        assert!(t.validate(&root).unwrap_err().contains("missing"));
    }
}
