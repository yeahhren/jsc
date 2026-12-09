use serde_json::Value;
use std::path::{Path, PathBuf};

pub enum Resolved {
    File(PathBuf),
    Builtin(String),
}

const NODE_BUILTINS: &[&str] = &[
    "assert", "assert/strict", "async_hooks", "buffer", "child_process", "cluster", "console", "constants", "crypto", "dgram", "diagnostics_channel", "dns",
    "dns/promises", "domain", "events", "fs", "fs/promises", "http", "http2", "https", "inspector", "module", "net", "os", "path", "path/posix", "path/win32",
    "perf_hooks", "process", "punycode", "querystring", "readline", "readline/promises", "repl", "stream", "stream/consumers", "stream/promises", "stream/web",
    "string_decoder", "sys", "timers", "timers/promises", "tls", "trace_events", "tty", "url", "util", "util/types", "v8", "vm", "wasi", "worker_threads", "zlib",
    "test",
];

const EXTENSIONS: &[&str] = &["ts", "tsx", "js", "jsx", "mjs", "cjs", "mts", "cts", "json"];

fn is_file(p: &Path) -> bool {
    p.is_file()
}

fn try_file(base: &Path) -> Option<PathBuf> {
    if is_file(base) {
        return Some(base.to_path_buf());
    }
    let name = base.file_name()?.to_string_lossy().to_string();
    for (from, to) in [(".js", &["ts", "tsx"][..]), (".jsx", &["tsx"][..]), (".mjs", &["mts"][..]), (".cjs", &["cts"][..])] {
        if let Some(stem) = name.strip_suffix(from) {
            for t in to {
                let c = base.with_file_name(format!("{stem}.{t}"));
                if is_file(&c) {
                    return Some(c);
                }
            }
        }
    }
    for e in EXTENSIONS {
        let c = PathBuf::from(format!("{}.{e}", base.display()));
        if is_file(&c) {
            return Some(c);
        }
    }
    None
}

fn try_dir(dir: &Path, import: bool) -> Option<PathBuf> {
    if !dir.is_dir() {
        return None;
    }
    let pkg = dir.join("package.json");
    if let Ok(text) = std::fs::read_to_string(&pkg) {
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            let fields: &[&str] = if import { &["module", "main"] } else { &["main", "module"] };
            for field in fields.iter().copied() {
                if let Some(m) = v.get(field).and_then(|m| m.as_str()) {
                    let p = dir.join(m);
                    if let Some(f) = try_file(&p).or_else(|| try_index(&p)) {
                        return Some(f);
                    }
                }
            }
        }
    }
    try_index(dir)
}

fn try_index(dir: &Path) -> Option<PathBuf> {
    for e in EXTENSIONS {
        let c = dir.join(format!("index.{e}"));
        if is_file(&c) {
            return Some(c);
        }
    }
    None
}

fn pick_condition(v: &Value, import: bool) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Object(m) => {
            let order: &[&str] = if import {
                &["overture", "bun", "import", "module", "node", "default", "require"]
            } else {
                &["overture", "bun", "require", "node", "default", "import", "module"]
            };
            for key in order.iter().copied() {
                if let Some(x) = m.get(key) {
                    if let Some(s) = pick_condition(x, import) {
                        return Some(s);
                    }
                }
            }
            None
        }
        Value::Array(a) => a.iter().find_map(|x| pick_condition(x, import)),
        _ => None,
    }
}

fn package_exports(pkg_dir: &Path, sub: &str, import: bool) -> Option<PathBuf> {
    let text = std::fs::read_to_string(pkg_dir.join("package.json")).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let exports = v.get("exports")?;
    let key = if sub.is_empty() { ".".to_string() } else { format!("./{sub}") };
    let target = match exports {
        Value::String(_) | Value::Array(_) if key == "." => pick_condition(exports, import),
        Value::Object(m) if m.keys().any(|k| k.starts_with('.')) => {
            if let Some(t) = m.get(&key) {
                pick_condition(t, import)
            } else {
                m.iter().find_map(|(k, t)| {
                    let star = k.find('*')?;
                    let (pre, post) = (&k[..star], &k[star + 1..]);
                    if key.starts_with(pre) && key.ends_with(post) && key.len() >= pre.len() + post.len() {
                        let mid = &key[pre.len()..key.len() - post.len()];
                        pick_condition(t, import).map(|s| s.replace('*', mid))
                    } else {
                        None
                    }
                })
            }
        }
        Value::Object(_) if key == "." => pick_condition(exports, import),
        _ => None,
    }?;
    let p = pkg_dir.join(target.trim_start_matches("./"));
    try_file(&p)
}

fn builtin_name(spec: &str) -> Option<String> {
    if let Some(n) = spec.strip_prefix("node:") {
        return Some(format!("node:{n}"));
    }
    if spec.starts_with("bun:") || spec == "bun" {
        return Some(if spec == "bun" { "bun:bun".to_string() } else { spec.to_string() });
    }
    if spec == "overture" || spec.starts_with("overture:") {
        return Some(if spec == "overture" { "overture:overture".to_string() } else { spec.to_string() });
    }
    if let Some(rest) = spec.strip_prefix("overture/") {
        let name = format!("overture:{rest}");
        if crate::std_modules::get(&name).is_some() {
            return Some(name);
        }
    }
    if NODE_BUILTINS.contains(&spec) {
        return Some(format!("node:{spec}"));
    }
    None
}

pub fn resolve(spec: &str, from: &Path, import: bool) -> Result<Resolved, String> {
    if let Some(b) = builtin_name(spec) {
        return Ok(Resolved::Builtin(b));
    }
    let not_found = || format!("Cannot find module '{spec}' from '{}'", from.display());
    if spec.starts_with("./") || spec.starts_with("../") || spec == "." || spec == ".." || Path::new(spec).is_absolute() {
        let base = if Path::new(spec).is_absolute() { PathBuf::from(spec) } else { from.join(spec) };
        return try_file(&base).or_else(|| try_dir(&base, import)).map(|p| Resolved::File(clean(&p))).ok_or_else(not_found);
    }
    let (pkg, sub) = split_package(spec);
    let mut dir = Some(from.to_path_buf());
    while let Some(d) = dir {
        let pkg_dir = d.join("node_modules").join(&pkg);
        if pkg_dir.is_dir() {
            if let Some(p) = package_exports(&pkg_dir, &sub, import) {
                return Ok(Resolved::File(clean(&p)));
            }
            let target = if sub.is_empty() { pkg_dir.clone() } else { pkg_dir.join(&sub) };
            if let Some(p) = try_file(&target).or_else(|| try_dir(&target, import)) {
                return Ok(Resolved::File(clean(&p)));
            }
        }
        dir = d.parent().map(Path::to_path_buf);
    }
    Err(not_found())
}

fn split_package(spec: &str) -> (String, String) {
    let mut parts = spec.splitn(if spec.starts_with('@') { 3 } else { 2 }, '/');
    if spec.starts_with('@') {
        let scope = parts.next().unwrap_or("");
        let name = parts.next().unwrap_or("");
        (format!("{scope}/{name}"), parts.next().unwrap_or("").to_string())
    } else {
        let name = parts.next().unwrap_or("");
        (name.to_string(), parts.next().unwrap_or("").to_string())
    }
}

fn clean(p: &Path) -> PathBuf {
    let c = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    PathBuf::from(c.to_string_lossy().trim_start_matches(r"\\?\"))
}
