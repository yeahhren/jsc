use anyhow::{anyhow, Result};
use oxc_allocator::Allocator;
use oxc_codegen::{Codegen, CodegenOptions};
use oxc_parser::Parser;
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;
use oxc_transformer::{JsxRuntime, TransformOptions, Transformer};
use std::path::Path;

pub fn source_type(path: &Path) -> SourceType {
    match path.extension().and_then(|e| e.to_str()) {
        Some("ts") | Some("mts") => SourceType::ts().with_module(true),
        Some("cts") => SourceType::ts().with_module(false),
        Some("tsx") => SourceType::tsx().with_module(true),
        Some("jsx") => SourceType::jsx().with_module(true),
        Some("cjs") => SourceType::cjs(),
        _ => SourceType::mjs(),
    }
}

pub fn needs_transform(path: &Path) -> bool {
    matches!(path.extension().and_then(|e| e.to_str()), Some("ts" | "mts" | "cts" | "tsx" | "jsx"))
}

pub fn to_js(path: &Path, text: &str, jsx_import_source: &str) -> Result<String> {
    let allocator = Allocator::default();
    let st = source_type(path);
    let ret = Parser::new(&allocator, text, st).parse();
    if !ret.diagnostics.is_empty() {
        let msgs: Vec<String> = ret.diagnostics.iter().map(|d| d.message.to_string()).collect();
        return Err(anyhow!("{}: {}", path.display(), msgs.join("; ")));
    }
    let mut program = ret.program;
    if needs_transform(path) {
        let sem = SemanticBuilder::new().with_excess_capacity(2.0).build(&program);
        let scoping = sem.semantic.into_scoping();
        let mut opts = TransformOptions::default();
        opts.jsx.runtime = JsxRuntime::Automatic;
        opts.jsx.import_source = Some(jsx_import_source.to_string());
        let r = Transformer::new(&allocator, path, &opts).build_with_scoping(scoping, &mut program);
        if !r.diagnostics.is_empty() {
            let msgs: Vec<String> = r.diagnostics.iter().map(|d| d.message.to_string()).collect();
            return Err(anyhow!("{}: {}", path.display(), msgs.join("; ")));
        }
    }
    let out = Codegen::new().with_options(CodegenOptions { comments: oxc_codegen::CommentOptions::disabled(), ..CodegenOptions::default() }).build(&program);
    Ok(out.code)
}

pub struct Scanned {
    pub imports: Vec<(String, &'static str)>,
    pub exports: Vec<String>,
}

fn failure(path: &Path, msgs: Vec<String>) -> anyhow::Error {
    anyhow!("{}: {}", path.display(), msgs.join("; "))
}

pub fn scan(path: &Path, text: &str) -> Result<Scanned> {
    let allocator = Allocator::default();
    let ret = Parser::new(&allocator, text, source_type(path)).parse();
    if !ret.diagnostics.is_empty() {
        return Err(failure(path, ret.diagnostics.iter().map(|d| d.message.to_string()).collect()));
    }
    let rec = &ret.module_record;
    let mut statics: Vec<(u32, String)> = Vec::new();
    for (name, reqs) in rec.requested_modules.iter() {
        if let Some(first) = reqs.iter().filter(|r| !r.is_type).map(|r| r.statement_span.start).min() {
            statics.push((first, name.as_str().to_string()));
        }
    }
    statics.sort();
    let mut imports: Vec<(String, &'static str)> = statics.into_iter().map(|(_, n)| (n, "import-statement")).collect();
    let mut seen: std::collections::HashSet<String> = imports.iter().map(|i| i.0.clone()).collect();
    for d in rec.dynamic_imports.iter() {
        let raw = text.get(d.module_request.start as usize..d.module_request.end as usize).unwrap_or("").trim();
        let quoted = raw.len() >= 2 && matches!(raw.as_bytes()[0], b'"' | b'\'' | b'`') && raw.as_bytes()[raw.len() - 1] == raw.as_bytes()[0];
        if quoted && !raw.contains("${") {
            imports.push((raw[1..raw.len() - 1].to_string(), "dynamic-import"));
            seen.insert(raw[1..raw.len() - 1].to_string());
        }
    }
    let js = to_js(path, text, "overture/ui")?;
    if let Ok(r) = crate::esm::rewrite(path, &js) {
        for d in r.deps {
            if !seen.contains(&d) {
                seen.insert(d.clone());
                imports.push((d, "require-call"));
            }
        }
    }
    let mut exports: Vec<String> = Vec::new();
    for e in rec.local_export_entries.iter().chain(rec.indirect_export_entries.iter()) {
        if e.is_type {
            continue;
        }
        let name = match &e.export_name {
            oxc_syntax::module_record::ExportExportName::Name(n) => n.name.as_str().to_string(),
            oxc_syntax::module_record::ExportExportName::Default(_) => "default".to_string(),
            oxc_syntax::module_record::ExportExportName::Null => continue,
        };
        if !exports.contains(&name) {
            exports.push(name);
        }
    }
    Ok(Scanned { imports, exports })
}

pub fn minify(code: &str) -> Result<String> {
    let allocator = Allocator::default();
    let ret = Parser::new(&allocator, code, SourceType::unambiguous()).parse();
    if !ret.diagnostics.is_empty() {
        return Err(failure(Path::new("bundle"), ret.diagnostics.iter().map(|d| d.message.to_string()).collect()));
    }
    let out = Codegen::new().with_options(CodegenOptions { minify: true, comments: oxc_codegen::CommentOptions::disabled(), ..CodegenOptions::default() }).build(&ret.program);
    Ok(out.code)
}
