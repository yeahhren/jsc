pub mod esm;
pub mod resolve;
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
}

impl Default for BundleOptions {
    fn default() -> Self {
        BundleOptions { jsx_import_source: "overture/ui".to_string(), define: Vec::new() }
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
}

struct Graph<'a> {
    opts: &'a BundleOptions,
    records: Vec<Option<Record>>,
    ids: HashMap<String, usize>,
    builtins: Vec<String>,
}

pub fn is_script_only(path: &Path, text: &str) -> bool {
    if transform::needs_transform(path) {
        return false;
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext == "mjs" {
        return false;
    }
    let no_modules = !text.contains("import") && !text.contains("export") && !text.contains("require");
    no_modules
}

impl<'a> Graph<'a> {
    fn add(&mut self, key: String, path: Option<PathBuf>, js: Result<(String, bool)>) -> Result<usize> {
        let id = self.records.len();
        self.ids.insert(key.clone(), id);
        self.records.push(None);
        let (code, json) = js?;
        let (body, deps, esm, tla) = if json {
            (format!("module.exports = {};\n", code.trim()), Vec::new(), false, false)
        } else {
            let p = path.clone().unwrap_or_else(|| PathBuf::from(&key));
            let rw = esm::rewrite(&p, &code)?;
            (rw.code, rw.deps, rw.is_esm, rw.has_tla)
        };
        let from = path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."));
        let mut resolved = Vec::new();
        for spec in deps {
            let id = self.module_for(&spec, &from, &key)?;
            resolved.push((spec, id));
        }
        self.records[id] = Some(Record { key, body, deps: resolved, esm, tla, path });
        Ok(id)
    }

    fn module_for(&mut self, spec: &str, from: &Path, importer: &str) -> Result<usize> {
        match resolve::resolve(spec, from).map_err(|e| anyhow!("{importer}: {e}"))? {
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
    let text = std::fs::read_to_string(p).map_err(|e| anyhow!("cannot read {}: {e}", p.display()))?;
    let text = text.strip_prefix('\u{feff}').map(str::to_string).unwrap_or(text);
    match p.extension().and_then(|e| e.to_str()) {
        Some("json") => Ok((text, true)),
        Some("txt") => Ok((esm::quote(&text), true)),
        _ => Ok((transform::to_js(p, &text, &opts.jsx_import_source)?, false)),
    }
}

const RUNTIME: &str = include_str!("runtime.js");

pub fn bundle(entry: &Path, opts: &BundleOptions) -> Result<Bundle> {
    let entry = entry.canonicalize().map_err(|e| anyhow!("cannot open {}: {e}", entry.display()))?;
    let entry = PathBuf::from(entry.to_string_lossy().trim_start_matches(r"\\?\"));
    let mut g = Graph { opts, records: Vec::new(), ids: HashMap::new(), builtins: Vec::new() };
    let key = entry.to_string_lossy().replace('\\', "/");
    let js = load_file(&entry, opts);
    let root = g.add(key, Some(entry.clone()), js)?;
    let records: Vec<Record> = g.records.into_iter().map(|r| r.expect("module graph entry")).collect();
    for (i, r) in records.iter().enumerate() {
        if r.tla && i != root {
            bail!("top-level await is only supported in the entry module ({})", r.key);
        }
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
            "__def({id}, {}, {}, {}, {}, {}, {}function(exports, module, require, __ov_dyn, __ov_meta, __filename, __dirname) {{\n{}\n}});\n",
            esm::quote(&file),
            esm::quote(&dir),
            if r.esm { 1 } else { 0 },
            if r.tla { 1 } else { 0 },
            format_args!("{{{}}}", deps.join(", ")),
            if r.tla { "async " } else { "" },
            r.body
        ));
    }
    out.push_str(&format!("__run({root});\n}})();\n"));
    Ok(Bundle { code: out, modules: records.len(), builtins: g.builtins })
}
