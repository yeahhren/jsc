use crate::extract;
use crate::integrity::Integrity;
use crate::lock::dir_name;
use crate::meta::PackageMeta;
use crate::registry::Registry;
use crate::tree::{Analysis, Tree};
use crate::Reporter;
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

#[derive(Debug, Default)]
pub struct Outcome {
    pub installed: Vec<String>,
    pub linked: Vec<String>,
    pub removed: usize,
    pub scripts_run: Vec<String>,
    pub scripts_skipped: Vec<String>,
    pub bytes: u64,
}

pub fn par_map<T: Sync, R: Send>(items: &[T], workers: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let n = items.len();
    let slots: Mutex<Vec<Option<R>>> = Mutex::new((0..n).map(|_| None).collect());
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..workers.max(1).min(n.max(1)) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= n {
                    break;
                }
                let r = f(&items[i]);
                slots.lock().unwrap()[i] = Some(r);
            });
        }
    });
    slots.into_inner().unwrap().into_iter().map(|r| r.expect("worker finished")).collect()
}

fn depth(path: &str) -> usize {
    path.matches("node_modules/").count()
}

fn installed_version(dir: &Path) -> Option<(String, String)> {
    let text = fs::read_to_string(dir.join("package.json")).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    Some((v.get("name")?.as_str()?.to_string(), v.get("version")?.as_str()?.to_string()))
}

fn container_of(path: &str) -> &str {
    let i = path.rfind("node_modules/").unwrap_or(0);
    &path[..i + "node_modules".len()]
}

fn prune(dir: &Path, rel: &str, expected: &BTreeSet<String>, keep_bin: &BTreeSet<String>, removed: &mut usize) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        let path = e.path();
        if name == ".bin" {
            if !keep_bin.contains(rel) {
                let _ = fs::remove_dir_all(&path);
            }
            continue;
        }
        if name.starts_with('.') {
            if name.contains(".overture-tmp") {
                let _ = fs::remove_dir_all(&path);
            }
            continue;
        }
        if !path.is_dir() {
            continue;
        }
        if name.starts_with('@') {
            let Ok(sub) = fs::read_dir(&path) else { continue };
            let mut subs: Vec<_> = sub.flatten().collect();
            subs.sort_by_key(|e| e.file_name());
            for s in subs {
                let sname = s.file_name().to_string_lossy().to_string();
                if sname.starts_with('.') {
                    if sname.contains(".overture-tmp") {
                        let _ = fs::remove_dir_all(s.path());
                    }
                    continue;
                }
                prune_pkg(&s.path(), &format!("{rel}/{name}/{sname}"), expected, keep_bin, removed);
            }
            if fs::read_dir(&path).map(|mut r| r.next().is_none()).unwrap_or(false) {
                let _ = fs::remove_dir(&path);
            }
        } else {
            prune_pkg(&path, &format!("{rel}/{name}"), expected, keep_bin, removed);
        }
    }
}

fn prune_pkg(dir: &Path, rel: &str, expected: &BTreeSet<String>, keep_bin: &BTreeSet<String>, removed: &mut usize) {
    if crate::workspace::is_link(dir) && !expected.contains(rel) {
        if crate::workspace::unlink(dir) {
            *removed += 1;
        }
    } else if expected.contains(rel) {
        let nested = dir.join("node_modules");
        if nested.is_dir() {
            prune(&nested, &format!("{rel}/node_modules"), expected, keep_bin, removed);
        }
    } else if fs::remove_dir_all(dir).is_ok() {
        *removed += 1;
    }
}

fn is_js_bin(file: &Path, rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    if [".js", ".mjs", ".cjs", ".ts", ".mts", ".cts"].iter().any(|e| lower.ends_with(e)) {
        return true;
    }
    let mut head = [0u8; 128];
    let n = fs::File::open(file).and_then(|mut f| std::io::Read::read(&mut f, &mut head)).unwrap_or(0);
    let s = String::from_utf8_lossy(&head[..n]);
    s.starts_with("#!") && s.lines().next().map(|l| l.contains("node") || l.contains("bun")).unwrap_or(false)
}

fn shims(root: &Path, path: &str, meta: &PackageMeta) -> Vec<(String, String)> {
    let pkg = dir_name(path);
    let mut out = Vec::new();
    for (bin, rel) in &meta.bin {
        let file = root.join(path).join(rel);
        let js = is_js_bin(&file, rel);
        let target = format!("../{pkg}/{rel}");
        let sh = if js {
            format!("#!/bin/sh\nbasedir=$(dirname \"$0\")\nexec overture run \"$basedir/{target}\" \"$@\"\n")
        } else {
            format!("#!/bin/sh\nbasedir=$(dirname \"$0\")\nexec \"$basedir/{target}\" \"$@\"\n")
        };
        out.push((bin.clone(), sh));
        if cfg!(windows) {
            let win = target.replace('/', "\\");
            let cmd = if js {
                format!("@ECHO off\r\noverture run \"%~dp0\\{win}\" %*\r\n")
            } else {
                format!("@ECHO off\r\n\"%~dp0\\{win}\" %*\r\n")
            };
            out.push((format!("{bin}.cmd"), cmd));
        }
    }
    out
}

#[cfg(unix)]
fn make_executable(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o755));
}

#[cfg(not(unix))]
fn make_executable(_p: &Path) {}

fn sync_bin_dir(dir: &Path, want: &BTreeMap<String, String>) -> Result<()> {
    fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !want.contains_key(&name) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    for (name, content) in want {
        let p = dir.join(name);
        if fs::read_to_string(&p).map(|c| c == *content).unwrap_or(false) {
            continue;
        }
        fs::write(&p, content).with_context(|| format!("cannot write {}", p.display()))?;
        make_executable(&p);
    }
    Ok(())
}

fn bin_groups(root: &Path, tree: &Tree, install: &BTreeSet<String>) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut groups: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for p in install {
        let meta = &tree.nodes[p];
        if meta.bin.is_empty() {
            continue;
        }
        let g = groups.entry(container_of(p).to_string()).or_default();
        for (k, v) in shims(root, p, meta) {
            g.entry(k).or_insert(v);
        }
    }
    groups
}

fn script_env_path(root: &Path, pkg_dir: &Path) -> std::ffi::OsString {
    let mut dirs: Vec<PathBuf> = vec![pkg_dir.join("node_modules").join(".bin")];
    if let Some(parent) = pkg_dir.parent() {
        let nm = if parent.file_name().map(|n| n.to_string_lossy().starts_with('@')).unwrap_or(false) { parent.parent() } else { Some(parent) };
        if let Some(nm) = nm {
            dirs.push(nm.join(".bin"));
        }
    }
    dirs.push(root.join("node_modules").join(".bin"));
    if let Some(exe) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
        dirs.push(exe);
    }
    dirs.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    std::env::join_paths(dirs).unwrap_or_default()
}

fn lifecycle_scripts(dir: &Path) -> Vec<(String, String)> {
    let Ok(text) = fs::read_to_string(dir.join("package.json")) else { return vec![] };
    let Ok(v) = serde_json::from_str::<Value>(&text) else { return vec![] };
    let Some(s) = v.get("scripts").and_then(|s| s.as_object()) else { return vec![] };
    ["preinstall", "install", "postinstall"].iter().filter_map(|k| s.get(*k).and_then(|c| c.as_str()).map(|c| (k.to_string(), c.to_string()))).collect()
}

fn run_script(root: &Path, dir: &Path, meta: &PackageMeta, event: &str, command: &str) -> Result<()> {
    let mut cmd = if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.arg("/C").arg(command);
        c
    } else {
        let mut c = std::process::Command::new("sh");
        c.arg("-c").arg(command);
        c
    };
    let status = cmd
        .current_dir(dir)
        .env("PATH", script_env_path(root, dir))
        .env("INIT_CWD", root)
        .env("npm_package_name", &meta.name)
        .env("npm_package_version", &meta.version)
        .env("npm_lifecycle_event", event)
        .status()
        .with_context(|| format!("cannot start `{command}`"))?;
    if !status.success() {
        bail!("{event} script of {}@{} exited with {}", meta.name, meta.version, status.code().map(|c| c.to_string()).unwrap_or_else(|| "a signal".into()));
    }
    Ok(())
}

pub fn materialize(root: &Path, tree: &Tree, analysis: &Analysis, reg: &Registry, rep: &dyn Reporter) -> Result<Outcome> {
    let nm = root.join("node_modules");
    fs::create_dir_all(&nm).with_context(|| format!("cannot create {}", nm.display()))?;
    let mut out = Outcome::default();
    let groups = bin_groups(root, tree, &analysis.install);
    let keep_bin: BTreeSet<String> = groups.keys().cloned().collect();
    prune(&nm, "node_modules", &analysis.install, &keep_bin, &mut out.removed);

    let mut todo: Vec<String> = Vec::new();
    for p in &analysis.install {
        let meta = &tree.nodes[p];
        let ok = match &meta.link {
            Some(target) => crate::workspace::is_link_to(&root.join(p), &root.join(target)),
            None => !crate::workspace::is_link(&root.join(p)) && installed_version(&root.join(p)).map(|(n, v)| v == meta.version && (n == meta.name || dir_name(p) != meta.name)).unwrap_or(false),
        };
        if !ok {
            todo.push(p.clone());
        }
    }
    let replaced: Vec<String> = todo.clone();
    for p in &analysis.install {
        if !todo.contains(p) && replaced.iter().any(|a| p.starts_with(&format!("{a}/node_modules/"))) {
            todo.push(p.clone());
        }
    }
    todo.sort_by(|a, b| depth(a).cmp(&depth(b)).then_with(|| a.cmp(b)));

    if !todo.is_empty() {
        let fetch_n = todo.iter().filter(|p| tree.nodes[p.as_str()].link.is_none()).count();
        overture_base::progress::phase("download", "packages", fetch_n as u64);
        let fetched = par_map(&todo, reg.config.concurrency, |p| -> Result<PathBuf> {
            let meta = &tree.nodes[p];
            if meta.link.is_some() {
                return Ok(PathBuf::new());
            }
            let expected = meta.integrity.as_deref().and_then(Integrity::parse);
            let (file, _) = reg.fetch_tarball(&format!("{}@{}", meta.name, meta.version), &meta.tarball, expected.as_ref())?;
            overture_base::progress::item(&format!("{}@{}", meta.name, meta.version));
            overture_base::progress::advance(1);
            Ok(file)
        });
        let mut files: BTreeMap<String, PathBuf> = BTreeMap::new();
        for (p, r) in todo.iter().zip(fetched) {
            match r {
                Ok(f) => {
                    files.insert(p.clone(), f);
                }
                Err(e) => {
                    let optional = analysis.optional.contains(p);
                    if optional {
                        rep.warn(&format!("skipped optional {}: {e:#}", dir_name(p)));
                    } else {
                        return Err(e.context(format!("cannot install {}@{}", tree.nodes[p].name, tree.nodes[p].version)));
                    }
                }
            }
        }
        overture_base::progress::phase("extract", "packages", files.len() as u64);
        let mut waves: BTreeMap<usize, Vec<&String>> = BTreeMap::new();
        for p in files.keys() {
            waves.entry(depth(p)).or_default().push(p);
        }
        for (_, wave) in waves {
            let res = par_map(&wave, reg.config.concurrency, |p| -> Result<extract::Stats> {
                let dest = root.join(p.as_str());
                let meta = &tree.nodes[p.as_str()];
                if let Some(target) = &meta.link {
                    overture_base::progress::advance(1);
                    return crate::workspace::link(&dest, &root.join(target)).map(|_| extract::Stats::default());
                }
                let archive = &files[p.as_str()];
                let r = extract::extract_tgz(archive, &dest);
                overture_base::progress::item(&format!("{}@{}", meta.name, meta.version));
                overture_base::progress::advance(1);
                match r {
                    Ok(s) => Ok(s),
                    Err(e) => {
                        let _ = fs::remove_file(archive);
                        Err(e)
                    }
                }
            });
            for (p, r) in wave.iter().zip(res) {
                let stats = r.with_context(|| format!("cannot unpack {}@{}", tree.nodes[p.as_str()].name, tree.nodes[p.as_str()].version))?;
                out.bytes += stats.bytes;
                if tree.nodes[p.as_str()].link.is_some() {
                    out.linked.push((*p).clone());
                    continue;
                }
                let bundled = root.join(p.as_str()).join("node_modules");
                if bundled.is_dir() {
                    let _ = fs::remove_dir_all(&bundled);
                }
                out.installed.push((*p).clone());
            }
        }
    }

    for (container, files) in &groups {
        sync_bin_dir(&root.join(container).join(".bin"), files)?;
    }

    for p in &out.installed {
        let meta = &tree.nodes[p];
        if !meta.has_install_script {
            continue;
        }
        let dir = root.join(p);
        let scripts = lifecycle_scripts(&dir);
        if scripts.is_empty() {
            continue;
        }
        let label = format!("{}@{}", meta.name, meta.version);
        if !reg.config.is_trusted(&meta.name) {
            out.scripts_skipped.push(label);
            continue;
        }
        for (event, command) in scripts {
            overture_base::progress::phase("script", "", 0);
            overture_base::progress::item(&format!("{label} {event}"));
            match run_script(root, &dir, meta, &event, &command) {
                Ok(()) => {}
                Err(e) if analysis.optional.contains(p) => rep.warn(&format!("{e:#}")),
                Err(e) => return Err(e),
            }
        }
        out.scripts_run.push(label);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::tests::{build_tgz, scratch};
    use crate::integrity::{digest_of, Algo};
    use crate::manifest::Requirements;
    use crate::settings::{Config, Settings};

    struct Quiet;

    impl Reporter for Quiet {
        fn step(&self, _: &str, _: &str) {}
        fn note(&self, _: &str) {}
        fn warn(&self, _: &str) {}
    }

    fn seeded_registry(cache: &Path, tarballs: &[(&PackageMeta, Vec<u8>)]) -> Registry {
        let cfg = Config::resolve(cache, &Settings { offline: true, cache_dir: Some(cache.to_path_buf()), ..Default::default() });
        let reg = Registry::new(cfg);
        for (m, bytes) in tarballs {
            let i = Integrity::parse(m.integrity.as_ref().unwrap()).unwrap();
            let p = reg.cache.tarball_path(&i);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, bytes).unwrap();
        }
        reg
    }

    fn meta_for(name: &str, version: &str, tgz: &[u8], bin: &[(&str, &str)]) -> PackageMeta {
        PackageMeta {
            name: name.into(),
            version: version.into(),
            tarball: format!("https://r/{name}-{version}.tgz"),
            integrity: Some(digest_of(Algo::Sha512, tgz).to_string()),
            bin: bin.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn par_map_preserves_order() {
        let items: Vec<usize> = (0..50).collect();
        let r = par_map(&items, 8, |i| i * 2);
        assert_eq!(r, (0..50).map(|i| i * 2).collect::<Vec<_>>());
    }

    #[test]
    fn installs_from_cache_links_bins_and_prunes() {
        let dir = scratch("materialize");
        let cache = dir.join("cache");
        let project = dir.join("project");
        fs::create_dir_all(&project).unwrap();
        let a_tgz = build_tgz(&[("package/package.json", b"{\"name\":\"a\",\"version\":\"1.0.0\"}"), ("package/cli.js", b"console.log(1)")]);
        let s_tgz = build_tgz(&[("package/package.json", b"{\"name\":\"@s/b\",\"version\":\"2.0.0\"}"), ("package/index.js", b"module.exports=2")]);
        let a = meta_for("a", "1.0.0", &a_tgz, &[("a", "cli.js")]);
        let b = meta_for("@s/b", "2.0.0", &s_tgz, &[]);
        let reg = seeded_registry(&cache, &[(&a, a_tgz), (&b, s_tgz)]);
        let mut tree = Tree::default();
        tree.nodes.insert("node_modules/a".into(), a);
        tree.nodes.insert("node_modules/@s/b".into(), b);
        let mut reqs = Requirements::default();
        reqs.deps.insert("a".into(), "^1".into());
        reqs.deps.insert("@s/b".into(), "^2".into());
        let an = tree.analyze(&reqs, false);
        fs::create_dir_all(project.join("node_modules").join("stale")).unwrap();
        let out = materialize(&project, &tree, &an, &reg, &Quiet).unwrap();
        assert_eq!(out.installed.len(), 2);
        assert_eq!(out.removed, 1);
        assert!(!project.join("node_modules").join("stale").exists());
        assert_eq!(fs::read_to_string(project.join("node_modules/@s/b/index.js")).unwrap(), "module.exports=2");
        let shim = fs::read_to_string(project.join("node_modules/.bin/a")).unwrap();
        assert!(shim.contains("overture run") && shim.contains("../a/cli.js"));
        if cfg!(windows) {
            assert!(project.join("node_modules/.bin/a.cmd").is_file());
        }
        let again = materialize(&project, &tree, &an, &reg, &Quiet).unwrap();
        assert!(again.installed.is_empty());
        assert_eq!(again.removed, 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
