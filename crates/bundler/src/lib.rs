pub mod esm;
pub mod resolve;
pub mod shake;
pub mod std_modules;
pub mod transform;

use anyhow::{anyhow, bail, Result};
use resolve::Resolved;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct BundleOptions {
    pub jsx_import_source: String,
    pub define: Vec<(String, String)>,
    pub dce: bool,
    pub adce: bool,
}

impl Default for BundleOptions {
    fn default() -> Self {
        BundleOptions { jsx_import_source: "overture/ui".to_string(), define: Vec::new(), dce: false, adce: false }
    }
}

#[derive(Debug)]
pub struct Bundle {
    pub code: String,
    pub modules: usize,
    pub builtins: Vec<String>,
}

struct Record {
    key: String,
    body: String,
    deps: Vec<(String, usize)>,
    esm: bool,
    tla: bool,
    path: Option<PathBuf>,
    globals: Vec<String>,
}

struct Graph<'a> {
    opts: &'a BundleOptions,
    records: Vec<Option<Record>>,
    ids: HashMap<String, usize>,
    builtins: Vec<String>,
    globals_used: std::collections::BTreeSet<String>,
    bun_props: std::collections::BTreeSet<String>,
    bun_all: bool,
    need_webcrypto: bool,
    worker_ids: std::collections::BTreeSet<usize>,
}

pub fn bun_feature(prop: &str) -> Option<&'static str> {
    Some(match prop {
        "serve" | "ServeOptions" => "bun:serve",
        "$" | "Shell" | "ShellPromise" | "ShellError" => "bun:shell",
        "spawn" | "spawnSync" => "bun:spawn",
        "Glob" => "bun:glob",
        "build" | "Transpiler" => "bun:build",
        "connect" | "listen" | "udpSocket" | "dns" => "bun:sockets",
        "semver" => "bun:semver",
        "TOML" | "YAML" | "JSONC" | "JSON5" => "bun:formats",
        "hash" | "CryptoHasher" | "SHA1" | "SHA224" | "SHA256" | "SHA384" | "SHA512" | "SHA512_256" | "MD4" | "MD5" | "password" | "sha" => "bun:hash",
        _ => return None,
    })
}

const WEBCRYPTO_WORDS: &[&str] = &["createCipheriv", "createDecipheriv", "webcrypto", "subtle", "getCiphers"];

const BUN_FEATURES: &[&str] = &["bun:serve", "bun:shell", "bun:spawn", "bun:glob", "bun:sockets", "bun:semver", "bun:formats", "bun:hash", "bun:build"];

pub fn global_module(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "process" => ("node:process", ""),
        "Buffer" => ("node:buffer", "Buffer"),
        "URL" => ("node:url", "URL"),
        "URLSearchParams" => ("node:url", "URLSearchParams"),
        "TextEncoder" => ("node:util", "TextEncoder"),
        "TextDecoder" => ("node:util", "TextDecoder"),
        "performance" => ("node:perf_hooks", "performance"),
        "PerformanceObserver" => ("node:perf_hooks", "PerformanceObserver"),
        "AbortController" => ("overture:web", "AbortController"),
        "AbortSignal" => ("overture:web", "AbortSignal"),
        "Event" => ("overture:web", "Event"),
        "CustomEvent" => ("overture:web", "CustomEvent"),
        "EventTarget" => ("overture:web", "EventTarget"),
        "DOMException" => ("overture:web", "DOMException"),
        "structuredClone" => ("overture:web", "structuredClone"),
        "BroadcastChannel" => ("overture:web", "BroadcastChannel"),
        "ReadableStream" => ("overture:streams", "ReadableStream"),
        "WritableStream" => ("overture:streams", "WritableStream"),
        "TransformStream" => ("overture:streams", "TransformStream"),
        "TextEncoderStream" => ("overture:streams", "TextEncoderStream"),
        "TextDecoderStream" => ("overture:streams", "TextDecoderStream"),
        "CountQueuingStrategy" => ("overture:streams", "CountQueuingStrategy"),
        "ByteLengthQueuingStrategy" => ("overture:streams", "ByteLengthQueuingStrategy"),
        "Blob" => ("overture:blob", "Blob"),
        "File" => ("overture:blob", "File"),
        "FormData" => ("overture:blob", "FormData"),
        "Headers" => ("overture:fetch", "Headers"),
        "Request" => ("overture:fetch", "Request"),
        "Response" => ("overture:fetch", "Response"),
        "fetch" => ("overture:fetch", "fetch"),
        "describe" | "it" | "test" | "expect" | "beforeAll" | "beforeEach" | "afterAll" | "afterEach" | "jest" | "vi" => ("bun:test", match name {
            "describe" => "describe",
            "it" => "it",
            "test" => "test",
            "expect" => "expect",
            "beforeAll" => "beforeAll",
            "beforeEach" => "beforeEach",
            "afterAll" => "afterAll",
            "afterEach" => "afterEach",
            "jest" => "jest",
            _ => "vi",
        }),
        "crypto" => ("overture:webcrypto", "crypto"),
        "CryptoKey" => ("overture:webcrypto", "CryptoKey"),
        "SubtleCrypto" => ("overture:webcrypto", "SubtleCrypto"),
        "Crypto" => ("overture:webcrypto", "Crypto"),
        "WebSocket" => ("overture:ws", "WebSocket"),
        "WebAssembly" => ("overture:wasm", "WebAssembly"),
        "MessageEvent" => ("overture:ws", "MessageEvent"),
        "CloseEvent" => ("overture:ws", "CloseEvent"),
        "Bun" => ("bun:bun", ""),
        _ => return None,
    })
}

pub fn is_bundle_output(text: &str) -> bool {
    let head = &text[..text.len().min(256)];
    head.starts_with("(function () {") && head.contains("var __defs = [];")
}

pub fn is_script_only(path: &Path, text: &str) -> bool {
    if is_bundle_output(text) {
        return true;
    }
    if transform::needs_transform(path) {
        return false;
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext == "mjs" || ext == "json" {
        return false;
    }
    match esm::rewrite(path, text) {
        Ok(rw) => !rw.is_esm && rw.deps.is_empty() && !rw.has_tla && !rw.globals.iter().any(|g| global_module(g).is_some()),
        Err(_) => true,
    }
}

impl<'a> Graph<'a> {
    fn add(&mut self, key: String, path: Option<PathBuf>, js: Result<(String, bool)>) -> Result<usize> {
        let id = self.records.len();
        self.ids.insert(key.clone(), id);
        self.records.push(None);
        let (code, json) = js?;
        let (body, mut deps, esm, tla, globals, workers) = if json {
            (format!("module.exports = {};\n", code.trim()), Vec::new(), false, false, Vec::new(), Vec::new())
        } else {
            let p = path.clone().unwrap_or_else(|| PathBuf::from(&key));
            let rw = esm::rewrite(&p, &code)?;
            if !key.starts_with("std:") {
                if WEBCRYPTO_WORDS.iter().any(|w| code.contains(w)) {
                    self.need_webcrypto = true;
                }
                self.bun_props.extend(rw.bun_props.iter().cloned());
                self.bun_all |= rw.bun_all;
            }
            (rw.code, rw.deps, rw.is_esm, rw.has_tla, rw.globals, rw.workers)
        };
        if !key.starts_with("std:") && deps.iter().any(|d| d == "bun" || d == "bun:bun") {
            self.bun_all = true;
        }
        for g in &globals {
            if let Some((module, _)) = global_module(g) {
                if key != format!("std:{module}") {
                    self.globals_used.insert(g.clone());
                    if !deps.iter().any(|d| d == module) {
                        deps.push(module.to_string());
                    }
                }
            }
        }
        let from = path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."));
        let mut resolved = Vec::new();
        for spec in deps {
            let id = self.module_for(&spec, &from, &key, esm)?;
            resolved.push((spec, id));
        }
        for w in &workers {
            if let Some((_, wid)) = resolved.iter().find(|(s, _)| s == w) {
                self.worker_ids.insert(*wid);
            }
        }
        self.records[id] = Some(Record { key, body, deps: resolved, esm, tla, path, globals });
        Ok(id)
    }

    fn missing(&mut self, spec: &str, reason: &str) -> usize {
        let key = format!("missing:{spec}");
        if let Some(&id) = self.ids.get(&key) {
            return id;
        }
        let id = self.records.len();
        let body = format!(
            "var e = new Error({}); e.code = \"MODULE_NOT_FOUND\"; throw e;",
            esm::quote(reason)
        );
        self.ids.insert(key.clone(), id);
        self.records.push(Some(Record { key, body, deps: Vec::new(), esm: false, tla: false, path: None, globals: Vec::new() }));
        id
    }

    fn module_for(&mut self, spec: &str, from: &Path, importer: &str, import: bool) -> Result<usize> {
        let resolved = match resolve::resolve(spec, from, import) {
            Ok(r) => r,
            Err(e) if e.starts_with("Cannot find module") => return Ok(self.missing(spec, &e)),
            Err(e) => return Err(anyhow!("{importer}: {e}")),
        };
        match resolved {
            Resolved::File(p) => {
                let key = p.to_string_lossy().replace('\\', "/");
                if let Some(&id) = self.ids.get(&key) {
                    return Ok(id);
                }
                let js = load_file(&p, self.opts);
                self.add(key, Some(p), js)
            }
            Resolved::Builtin(name) => {
                let key = format!("std:{name}");
                if let Some(&id) = self.ids.get(&key) {
                    return Ok(id);
                }
                if !self.builtins.contains(&name) {
                    self.builtins.push(name.clone());
                }
                let src = match std_modules::get(&name) {
                    Some(s) => s.to_string(),
                    None => std_modules::unimplemented(&name),
                };
                self.add(key, None, Ok((src, false)))
            }
        }
    }
}

fn load_file(p: &Path, opts: &BundleOptions) -> Result<(String, bool)> {
    if matches!(p.extension().and_then(|e| e.to_str()), Some("node" | "wasm")) {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let msg = format!("Cannot load native module {name}: binary addons are not supported by Overture");
        return Ok((format!("var e = new Error({}); e.code = \"ERR_DLOPEN_FAILED\"; throw e;", esm::quote(&msg)), false));
    }
    let text = std::fs::read_to_string(p).map_err(|e| anyhow!("cannot read {}: {e}", p.display()))?;
    let text = text.strip_prefix('\u{feff}').map(str::to_string).unwrap_or(text);
    let text = if text.starts_with("#!") { format!("//{}", &text[2..]) } else { text };
    match p.extension().and_then(|e| e.to_str()) {
        Some("json") => Ok((text, true)),
        Some("txt") => Ok((esm::quote(&text), true)),
        _ => Ok((transform::to_js(p, &text, &opts.jsx_import_source)?, false)),
    }
}

fn run_shake(records: &mut [Record], fixed: &std::collections::HashSet<usize>, local: bool, prune: bool) {
    use shake::Usage;
    for _ in 0..6 {
        let mut usage: HashMap<usize, Usage> = HashMap::new();
        for r in records.iter() {
            let specs: std::collections::HashSet<String> = r.deps.iter().map(|(s, _)| s.clone()).collect();
            let mut imp = shake::imports_of(&r.body, r.tla, &specs);
            for (spec, id) in &r.deps {
                let u = if imp.all_deps { Usage::All } else { imp.per_spec.remove(spec).unwrap_or_else(|| Usage::Names(Default::default())) };
                match usage.get_mut(id) {
                    Some(cur) => cur.merge(u),
                    None => {
                        usage.insert(*id, u);
                    }
                }
            }
        }
        let mut changed = false;
        for (id, r) in records.iter_mut().enumerate() {
            if !r.esm || fixed.contains(&id) {
                continue;
            }
            let u = match usage.get(&id) {
                Some(u) => u,
                None => continue,
            };
            let s = shake::shake(&r.body, r.tla, u, prune, local);
            if s.changed {
                r.body = s.body;
                changed = true;
            }
        }
        if !changed || !prune {
            break;
        }
    }
}

const RUNTIME: &str = include_str!("runtime.js");

pub fn bundle(entry: &Path, opts: &BundleOptions) -> Result<Bundle> {
    let entry = entry.canonicalize().map_err(|e| anyhow!("cannot open {}: {e}", entry.display()))?;
    let entry = PathBuf::from(entry.to_string_lossy().trim_start_matches(r"\\?\"));
    let mut g = Graph { opts, records: Vec::new(), ids: HashMap::new(), builtins: Vec::new(), globals_used: Default::default(), bun_props: Default::default(), bun_all: false, need_webcrypto: false, worker_ids: Default::default() };
    let key = entry.to_string_lossy().replace('\\', "/");
    let js = load_file(&entry, opts);
    let root = g.add(key, Some(entry.clone()), js)?;
    let mut bun_ext: Vec<(String, String, String)> = Vec::new();
    if g.globals_used.contains("Bun") || g.bun_all {
        let needed: Vec<&str> = if g.bun_all {
            BUN_FEATURES.to_vec()
        } else {
            let mut v: Vec<&str> = g.bun_props.iter().filter_map(|p| bun_feature(p)).collect();
            v.sort();
            v.dedup();
            v
        };
        for m in needed {
            let id = g.module_for(m, Path::new("."), "bun", true)?;
            bun_ext.push((m.to_string(), String::new(), id.to_string()));
        }
    }
    if g.need_webcrypto && g.ids.contains_key("std:node:crypto") {
        let id = g.module_for("overture:webcrypto", Path::new("."), "crypto", true)?;
        bun_ext.push(("overture:webcrypto".to_string(), String::new(), id.to_string()));
    }
    let mut records: Vec<Record> = g.records.into_iter().map(|r| r.expect("module graph entry")).collect();
    for (i, r) in records.iter().enumerate() {
        if r.tla && i != root && !g.worker_ids.contains(&i) {
            bail!("top-level await is only supported in the entry module ({})", r.key);
        }
    }
    if opts.dce || opts.adce {
        let mut fixed: std::collections::HashSet<usize> = g.worker_ids.iter().copied().collect();
        fixed.insert(root);
        for name in &g.globals_used {
            if let Some((module, _)) = global_module(name) {
                if let Some(mid) = records.iter().position(|r| r.key == format!("std:{module}")) {
                    fixed.insert(mid);
                }
            }
        }
        for (_, _, id) in &bun_ext {
            if let Ok(i) = id.parse::<usize>() {
                fixed.insert(i);
            }
        }
        run_shake(&mut records, &fixed, opts.dce || opts.adce, opts.adce);
    }
    let mut out = String::with_capacity(records.iter().map(|r| r.body.len() + 256).sum::<usize>() + RUNTIME.len());
    out.push_str(RUNTIME);
    for (id, r) in records.iter().enumerate() {
        let deps: Vec<String> = r.deps.iter().map(|(s, i)| format!("{}: {}", esm::quote(s), i)).collect();
        let (file, dir) = match &r.path {
            Some(p) => (
                p.to_string_lossy().replace('\\', "/"),
                p.parent().map(|d| d.to_string_lossy().replace('\\', "/")).unwrap_or_default(),
            ),
            None => (r.key.clone(), String::new()),
        };
        out.push_str(&format!(
            "__def({id}, {}, {}, {}, {}, {}, {}function(exports, module, {}, __ov_dyn, __ov_meta, __filename, __dirname) {{\n{}\n}});\n",
            esm::quote(&file),
            esm::quote(&dir),
            if r.esm { 1 } else { 0 },
            if r.tla { 1 } else { 0 },
            format_args!("{{{}}}", deps.join(", ")),
            if r.tla { "async " } else { "" },
            if r.esm { "__ov_require" } else { "require" },
            r.body
        ));
    }
    for name in &g.globals_used {
        if let Some((module, export)) = global_module(name) {
            let want = format!("std:{module}");
            if let Some(mid) = records.iter().position(|r| r.key == want) {
                out.push_str(&format!("__global({}, {mid}, {});\n", esm::quote(name), esm::quote(export)));
            }
        }
    }
    for (m, _, id) in &bun_ext {
        out.push_str(&format!("__bunext({}, {id});
", esm::quote(m)));
    }
    let worker_mod = records.iter().position(|r| r.key == "std:node:worker_threads").map_or(-1, |i| i as i64);
    let entry = if g.worker_ids.is_empty() { format!("{root}") } else { format!("__ov_boot({root}, {worker_mod})") };
    out.push_str(&format!("__run({entry});
}})();
"));
    Ok(Bundle { code: out, modules: records.len(), builtins: g.builtins })
}
