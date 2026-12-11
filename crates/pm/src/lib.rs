pub mod cache;
pub mod extract;
pub mod install;
pub mod integrity;
pub mod json;
pub mod lock;
pub mod manifest;
pub mod meta;
pub mod registry;
pub mod resolve;
pub mod semver;
pub mod settings;
pub mod spec;
pub mod tree;
pub mod workspace;

use anyhow::{anyhow, bail, Context, Result};
use lock::{Lock, LockEntry};
use manifest::{DepKind, Manifest, Requirements};
use registry::Registry;
use resolve::{Refresh, Resolver};
use semver::Version;
use spec::{Spec, Want};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tree::{node_key, Tree};

pub use settings::Settings;

pub const LOCK_FILE: &str = "overture.lock";
pub const NPM_LOCK_FILE: &str = "package-lock.json";

pub use workspace::Member;

pub trait Reporter: Sync {
    fn step(&self, label: &str, what: &str);
    fn note(&self, msg: &str);
    fn warn(&self, msg: &str);
}

pub struct Project {
    pub root: PathBuf,
    pub settings: Settings,
    pub member: Option<String>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Flags {
    pub production: bool,
    pub frozen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub name: String,
    pub from: Option<String>,
    pub to: Option<String>,
}

#[derive(Debug, Default)]
pub struct Summary {
    pub total: usize,
    pub installed: usize,
    pub removed: usize,
    pub lock_written: bool,
    pub changes: Vec<Change>,
    pub scripts_skipped: Vec<String>,
    pub bytes: u64,
    pub elapsed: Duration,
    pub linked: usize,
    pub workspaces: usize,
}

impl Summary {
    pub fn is_noop(&self) -> bool {
        self.installed == 0 && self.removed == 0 && !self.lock_written
    }
}

pub fn find_root(start: &Path) -> Option<PathBuf> {
    let mut dir = Some(start);
    while let Some(d) = dir {
        if d.join("package.json").is_file() {
            return Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    None
}

pub fn locate(start: &Path) -> Option<(PathBuf, Option<String>)> {
    workspace::find_root(start)
}

fn context(p: &Project, edited: Option<&Manifest>) -> Result<(Requirements, Vec<Member>)> {
    let root_path = p.root.join("package.json");
    let root_text = match (&p.member, edited) {
        (None, Some(m)) => m.render(),
        _ => std::fs::read_to_string(&root_path).with_context(|| format!("cannot read {}", root_path.display()))?,
    };
    let root_v: serde_json::Value = serde_json::from_str(&root_text).with_context(|| format!("{} is not valid JSON", root_path.display()))?;
    let mut reqs = match (&p.member, edited) {
        (None, Some(m)) => m.requirements(),
        _ => Manifest::load(&root_path)?.requirements(),
    };
    let member_v = match (&p.member, edited) {
        (Some(rel), Some(m)) => Some((rel.clone(), serde_json::from_str::<serde_json::Value>(&m.render())?)),
        _ => None,
    };
    let members = workspace::discover_with(&p.root, &root_v, member_v.as_ref().map(|(r, v)| (r.as_str(), v)))?;
    reqs.workspaces = members.iter().map(|m| m.path.clone()).collect();
    Ok((reqs, members))
}

fn target_manifest(p: &Project, create: bool) -> Result<Manifest> {
    let dir = match &p.member {
        Some(rel) => p.root.join(rel),
        None => p.root.clone(),
    };
    let path = dir.join("package.json");
    if path.is_file() {
        return Manifest::load(&path);
    }
    if !create {
        bail!("no package.json in {} (run `overture init` or `overture add <package>` first)", dir.display());
    }
    let name = dir.file_name().map(|n| n.to_string_lossy().to_lowercase().replace(' ', "-")).filter(|n| !n.is_empty()).unwrap_or_else(|| "app".to_string());
    Ok(Manifest::create(&path, &name))
}

pub fn members(root: &Path) -> Result<Vec<Member>> {
    workspace::discover(root)
}

fn load_lock(root: &Path, rep: &dyn Reporter) -> Option<Lock> {
    for (file, label) in [(LOCK_FILE, LOCK_FILE), (NPM_LOCK_FILE, NPM_LOCK_FILE)] {
        let path = root.join(file);
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        match Lock::parse(&text) {
            Ok(l) => {
                if file == NPM_LOCK_FILE {
                    rep.note(&format!("starting from {label} and saving the result to {LOCK_FILE}"));
                }
                return Some(l);
            }
            Err(e) => rep.warn(&format!("ignoring {label}: {e}")),
        }
    }
    None
}

fn tree_of(lock: &Lock) -> Tree {
    Tree { nodes: lock.packages.iter().map(|(p, e)| (p.clone(), e.meta.clone())).collect() }
}

struct Plan {
    tree: Tree,
    old: Tree,
}

fn plan(root: &Path, reg: &Registry, reqs: &Requirements, members: &[Member], refresh: Refresh, frozen: bool, rep: &dyn Reporter) -> Result<Plan> {
    let old_lock = load_lock(root, rep);
    let mut old = old_lock.as_ref().map(tree_of).unwrap_or_default();
    old.nodes.retain(|_, m| m.link.is_none());
    for m in members {
        old.nodes.insert(m.key(), m.meta.clone());
    }
    let verdict: std::result::Result<(), String> = match &old_lock {
        None => Err("there is no lockfile".to_string()),
        Some(_) if !matches!(refresh, Refresh::None) => Err("an update was requested".to_string()),
        Some(l) if l.root != *reqs => Err("package.json changed since the lockfile was written".to_string()),
        Some(_) => old.validate(reqs),
    };
    let tree = match verdict {
        Ok(()) => old.clone(),
        Err(why) => {
            if frozen {
                bail!("the lockfile is out of date ({why}), run `overture install` without --frozen to refresh it");
            }
            rep.step("resolve", &format!("{} direct dependenc{}", reqs.all_names().len(), if reqs.all_names().len() == 1 { "y" } else { "ies" }));
            overture_base::progress::phase("resolve", "packages", 0);
            let metas: Vec<_> = members.iter().map(|m| m.meta.clone()).collect();
            let (t, warnings) = Resolver::new(reg, &old, refresh).with_workspaces(metas).resolve(reqs)?;
            for w in warnings {
                rep.warn(&w);
            }
            t
        }
    };
    Ok(Plan { tree, old })
}

fn apply(root: &Path, reg: &Registry, reqs: &Requirements, plan: &Plan, flags: Flags, rep: &dyn Reporter, started: Instant) -> Result<Summary> {
    let full = plan.tree.analyze(reqs, false);
    let analysis = plan.tree.analyze(reqs, flags.production);
    let lock = Lock {
        root: reqs.clone(),
        packages: plan
            .tree
            .nodes
            .iter()
            .map(|(p, m)| (p.clone(), LockEntry { meta: m.clone(), dev: full.dev.contains(p), optional: full.optional.contains(p) }))
            .collect(),
    };
    let text = lock.render();
    let path = root.join(LOCK_FILE);
    let mut lock_written = false;
    if !flags.frozen && std::fs::read_to_string(&path).map(|t| t != text).unwrap_or(true) {
        std::fs::write(&path, &text).with_context(|| format!("cannot write {}", path.display()))?;
        lock_written = true;
    }
    let out = install::materialize(root, &plan.tree, &analysis, reg, rep)?;
    let mut changes = Vec::new();
    let names: BTreeSet<String> = reqs.all_names().into_iter().cloned().collect();
    for n in names {
        let key = node_key("", &n);
        let from = plan.old.nodes.get(&key).map(|m| m.version.clone());
        let to = plan.tree.nodes.get(&key).map(|m| m.version.clone());
        if from != to {
            changes.push(Change { name: n, from, to });
        }
    }
    Ok(Summary {
        total: analysis.install.len(),
        installed: out.installed.len(),
        removed: out.removed,
        lock_written,
        changes,
        scripts_skipped: out.scripts_skipped,
        bytes: out.bytes,
        elapsed: started.elapsed(),
        linked: out.linked.len(),
        workspaces: reqs.workspaces.len(),
    })
}

fn registry_for(p: &Project) -> Registry {
    Registry::new(settings::Config::resolve(&p.root, &p.settings))
}

fn load_manifest(p: &Project) -> Result<Manifest> {
    let path = p.root.join("package.json");
    if !path.is_file() {
        bail!("no package.json in {} (run `overture init` or `overture add <package>` first)", p.root.display());
    }
    Manifest::load(&path)
}

pub fn install(p: &Project, flags: Flags, rep: &dyn Reporter) -> Result<Summary> {
    let started = Instant::now();
    load_manifest(p)?;
    let (reqs, members) = context(p, None)?;
    let reg = registry_for(p);
    let plan = plan(&p.root, &reg, &reqs, &members, Refresh::None, flags.frozen, rep)?;
    apply(&p.root, &reg, &reqs, &plan, flags, rep, started)
}

#[derive(Debug)]
pub struct Added {
    pub name: String,
    pub range: String,
    pub version: String,
}

fn saved_range(name: &str, given: Option<&str>, reg: &Registry) -> Result<String> {
    let pk = reg.packument(name)?;
    let latest = || -> Result<Version> {
        let from_tag = pk.tags.get("latest").and_then(|t| Version::parse(t));
        from_tag.or_else(|| semver::Range::any().max_satisfying(pk.versions.keys()).cloned()).ok_or_else(|| anyhow!("`{name}` has no published versions"))
    };
    match given {
        None => Ok(format!("^{}", latest()?)),
        Some(g) => match spec::parse(g) {
            Spec::Registry { alias_of: Some(_), .. } => Ok(g.to_string()),
            Spec::Registry { want: Want::Tag(t), .. } => {
                let v = pk.tags.get(&t).ok_or_else(|| anyhow!("`{name}` has no dist-tag `{t}` (available tags: {})", pk.tags.keys().cloned().collect::<Vec<_>>().join(", ")))?;
                let ver = Version::parse(v).ok_or_else(|| anyhow!("`{name}` tag `{t}` points at `{v}`"))?;
                Ok(format!("^{ver}"))
            }
            Spec::Registry { want: Want::Range(r), .. } => {
                if let Some(v) = Version::parse(g) {
                    if pk.versions.contains_key(&v) {
                        return Ok(v.to_string());
                    }
                    bail!("`{name}` has no version {v}");
                }
                if r.max_satisfying(pk.versions.keys()).is_none() {
                    let latest = pk.tags.get("latest").map(|l| format!(" (latest is {l})")).unwrap_or_default();
                    bail!("no version of `{name}` satisfies `{g}`{latest}");
                }
                Ok(g.to_string())
            }
            Spec::Workspace(_) => Ok(g.to_string()),
            Spec::Unsupported(s) => bail!("`{s}` is a git, file or URL dependency, which the package manager cannot install yet"),
        },
    }
}

pub fn add(p: &Project, specs: &[String], kind: DepKind, flags: Flags, rep: &dyn Reporter) -> Result<(Summary, Vec<Added>)> {
    let started = Instant::now();
    if specs.is_empty() {
        bail!("name at least one package to add, e.g. `overture add discord.js`");
    }
    let mut manifest = target_manifest(p, true)?;
    let reg = registry_for(p);
    let local: BTreeSet<String> = if p.root.join("package.json").is_file() { workspace::discover(&p.root)?.into_iter().map(|m| m.name).collect() } else { BTreeSet::new() };
    let mut names = BTreeSet::new();
    let mut wanted = Vec::new();
    overture_base::progress::phase("resolve", "packages", 0);
    for s in specs {
        let (name, given) = spec::split_name_spec(s);
        if name.is_empty() {
            bail!("`{s}` is not a package name");
        }
        if manifest.name() == Some(name.as_str()) {
            bail!("`{name}` cannot depend on itself");
        }
        rep.step("add", s);
        if given.as_deref().is_some_and(|g| g.starts_with("workspace:")) && !local.contains(&name) {
            bail!("`{name}` is not a workspace of this project");
        }
        let range = if local.contains(&name) && given.as_deref().map(|g| g.starts_with("workspace:")).unwrap_or(true) {
            given.clone().unwrap_or_else(|| "workspace:*".to_string())
        } else {
            saved_range(&name, given.as_deref(), &reg).with_context(|| format!("cannot add `{s}`"))?
        };
        manifest.set_dep(kind, &name, &range);
        names.insert(name.clone());
        wanted.push((name, range));
    }
    let (reqs, members) = context(p, Some(&manifest))?;
    let plan = plan(&p.root, &reg, &reqs, &members, Refresh::Names(names), flags.frozen, rep)?;
    let summary = apply(&p.root, &reg, &reqs, &plan, flags, rep, started)?;
    manifest.save()?;
    let added = wanted
        .into_iter()
        .map(|(name, range)| {
            let version = plan.tree.nodes.get(&node_key("", &name)).map(|m| m.version.clone()).unwrap_or_default();
            Added { name, range, version }
        })
        .collect();
    Ok((summary, added))
}

pub fn remove(p: &Project, names: &[String], flags: Flags, rep: &dyn Reporter) -> Result<Summary> {
    let started = Instant::now();
    if names.is_empty() {
        bail!("name at least one package to remove, e.g. `overture remove left-pad`");
    }
    let mut manifest = target_manifest(p, false)?;
    for n in names {
        if !manifest.remove_dep(n) {
            bail!("`{n}` is not a dependency in {}", manifest.path.display());
        }
    }
    let (reqs, members) = context(p, Some(&manifest))?;
    let reg = registry_for(p);
    let plan = plan(&p.root, &reg, &reqs, &members, Refresh::None, flags.frozen, rep)?;
    let summary = apply(&p.root, &reg, &reqs, &plan, flags, rep, started)?;
    manifest.save()?;
    Ok(summary)
}

pub fn update(p: &Project, names: &[String], flags: Flags, rep: &dyn Reporter) -> Result<Summary> {
    let started = Instant::now();
    let mut manifest = target_manifest(p, false)?;
    let reqs = manifest.requirements();
    for n in names {
        if !reqs.all_names().iter().any(|x| *x == n) && !p.root.join("node_modules").join(n).is_dir() {
            bail!("`{n}` is not installed");
        }
    }
    let refresh = if names.is_empty() { Refresh::All } else { Refresh::Names(names.iter().cloned().collect()) };
    let reg = registry_for(p);
    let (root_reqs, members) = context(p, Some(&manifest))?;
    let plan = plan(&p.root, &reg, &root_reqs, &members, refresh, flags.frozen, rep)?;
    let mut edited = false;
    for (kind, map) in [(DepKind::Prod, &reqs.deps), (DepKind::Dev, &reqs.dev), (DepKind::Optional, &reqs.optional)] {
        for (n, range) in map {
            if !(names.is_empty() || names.contains(n)) {
                continue;
            }
            let Some(prefix) = ["^", "~"].iter().find(|x| range.starts_with(**x)) else { continue };
            let Some(m) = plan.tree.nodes.get(&node_key("", n)) else { continue };
            let Some(new) = Version::parse(&m.version) else { continue };
            let Some(old) = Version::parse(&range[1..]) else { continue };
            if new > old {
                manifest.set_dep(kind, n, &format!("{prefix}{new}"));
                edited = true;
            }
        }
    }
    let (reqs, _) = context(p, Some(&manifest))?;
    let summary = apply(&p.root, &reg, &reqs, &plan, flags, rep, started)?;
    if edited {
        manifest.save()?;
    }
    Ok(summary)
}
