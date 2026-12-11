use crate::meta::{normalize_bin, PackageMeta};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Member {
    pub path: String,
    pub name: String,
    pub version: String,
    pub dir: PathBuf,
    pub scripts: BTreeMap<String, String>,
    pub meta: PackageMeta,
}

impl Member {
    pub fn key(&self) -> String {
        format!("node_modules/{}", self.name)
    }

    pub fn depends_on(&self) -> BTreeSet<String> {
        let m = &self.meta;
        m.deps.keys().chain(m.dev.keys()).chain(m.optional.keys()).chain(m.peers.keys()).cloned().collect()
    }
}

fn strs(v: Option<&Value>) -> BTreeMap<String, String> {
    v.and_then(|m| m.as_object()).map(|m| m.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))).collect()).unwrap_or_default()
}

pub fn patterns(v: &Value) -> Vec<String> {
    let list = match v.get("workspaces") {
        Some(Value::Array(a)) => a.clone(),
        Some(Value::Object(o)) => o.get("packages").and_then(|p| p.as_array()).cloned().unwrap_or_default(),
        _ => vec![],
    };
    list.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect()
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

pub fn wildcard(pat: &str, text: &str) -> bool {
    fn go(p: &[u8], t: &[u8]) -> bool {
        match p.first() {
            None => t.is_empty(),
            Some(b'*') => (0..=t.len()).any(|i| go(&p[1..], &t[i..])),
            Some(b'?') => !t.is_empty() && go(&p[1..], &t[1..]),
            Some(c) => t.first() == Some(c) && go(&p[1..], &t[1..]),
        }
    }
    go(pat.as_bytes(), text.as_bytes())
}

fn clean(p: &str) -> String {
    p.replace('\\', "/").trim_start_matches("./").trim_end_matches('/').to_string()
}

fn children(dir: &Path) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir) else { return vec![] };
    let mut v: Vec<String> = rd
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| !n.starts_with('.') && n != "node_modules")
        .collect();
    v.sort();
    v
}

fn expand(root: &Path, segs: &[&str], rel: &str, out: &mut BTreeSet<String>, depth: usize) {
    if depth > 12 {
        return;
    }
    let dir = if rel.is_empty() { root.to_path_buf() } else { root.join(rel) };
    let join = |c: &str| if rel.is_empty() { c.to_string() } else { format!("{rel}/{c}") };
    match segs.first() {
        None => {
            if !rel.is_empty() && dir.join("package.json").is_file() {
                out.insert(rel.to_string());
            }
        }
        Some(&"**") => {
            expand(root, &segs[1..], rel, out, depth + 1);
            for c in children(&dir) {
                expand(root, segs, &join(&c), out, depth + 1);
            }
        }
        Some(s) if s.contains('*') || s.contains('?') => {
            for c in children(&dir) {
                if wildcard(s, &c) {
                    expand(root, &segs[1..], &join(&c), out, depth + 1);
                }
            }
        }
        Some(s) => {
            if *s == "." {
                expand(root, &segs[1..], rel, out, depth + 1);
            } else if dir.join(s).is_dir() {
                expand(root, &segs[1..], &join(s), out, depth + 1);
            }
        }
    }
}

pub fn member_paths(root: &Path, pats: &[String]) -> Vec<String> {
    let mut inc = BTreeSet::new();
    let mut exc = BTreeSet::new();
    for p in pats {
        let (neg, body) = match p.strip_prefix('!') {
            Some(b) => (true, clean(b)),
            None => (false, clean(p)),
        };
        let segs: Vec<&str> = body.split('/').filter(|s| !s.is_empty()).collect();
        let mut found = BTreeSet::new();
        expand(root, &segs, "", &mut found, 0);
        if neg {
            exc.extend(found);
        } else {
            inc.extend(found);
        }
    }
    inc.into_iter().filter(|p| !exc.contains(p)).collect()
}

pub fn member_at(root: &Path, rel: &str, v: &Value) -> Result<Member> {
    let dir = root.join(rel);
    let name = v.get("name").and_then(|n| n.as_str()).ok_or_else(|| anyhow!("workspace `{rel}` has no `name` in its package.json"))?.to_string();
    let version = v.get("version").and_then(|n| n.as_str()).unwrap_or("0.0.0").to_string();
    let optional = strs(v.get("optionalDependencies"));
    let mut deps = strs(v.get("dependencies"));
    let mut dev = strs(v.get("devDependencies"));
    for k in optional.keys() {
        deps.remove(k);
        dev.remove(k);
    }
    for k in deps.keys() {
        dev.remove(k);
    }
    let meta = PackageMeta {
        bin: normalize_bin(&name, v.get("bin")),
        name: name.clone(),
        version: version.clone(),
        deps,
        optional,
        dev,
        peers: strs(v.get("peerDependencies")),
        link: Some(rel.to_string()),
        ..Default::default()
    };
    Ok(Member { path: rel.to_string(), name, version, dir, scripts: strs(v.get("scripts")), meta })
}

pub fn discover(root: &Path) -> Result<Vec<Member>> {
    let Some(v) = read_json(&root.join("package.json")) else { return Ok(vec![]) };
    discover_with(root, &v, None)
}

pub fn discover_with(root: &Path, root_json: &Value, edited: Option<(&str, &Value)>) -> Result<Vec<Member>> {
    let pats = patterns(root_json);
    if pats.is_empty() {
        return Ok(vec![]);
    }
    let mut out: Vec<Member> = Vec::new();
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    for rel in member_paths(root, &pats) {
        let v = match edited {
            Some((e, j)) if e == rel => j.clone(),
            _ => read_json(&root.join(&rel).join("package.json")).ok_or_else(|| anyhow!("{}/package.json is not valid JSON", rel))?,
        };
        let m = member_at(root, &rel, &v)?;
        if let Some(prev) = names.insert(m.name.clone(), rel.clone()) {
            bail!("two workspaces are both named `{}`: {prev} and {rel}", m.name);
        }
        if root_json.get("name").and_then(|n| n.as_str()) == Some(m.name.as_str()) {
            bail!("workspace {rel} has the same name as the root package (`{}`)", m.name);
        }
        out.push(m);
    }
    Ok(out)
}

fn same(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

pub fn find_root(start: &Path) -> Option<(PathBuf, Option<String>)> {
    let mut dir = Some(start);
    let mut nearest: Option<PathBuf> = None;
    while let Some(d) = dir {
        if d.join("package.json").is_file() {
            nearest = Some(d.to_path_buf());
            break;
        }
        dir = d.parent();
    }
    let nearest = nearest?;
    let mut up = nearest.parent();
    while let Some(d) = up {
        if let Some(v) = read_json(&d.join("package.json")) {
            let pats = patterns(&v);
            if !pats.is_empty() {
                for rel in member_paths(d, &pats) {
                    if same(&d.join(&rel), &nearest) {
                        return Some((d.to_path_buf(), Some(rel)));
                    }
                }
            }
        }
        up = d.parent();
    }
    Some((nearest, None))
}

pub fn topo(members: &[Member]) -> Vec<usize> {
    let idx: BTreeMap<&str, usize> = members.iter().enumerate().map(|(i, m)| (m.name.as_str(), i)).collect();
    let mut indeg = vec![0usize; members.len()];
    let mut users: Vec<Vec<usize>> = vec![vec![]; members.len()];
    for (i, m) in members.iter().enumerate() {
        for d in m.depends_on() {
            if let Some(&j) = idx.get(d.as_str()) {
                if j != i {
                    indeg[i] += 1;
                    users[j].push(i);
                }
            }
        }
    }
    let mut ready: BTreeSet<usize> = (0..members.len()).filter(|i| indeg[*i] == 0).collect();
    let mut order = Vec::new();
    while let Some(i) = ready.pop_first() {
        order.push(i);
        for &u in &users[i] {
            indeg[u] -= 1;
            if indeg[u] == 0 {
                ready.insert(u);
            }
        }
    }
    for i in 0..members.len() {
        if !order.contains(&i) {
            order.push(i);
        }
    }
    order
}

pub fn is_link(p: &Path) -> bool {
    fs::symlink_metadata(p).map(|m| m.file_type().is_symlink()).unwrap_or(false)
}

pub fn is_link_to(p: &Path, target: &Path) -> bool {
    is_link(p) && same(p, target)
}

pub fn unlink(p: &Path) -> bool {
    if cfg!(windows) {
        fs::remove_dir(p).or_else(|_| fs::remove_file(p)).is_ok()
    } else {
        fs::remove_file(p).is_ok()
    }
}

#[cfg(windows)]
fn junction(dest: &Path, target: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    extern "system" {
        fn CreateFileW(name: *const u16, access: u32, share: u32, sec: *mut u8, disp: u32, flags: u32, tmpl: isize) -> isize;
        fn DeviceIoControl(h: isize, code: u32, inb: *const u8, insz: u32, outb: *mut u8, outsz: u32, ret: *mut u32, ov: *mut u8) -> i32;
        fn CloseHandle(h: isize) -> i32;
    }
    let abs = std::path::absolute(target)?;
    let abs = abs.to_string_lossy().replace('/', "\\");
    let abs = abs.strip_prefix(r"\\?\").unwrap_or(&abs).to_string();
    fs::create_dir(dest)?;
    let wide = |s: &str| -> Vec<u16> { std::ffi::OsStr::new(s).encode_wide().collect() };
    let subst = wide(&format!(r"\??\{abs}"));
    let print = wide(&abs);
    let path_bytes = (subst.len() + 1 + print.len() + 1) * 2;
    let data_len = 8 + path_bytes;
    let mut buf: Vec<u8> = Vec::with_capacity(8 + data_len);
    buf.extend_from_slice(&0xA000_0003u32.to_le_bytes());
    buf.extend_from_slice(&(data_len as u16).to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&((subst.len() * 2) as u16).to_le_bytes());
    buf.extend_from_slice(&(((subst.len() + 1) * 2) as u16).to_le_bytes());
    buf.extend_from_slice(&((print.len() * 2) as u16).to_le_bytes());
    for w in subst.iter().chain(&[0]).chain(print.iter()).chain(&[0]) {
        buf.extend_from_slice(&w.to_le_bytes());
    }
    let name: Vec<u16> = dest.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let h = CreateFileW(name.as_ptr(), 0x4000_0000, 0, std::ptr::null_mut(), 3, 0x0200_0000 | 0x0020_0000, 0);
        if h == -1 {
            let e = std::io::Error::last_os_error();
            let _ = fs::remove_dir(dest);
            return Err(e.into());
        }
        let mut ret = 0u32;
        let ok = DeviceIoControl(h, 0x0009_00A4, buf.as_ptr(), buf.len() as u32, std::ptr::null_mut(), 0, &mut ret, std::ptr::null_mut());
        let e = std::io::Error::last_os_error();
        CloseHandle(h);
        if ok == 0 {
            let _ = fs::remove_dir(dest);
            return Err(e.into());
        }
    }
    Ok(())
}

fn relative(from_dir: &Path, to: &Path) -> PathBuf {
    let a: Vec<_> = from_dir.components().collect();
    let b: Vec<_> = to.components().collect();
    let mut i = 0;
    while i < a.len() && i < b.len() && a[i] == b[i] {
        i += 1;
    }
    let mut out = PathBuf::new();
    for _ in i..a.len() {
        out.push("..");
    }
    for c in &b[i..] {
        out.push(c.as_os_str());
    }
    out
}

pub fn link(dest: &Path, target: &Path) -> Result<()> {
    if is_link_to(dest, target) {
        return Ok(());
    }
    if is_link(dest) {
        unlink(dest);
    } else if dest.exists() {
        fs::remove_dir_all(dest).with_context(|| format!("cannot replace {}", dest.display()))?;
    }
    let parent = dest.parent().ok_or_else(|| anyhow!("bad link path {}", dest.display()))?;
    fs::create_dir_all(parent).with_context(|| format!("cannot create {}", parent.display()))?;
    let rel = relative(parent, target);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&rel, dest).with_context(|| format!("cannot link {} to {}", dest.display(), target.display()))?;
    }
    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_dir(&rel, dest).is_err() {
            junction(dest, target).with_context(|| format!("cannot link {} to {}", dest.display(), target.display()))?;
        }
    }
    let _ = &rel;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ov-ws-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn pkg(dir: &Path, json: &str) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("package.json"), json).unwrap();
    }

    #[test]
    fn wildcards() {
        assert!(wildcard("*", "abc"));
        assert!(wildcard("a*c", "abbbc"));
        assert!(wildcard("@s/*", "@s/x"));
        assert!(!wildcard("a?c", "ac"));
    }

    #[test]
    fn discovers_globs_negations_and_nested_roots() {
        let d = scratch("discover");
        pkg(&d, r#"{"name":"root","workspaces":["packages/*","apps/**","!packages/skip"]}"#);
        pkg(&d.join("packages/a"), r#"{"name":"a","version":"1.0.0","dependencies":{"b":"workspace:*"}}"#);
        pkg(&d.join("packages/b"), r#"{"name":"b","version":"2.0.0","devDependencies":{"x":"^1"}}"#);
        pkg(&d.join("packages/skip"), r#"{"name":"skip"}"#);
        pkg(&d.join("apps/web/site"), r#"{"name":"site","dependencies":{"a":"^1"}}"#);
        fs::create_dir_all(d.join("packages/empty")).unwrap();
        let m = discover(&d).unwrap();
        let names: Vec<_> = m.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["site", "a", "b"]);
        assert_eq!(m[2].meta.dev["x"], "^1");
        assert_eq!(m[0].meta.link.as_deref(), Some("apps/web/site"));
        let order: Vec<_> = topo(&m).into_iter().map(|i| m[i].name.as_str()).collect();
        assert_eq!(order, ["b", "a", "site"]);
        let (root, member) = find_root(&d.join("packages/a")).unwrap();
        assert!(same(&root, &d));
        assert_eq!(member.as_deref(), Some("packages/a"));
        let (root, member) = find_root(&d.join("packages/skip")).unwrap();
        assert!(same(&root, &d.join("packages/skip")));
        assert!(member.is_none());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn rejects_duplicate_names() {
        let d = scratch("dup");
        pkg(&d, r#"{"name":"root","workspaces":["p/*"]}"#);
        pkg(&d.join("p/a"), r#"{"name":"same"}"#);
        pkg(&d.join("p/b"), r#"{"name":"same"}"#);
        assert!(format!("{:#}", discover(&d).unwrap_err()).contains("both named"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn links_are_created_replaced_and_removed() {
        let d = scratch("link");
        pkg(&d.join("packages/a"), r#"{"name":"a"}"#);
        pkg(&d.join("packages/b"), r#"{"name":"b"}"#);
        let dest = d.join("node_modules/@s/a");
        link(&dest, &d.join("packages/a")).unwrap();
        assert!(is_link_to(&dest, &d.join("packages/a")));
        assert!(dest.join("package.json").is_file());
        link(&dest, &d.join("packages/b")).unwrap();
        assert!(is_link_to(&dest, &d.join("packages/b")));
        assert!(unlink(&dest));
        assert!(!dest.exists());
        assert!(d.join("packages/b/package.json").is_file());
        let _ = fs::remove_dir_all(&d);
    }
}
