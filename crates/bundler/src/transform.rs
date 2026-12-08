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
