use super::{Data, Fault, OpResult};
use overture_bundler::{bundle, transform, BundleOptions};
use std::path::{Path, PathBuf};

fn arg(a: &[Data], i: usize) -> &Data {
    a.get(i).unwrap_or(&Data::Undef)
}

fn fail(code: &str, e: impl std::fmt::Display) -> Fault {
    Fault::new(code, e.to_string())
}

fn virtual_path(loader: &str) -> Result<PathBuf, Fault> {
    match loader {
        "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" | "mts" | "cts" => Ok(PathBuf::from(format!("input.{loader}"))),
        other => Err(Fault::type_error(format!("Unsupported loader \"{other}\": expected js, jsx, ts or tsx"))),
    }
}

pub fn transform(a: &[Data]) -> OpResult {
    let code = arg(a, 0).str()?;
    let loader = arg(a, 1).str().unwrap_or("js");
    let jsx = arg(a, 2).str().unwrap_or("overture/ui");
    let minify = arg(a, 3).bool();
    let js = transform::to_js(&virtual_path(loader)?, code, jsx).map_err(|e| fail("ERR_TRANSPILE", e))?;
    if minify {
        return Ok(Data::Str(transform::minify(&js).map_err(|e| fail("ERR_TRANSPILE", e))?));
    }
    Ok(Data::Str(js))
}

pub fn scan(a: &[Data]) -> OpResult {
    let code = arg(a, 0).str()?;
    let loader = arg(a, 1).str().unwrap_or("js");
    let s = transform::scan(&virtual_path(loader)?, code).map_err(|e| fail("ERR_TRANSPILE", e))?;
    let imports: Vec<serde_json::Value> = s.imports.iter().map(|(p, k)| serde_json::json!({ "path": p, "kind": k })).collect();
    Ok(Data::Str(serde_json::json!({ "imports": imports, "exports": s.exports }).to_string()))
}

pub fn build(a: &[Data]) -> OpResult {
    let opts: serde_json::Value = serde_json::from_str(arg(a, 0).str()?).map_err(|e| fail("ERR_INVALID_ARG_VALUE", e))?;
    let entry = opts.get("entry").and_then(|v| v.as_str()).ok_or_else(|| Fault::type_error("missing entry".to_string()))?;
    let mut o = BundleOptions::default();
    if let Some(j) = opts.get("jsx").and_then(|v| v.as_str()) {
        o.jsx_import_source = j.to_string();
    }
    if let Some(d) = opts.get("define").and_then(|v| v.as_object()) {
        for (k, v) in d {
            o.define.push((k.clone(), v.as_str().unwrap_or("").to_string()));
        }
    }
    let b = bundle(Path::new(entry), &o).map_err(|e| fail("ERR_BUILD", e))?;
    let code = if opts.get("minify").and_then(|v| v.as_bool()).unwrap_or(false) { transform::minify(&b.code).unwrap_or(b.code) } else { b.code };
    Ok(Data::Str(serde_json::json!({ "code": code, "modules": b.modules, "builtins": b.builtins }).to_string()))
}
