use crate::manifest::Requirements;
use crate::meta::PackageMeta;
use crate::registry::Registry;
use crate::semver::Version;
use crate::spec::{self, Spec, Want};
use crate::tree::{chain, in_subtree, node_key, requirement_edges, EdgeKind, Tree};
use anyhow::{anyhow, bail, Result};
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Debug, Default)]
pub enum Refresh {
    #[default]
    None,
    All,
    Names(BTreeSet<String>),
}

struct Req {
    from: String,
    key: String,
    spec: String,
    kind: EdgeKind,
}

pub struct Resolver<'a> {
    reg: &'a Registry,
    preferred: HashMap<String, Vec<PackageMeta>>,
    refresh: Refresh,
    tree: Tree,
    edges: HashMap<String, Vec<(String, String)>>,
    members: Vec<PackageMeta>,
    pub warnings: Vec<String>,
}

impl<'a> Resolver<'a> {
    pub fn new(reg: &'a Registry, preferred: &Tree, refresh: Refresh) -> Resolver<'a> {
        let mut map: HashMap<String, Vec<PackageMeta>> = HashMap::new();
        for m in preferred.nodes.values() {
            map.entry(m.name.clone()).or_default().push(m.clone());
        }
        Resolver { reg, preferred: map, refresh, tree: Tree::default(), edges: HashMap::new(), members: vec![], warnings: vec![] }
    }

    pub fn with_workspaces(mut self, members: Vec<PackageMeta>) -> Self {
        self.members = members;
        self
    }

    fn prefs(&self, name: &str) -> Option<&Vec<PackageMeta>> {
        match &self.refresh {
            Refresh::All => None,
            Refresh::Names(n) if n.contains(name) => None,
            _ => self.preferred.get(name),
        }
    }

    fn locked_pick(&self, name: &str, want: &Want) -> Option<PackageMeta> {
        let Want::Range(r) = want else { return None };
        self.prefs(name)?
            .iter()
            .filter_map(|m| m.parsed_version().map(|v| (v, m)))
            .filter(|(v, _)| r.satisfies(v))
            .max_by(|a, b| a.0.cmp(&b.0))
            .map(|(_, m)| m.clone())
    }

    fn pick(&self, name: &str, want: &Want) -> Result<PackageMeta> {
        if let Some(m) = self.locked_pick(name, want) {
            return Ok(m);
        }
        let p = self.reg.packument(name)?;
        match want {
            Want::Tag(t) => {
                let v = p.tags.get(t).ok_or_else(|| anyhow!("`{name}` has no dist-tag `{t}` (available tags: {})", p.tags.keys().cloned().collect::<Vec<_>>().join(", ")))?;
                let ver = Version::parse(v).ok_or_else(|| anyhow!("`{name}` tag `{t}` points at `{v}`, which is not a version"))?;
                p.versions.get(&ver).cloned().ok_or_else(|| anyhow!("`{name}` tag `{t}` points at {v}, which is not published"))
            }
            Want::Range(r) => {
                if let Some(lv) = p.tags.get("latest").and_then(|l| Version::parse(l)) {
                    if r.satisfies(&lv) {
                        if let Some(m) = p.versions.get(&lv) {
                            return Ok(m.clone());
                        }
                    }
                }
                match r.max_satisfying(p.versions.keys()) {
                    Some(v) => Ok(p.versions[v].clone()),
                    None => {
                        let latest = p.tags.get("latest").map(|l| format!(" (latest is {l})")).unwrap_or_default();
                        Err(anyhow!("no version of `{name}` satisfies `{}`{latest}", r.as_str()))
                    }
                }
            }
        }
    }

    fn needs_packument(&self, key: &str, spec_text: &str) -> Option<String> {
        match spec::parse(spec_text) {
            Spec::Registry { alias_of, want } => {
                let name = alias_of.unwrap_or_else(|| key.to_string());
                if self.locked_pick(&name, &want).is_some() {
                    None
                } else {
                    Some(name)
                }
            }
            Spec::Workspace(_) | Spec::Unsupported(_) => None,
        }
    }

    pub fn resolve(mut self, root: &Requirements) -> Result<(Tree, Vec<String>)> {
        let mut queue: Vec<Req> = Vec::new();
        for m in std::mem::take(&mut self.members) {
            let key = node_key("", &m.name);
            for (k, s, kind) in requirement_edges(&m) {
                queue.push(Req { from: key.clone(), key: k, spec: s, kind });
            }
            self.tree.nodes.insert(key, m);
        }
        for (m, kind) in [(&root.deps, EdgeKind::Prod), (&root.dev, EdgeKind::Dev), (&root.optional, EdgeKind::Optional)] {
            for (k, s) in m {
                queue.push(Req { from: String::new(), key: k.clone(), spec: s.clone(), kind });
            }
        }
        while !queue.is_empty() {
            let names: Vec<String> = queue.iter().filter_map(|r| self.needs_packument(&r.key, &r.spec)).collect();
            self.reg.prefetch(&names);
            let mut next = Vec::new();
            for req in queue {
                match self.place(&req) {
                    Ok(Some(path)) => {
                        let meta = &self.tree.nodes[&path];
                        for (k, s, kind) in requirement_edges(meta) {
                            next.push(Req { from: path.clone(), key: k, spec: s, kind });
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        if matches!(req.kind, EdgeKind::Optional | EdgeKind::Peer) {
                            let who = if req.from.is_empty() { "package.json".to_string() } else { crate::lock::dir_name(&req.from).to_string() };
                            let label = if req.kind == EdgeKind::Peer { "peer" } else { "optional" };
                            self.warnings.push(format!("skipped {label} dependency `{}` of {who}: {e}", req.key));
                        } else {
                            let who = if req.from.is_empty() { String::new() } else { format!(" (required by {})", crate::lock::dir_name(&req.from)) };
                            return Err(e.context(format!("cannot resolve `{}@{}`{who}", req.key, req.spec)));
                        }
                    }
                }
            }
            queue = next;
        }
        Ok((self.tree, self.warnings))
    }

    fn record(&mut self, key: &str, from: &str, to: &str) {
        self.edges.entry(key.to_string()).or_default().push((from.to_string(), to.to_string()));
    }

    fn safe(&self, dir: &str, key: &str) -> bool {
        match self.edges.get(key) {
            None => true,
            Some(es) => es.iter().all(|(f, t)| !in_subtree(f, dir) || in_subtree(t, dir)),
        }
    }

    fn place(&mut self, req: &Req) -> Result<Option<String>> {
        let (real, want) = match spec::parse(&req.spec) {
            Spec::Registry { alias_of, want } => (alias_of.unwrap_or_else(|| req.key.clone()), want),
            Spec::Workspace(_) => {
                let key = node_key("", &req.key);
                match self.tree.nodes.get(&key) {
                    Some(n) if n.link.is_some() => {
                        self.record(&req.key, &req.from, &key);
                        return Ok(None);
                    }
                    _ => bail!("`{}` is not a workspace of this project", req.key),
                }
            }
            Spec::Unsupported(s) => bail!("`{s}` is a git, file or URL dependency, which the package manager cannot install yet"),
        };
        let path = chain(&req.from);
        let mut blocker: Option<usize> = None;
        let mut meta: Option<PackageMeta> = None;
        if let Want::Range(r) = &want {
            for (i, d) in path.iter().enumerate().rev() {
                let p = node_key(d, &req.key);
                if let Some(n) = self.tree.nodes.get(&p) {
                    if n.name == real && n.parsed_version().map(|v| r.satisfies(&v)).unwrap_or(false) {
                        self.record(&req.key, &req.from, &p);
                        return Ok(None);
                    }
                    blocker = Some(i);
                    break;
                }
            }
        }
        if meta.is_none() {
            meta = Some(self.pick(&real, &want)?);
        }
        let meta = meta.unwrap();
        if matches!(want, Want::Tag(_)) {
            for (i, d) in path.iter().enumerate().rev() {
                let p = node_key(d, &req.key);
                if let Some(n) = self.tree.nodes.get(&p) {
                    if n.name == meta.name && n.version == meta.version {
                        self.record(&req.key, &req.from, &p);
                        return Ok(None);
                    }
                    blocker = Some(i);
                    break;
                }
            }
        }
        let first = blocker.map(|b| b + 1).unwrap_or(0);
        if first >= path.len() {
            let existing = node_key(path.last().unwrap(), &req.key);
            self.warnings.push(format!("`{}` is required twice with conflicting ranges, keeping the first", req.key));
            self.record(&req.key, &req.from, &existing);
            return Ok(None);
        }
        let mut target = path.last().unwrap().clone();
        for d in &path[first..] {
            if self.safe(d, &req.key) {
                target = d.clone();
                break;
            }
        }
        let dest = node_key(&target, &req.key);
        self.tree.nodes.insert(dest.clone(), meta);
        self.record(&req.key, &req.from, &dest);
        Ok(Some(dest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::Packument;
    use crate::settings::{Config, Settings};
    use std::path::Path;

    fn version(name: &str, v: &str, deps: &[(&str, &str)]) -> PackageMeta {
        PackageMeta {
            name: name.into(),
            version: v.into(),
            tarball: format!("https://r/{name}-{v}.tgz"),
            deps: deps.iter().map(|(k, s)| (k.to_string(), s.to_string())).collect(),
            ..Default::default()
        }
    }

    fn registry(pkgs: &[(&str, &[(&str, &[(&str, &str)])], &str)]) -> Registry {
        let cfg = Config::resolve(Path::new("."), &Settings { offline: true, ..Default::default() });
        let reg = Registry::new(cfg);
        for (name, versions, latest) in pkgs {
            let mut p = Packument { name: name.to_string(), ..Default::default() };
            p.tags.insert("latest".into(), latest.to_string());
            for (v, deps) in versions.iter() {
                p.versions.insert(Version::parse(v).unwrap(), version(name, v, deps));
            }
            reg.seed(p);
        }
        reg
    }

    fn root(deps: &[(&str, &str)]) -> Requirements {
        let mut r = Requirements::default();
        for (k, v) in deps {
            r.deps.insert(k.to_string(), v.to_string());
        }
        r
    }

    fn solve(reg: &Registry, reqs: &Requirements) -> Tree {
        let (t, _) = Resolver::new(reg, &Tree::default(), Refresh::None).resolve(reqs).unwrap();
        t
    }

    #[test]
    fn hoists_shared_dependencies_to_the_root() {
        let reg = registry(&[
            ("app", &[("1.0.0", &[("lib", "^1"), ("util", "^2")])], "1.0.0"),
            ("lib", &[("1.4.0", &[("util", "^2")])], "1.4.0"),
            ("util", &[("2.0.0", &[]), ("2.3.0", &[])], "2.3.0"),
        ]);
        let t = solve(&reg, &root(&[("app", "^1")]));
        assert_eq!(t.nodes.keys().cloned().collect::<Vec<_>>(), ["node_modules/app", "node_modules/lib", "node_modules/util"]);
        assert_eq!(t.nodes["node_modules/util"].version, "2.3.0");
    }

    #[test]
    fn nests_conflicting_versions_under_the_requester() {
        let reg = registry(&[
            ("a", &[("1.0.0", &[("x", "^1")])], "1.0.0"),
            ("b", &[("1.0.0", &[("x", "^2")])], "1.0.0"),
            ("x", &[("1.1.0", &[]), ("2.1.0", &[])], "2.1.0"),
        ]);
        let t = solve(&reg, &root(&[("a", "*"), ("b", "*")]));
        assert_eq!(t.nodes["node_modules/x"].version, "1.1.0");
        assert_eq!(t.nodes["node_modules/b/node_modules/x"].version, "2.1.0");
        assert!(t.validate(&root(&[("a", "*"), ("b", "*")])).is_ok());
    }

    #[test]
    fn handles_cycles() {
        let reg = registry(&[("a", &[("1.0.0", &[("b", "*")])], "1.0.0"), ("b", &[("1.0.0", &[("a", "*")])], "1.0.0")]);
        let t = solve(&reg, &root(&[("a", "*")]));
        assert_eq!(t.nodes.len(), 2);
    }

    #[test]
    fn prefers_latest_tag_when_it_satisfies() {
        let reg = registry(&[("p", &[("1.0.0", &[]), ("1.5.0", &[]), ("1.9.0", &[])], "1.5.0")]);
        let t = solve(&reg, &root(&[("p", "^1")]));
        assert_eq!(t.nodes["node_modules/p"].version, "1.5.0");
    }

    #[test]
    fn honours_locked_versions_unless_refreshed() {
        let reg = registry(&[("p", &[("1.0.0", &[]), ("1.2.0", &[])], "1.2.0")]);
        let mut old = Tree::default();
        old.nodes.insert("node_modules/p".into(), version("p", "1.0.0", &[]));
        let r = root(&[("p", "^1")]);
        let (kept, _) = Resolver::new(&reg, &old, Refresh::None).resolve(&r).unwrap();
        assert_eq!(kept.nodes["node_modules/p"].version, "1.0.0");
        let names: BTreeSet<String> = ["p".to_string()].into();
        let (fresh, _) = Resolver::new(&reg, &old, Refresh::Names(names)).resolve(&r).unwrap();
        assert_eq!(fresh.nodes["node_modules/p"].version, "1.2.0");
        let (all, _) = Resolver::new(&reg, &old, Refresh::All).resolve(&r).unwrap();
        assert_eq!(all.nodes["node_modules/p"].version, "1.2.0");
    }

    #[test]
    fn missing_required_dependency_is_an_error_but_optional_is_not() {
        let reg = registry(&[("a", &[("1.0.0", &[])], "1.0.0")]);
        let err = Resolver::new(&reg, &Tree::default(), Refresh::None).resolve(&root(&[("a", "^9")])).err().unwrap();
        assert!(format!("{err:#}").contains("no version of `a` satisfies `^9`"));
        let mut r = Requirements::default();
        r.optional.insert("a".into(), "^9".into());
        let (t, warnings) = Resolver::new(&reg, &Tree::default(), Refresh::None).resolve(&r).unwrap();
        assert!(t.nodes.is_empty());
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn resolves_aliases_and_tags() {
        let reg = registry(&[("real", &[("2.0.0", &[]), ("3.0.0", &[])], "3.0.0")]);
        let mut r = Requirements::default();
        r.deps.insert("alias".into(), "npm:real@^2".into());
        r.deps.insert("real".into(), "latest".into());
        let (t, _) = Resolver::new(&reg, &Tree::default(), Refresh::None).resolve(&r).unwrap();
        assert_eq!(t.nodes["node_modules/alias"].name, "real");
        assert_eq!(t.nodes["node_modules/alias"].version, "2.0.0");
        assert_eq!(t.nodes["node_modules/real"].version, "3.0.0");
    }

    #[test]
    fn unsupported_specs_fail_clearly() {
        let reg = registry(&[]);
        let err = Resolver::new(&reg, &Tree::default(), Refresh::None).resolve(&root(&[("x", "github:a/b")])).err().unwrap();
        assert!(format!("{err:#}").contains("git, file or URL"));
    }

    #[test]
    fn peers_reuse_existing_copy() {
        let mut a = version("host", "1.0.0", &[]);
        a.peers.insert("react".into(), "^18".into());
        let cfg = Config::resolve(Path::new("."), &Settings { offline: true, ..Default::default() });
        let reg = Registry::new(cfg);
        let mut ph = Packument { name: "host".into(), ..Default::default() };
        ph.tags.insert("latest".into(), "1.0.0".into());
        ph.versions.insert(Version::new(1, 0, 0), a);
        reg.seed(ph);
        let mut pr = Packument { name: "react".into(), ..Default::default() };
        pr.tags.insert("latest".into(), "18.2.0".into());
        pr.versions.insert(Version::new(18, 2, 0), version("react", "18.2.0", &[]));
        pr.versions.insert(Version::new(17, 0, 0), version("react", "17.0.0", &[]));
        reg.seed(pr);
        let t = solve(&reg, &root(&[("host", "*"), ("react", "^17")]));
        assert_eq!(t.nodes["node_modules/react"].version, "17.0.0");
        assert_eq!(t.nodes["node_modules/host/node_modules/react"].version, "18.2.0");
    }
}
