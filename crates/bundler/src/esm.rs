use anyhow::{anyhow, Result};
use oxc_allocator::Allocator;
use oxc_ast::ast::*;
use oxc_ast::AstKind;
use oxc_ast_visit::{walk, Visit};
use oxc_parser::Parser;
use oxc_semantic::SemanticBuilder;
use oxc_span::{GetSpan, SourceType, Span};
use std::collections::HashMap;
use std::path::Path;

pub struct Rewritten {
    pub globals: Vec<String>,
    pub code: String,
    pub deps: Vec<String>,
    pub is_esm: bool,
    pub has_tla: bool,
    pub bun_props: Vec<String>,
    pub bun_all: bool,
    pub workers: Vec<String>,
}

struct Edit {
    start: u32,
    end: u32,
    text: String,
}

#[derive(Default)]
struct Scan {
    requires: Vec<String>,
    dynamic: Vec<(Span, Option<String>, Span)>,
    metas: Vec<Span>,
    workers: Vec<(Span, String)>,
    depth: u32,
    tla: bool,
    bun_props: Vec<String>,
    bun_all: bool,
}

impl<'a> Visit<'a> for Scan {
    fn visit_static_member_expression(&mut self, it: &StaticMemberExpression<'a>) {
        if let Expression::Identifier(id) = &it.object {
            if id.name == "Bun" {
                self.bun_props.push(it.property.name.to_string());
                return;
            }
        }
        walk::walk_static_member_expression(self, it);
    }

    fn visit_unary_expression(&mut self, it: &UnaryExpression<'a>) {
        if it.operator == UnaryOperator::Typeof {
            if let Expression::Identifier(id) = &it.argument {
                if id.name == "Bun" {
                    return;
                }
            }
        }
        walk::walk_unary_expression(self, it);
    }

    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        if it.name == "Bun" {
            self.bun_all = true;
        }
    }

    fn visit_function(&mut self, it: &Function<'a>, flags: oxc_semantic::ScopeFlags) {
        self.depth += 1;
        walk::walk_function(self, it, flags);
        self.depth -= 1;
    }

    fn visit_arrow_function_expression(&mut self, it: &ArrowFunctionExpression<'a>) {
        self.depth += 1;
        walk::walk_arrow_function_expression(self, it);
        self.depth -= 1;
    }

    fn visit_await_expression(&mut self, it: &AwaitExpression<'a>) {
        if self.depth == 0 {
            self.tla = true;
        }
        walk::walk_await_expression(self, it);
    }

    fn visit_for_of_statement(&mut self, it: &ForOfStatement<'a>) {
        if self.depth == 0 && it.r#await {
            self.tla = true;
        }
        walk::walk_for_of_statement(self, it);
    }

    fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
        if let Expression::Identifier(id) = &it.callee {
            if id.name == "require" && it.arguments.len() == 1 {
                if let Some(Expression::StringLiteral(s)) = it.arguments[0].as_expression() {
                    self.requires.push(jstr(s.value));
                }
            }
        }
        if let Expression::StaticMemberExpression(m) = &it.callee {
            if m.property.name == "resolve" && matches!(&m.object, Expression::Identifier(o) if o.name == "require") && it.arguments.len() >= 1 {
                if let Some(Expression::StringLiteral(s)) = it.arguments[0].as_expression() {
                    self.requires.push(jstr(s.value));
                }
            }
        }
        walk::walk_call_expression(self, it);
    }

    fn visit_new_expression(&mut self, it: &NewExpression<'a>) {
        let is_worker = match &it.callee {
            Expression::Identifier(id) => id.name == "Worker",
            Expression::StaticMemberExpression(m) => m.property.name == "Worker",
            _ => false,
        };
        if is_worker {
            if let Some(first) = it.arguments.first().and_then(|a| a.as_expression()) {
                let spec = match first {
                    Expression::StringLiteral(s) => Some(jstr(s.value)),
                    Expression::NewExpression(u) if matches!(&u.callee, Expression::Identifier(i) if i.name == "URL") && u.arguments.len() == 2 => {
                        match (u.arguments[0].as_expression(), u.arguments[1].as_expression()) {
                            (Some(Expression::StringLiteral(s)), Some(Expression::StaticMemberExpression(m)))
                                if m.property.name == "url" && matches!(m.object, Expression::ImportMeta(_)) =>
                            {
                                Some(jstr(s.value))
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                };
                if let Some(spec) = spec {
                    if spec.starts_with("./") || spec.starts_with("../") || spec.starts_with('/') {
                        self.workers.push((first.span(), spec));
                    }
                }
            }
        }
        walk::walk_new_expression(self, it);
    }

    fn visit_import_expression(&mut self, it: &ImportExpression<'a>) {
        let lit = match &it.source {
            Expression::StringLiteral(s) => Some(jstr(s.value)),
            _ => None,
        };
        self.dynamic.push((it.span, lit, it.source.span()));
        walk::walk_import_expression(self, it);
    }

    fn visit_import_meta(&mut self, it: &ImportMeta) {
        self.metas.push(it.span);
    }
}

fn jstr(v: oxc_str::JSStr<'_>) -> String {
    v.display().to_string()
}

fn valid_ident(s: &str) -> bool {
    let mut c = s.chars();
    match c.next() {
        Some(f) if f.is_alphabetic() || f == '_' || f == '$' => c.all(|x| x.is_alphanumeric() || x == '_' || x == '$'),
        _ => false,
    }
}

fn member(base: &str, name: &str) -> String {
    if valid_ident(name) {
        format!("{base}.{name}")
    } else {
        format!("{base}[{}]", quote(name))
    }
}

pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn export_name(n: &ModuleExportName) -> String {
    match n {
        ModuleExportName::IdentifierName(i) => i.name.to_string(),
        ModuleExportName::IdentifierReference(i) => i.name.to_string(),
        ModuleExportName::StringLiteral(s) => jstr(s.value),
    }
}

fn binding_names(p: &BindingPattern<'_>, out: &mut Vec<String>) {
    for id in p.get_binding_identifiers() {
        out.push(id.name.to_string());
    }
}

struct ImportInfo {
    var: String,
    kind: Kind,
}

enum Kind {
    Namespace,
    Default,
    Named(String),
}

impl ImportInfo {
    fn expr(&self) -> String {
        match &self.kind {
            Kind::Namespace => self.var.clone(),
            Kind::Default => format!("{}.default", self.var),
            Kind::Named(n) => member(&self.var, n),
        }
    }
}

fn node_esm_file(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str());
    if ext == Some("mjs") {
        return true;
    }
    if ext == Some("cjs") {
        return false;
    }
    let mut dir = path.parent();
    while let Some(d) = dir {
        let pj = d.join("package.json");
        if pj.is_file() {
            return std::fs::read_to_string(&pj).map(|t| t.replace(' ', "").contains("\"type\":\"module\"")).unwrap_or(false);
        }
        dir = d.parent();
    }
    false
}

pub fn rewrite(path: &Path, js: &str) -> Result<Rewritten> {
    let node_esm = node_esm_file(path);
    let allocator = Allocator::default();
    let ret = Parser::new(&allocator, js, SourceType::unambiguous()).parse();
    if !ret.diagnostics.is_empty() {
        let msgs: Vec<String> = ret.diagnostics.iter().map(|d| d.message.to_string()).collect();
        return Err(anyhow!("{}: {}", path.display(), msgs.join("; ")));
    }
    let program = ret.program;
    let is_esm = program.source_type.is_module() && ret.module_record.has_module_syntax;
    let req = if is_esm { "__ov_require" } else { "require" };
    let mut scan = Scan::default();
    scan.visit_program(&program);

    let mut deps: Vec<String> = Vec::new();
    let mut dep = |s: &str, deps: &mut Vec<String>| {
        if !deps.iter().any(|d| d == s) {
            deps.push(s.to_string());
        }
    };
    for r in &scan.requires {
        dep(r, &mut deps);
    }
    for (_, lit, _) in &scan.dynamic {
        if let Some(l) = lit {
            dep(l, &mut deps);
        }
    }

    for (_, spec) in &scan.workers {
        dep(spec, &mut deps);
    }

    let mut edits: Vec<Edit> = Vec::new();
    let mut removed: Vec<(u32, u32)> = Vec::new();
    let mut head = String::new();
    let mut getters: Vec<(String, String)> = Vec::new();
    let mut stars: Vec<String> = Vec::new();

    let sem = SemanticBuilder::new().with_build_nodes(true).build(&program);
    let semantic = sem.semantic;
    let globals: Vec<String> = semantic.scoping().root_unresolved_references().keys().map(|k| k.to_string()).collect();
    if is_esm {
        let mut imports: HashMap<String, ImportInfo> = HashMap::new();
        let mut counter = 0usize;
        let mut sources: HashMap<String, String> = HashMap::new();
        let mut var_for = |spec: &str, head: &mut String, deps: &mut Vec<String>, counter: &mut usize| -> String {
            if let Some(v) = sources.get(spec) {
                return v.clone();
            }
            let v = format!("__i{counter}");
            *counter += 1;
            dep(spec, deps);
            head.push_str(&format!("var {v} = __ov_ns({req}({}){});\n", quote(spec), if node_esm { ", 1" } else { "" }));
            sources.insert(spec.to_string(), v.clone());
            v
        };
        let mut import_symbols = Vec::new();
        for stmt in &program.body {
            match stmt {
                Statement::ImportDeclaration(d) => {
                    removed.push((d.span.start, d.span.end));
                    let spec = jstr(d.source.value);
                    let v = var_for(&spec, &mut head, &mut deps, &mut counter);
                    if let Some(specs) = &d.specifiers {
                        for s in specs {
                            let (local, kind) = match s {
                                ImportDeclarationSpecifier::ImportSpecifier(i) => {
                                    let n = export_name(&i.imported);
                                    (&i.local, if n == "default" { Kind::Default } else { Kind::Named(n) })
                                }
                                ImportDeclarationSpecifier::ImportDefaultSpecifier(i) => (&i.local, Kind::Default),
                                ImportDeclarationSpecifier::ImportNamespaceSpecifier(i) => (&i.local, Kind::Namespace),
                            };
                            let info = ImportInfo { var: v.clone(), kind };
                            if let Some(sym) = local.symbol_id.get() {
                                import_symbols.push((sym, info.expr()));
                            }
                            imports.insert(local.name.to_string(), info);
                        }
                    }
                }
                Statement::ExportDeclaration(d) => {
                    removed.push((d.span.start, d.declaration.span().start));
                    let mut names = Vec::new();
                    match &d.declaration {
                        Declaration::VariableDeclaration(v) => {
                            for x in &v.declarations {
                                binding_names(&x.id, &mut names);
                            }
                        }
                        Declaration::FunctionDeclaration(f) => {
                            if let Some(i) = &f.id {
                                names.push(i.name.to_string());
                            }
                        }
                        Declaration::ClassDeclaration(c) => {
                            if let Some(i) = &c.id {
                                names.push(i.name.to_string());
                            }
                        }
                        _ => {}
                    }
                    for n in names {
                        getters.push((n.clone(), n));
                    }
                }
                Statement::ExportFromDeclaration(d) => {
                    removed.push((d.span.start, d.span.end));
                    let v = var_for(&jstr(d.source.value), &mut head, &mut deps, &mut counter);
                    for s in &d.specifiers {
                        let local = export_name(&s.local);
                        let expr = if local == "default" { format!("{v}.default") } else { member(&v, &local) };
                        getters.push((export_name(&s.exported), expr));
                    }
                }
                Statement::ExportNamedDeclaration(d) => {
                    removed.push((d.span.start, d.span.end));
                    for s in &d.specifiers {
                        let local = export_name(&s.local);
                        let expr = imports.get(&local).map(|i| i.expr()).unwrap_or(local);
                        getters.push((export_name(&s.exported), expr));
                    }
                }
                Statement::ExportDefaultDeclaration(d) => match &d.declaration {
                    ExportDefaultDeclarationKind::FunctionDeclaration(f) if f.id.is_some() => {
                        removed.push((d.span.start, f.span.start));
                        getters.push(("default".into(), f.id.as_ref().unwrap().name.to_string()));
                    }
                    ExportDefaultDeclarationKind::ClassDeclaration(c) if c.id.is_some() => {
                        removed.push((d.span.start, c.span.start));
                        getters.push(("default".into(), c.id.as_ref().unwrap().name.to_string()));
                    }
                    other => {
                        let inner = other.span();
                        edits.push(Edit { start: d.span.start, end: inner.start, text: "var __default = ".to_string() });
                        let mut end = d.span.end;
                        if !js[..end as usize].trim_end().ends_with(';') {
                            end = inner.end;
                            edits.push(Edit { start: end, end, text: ";".to_string() });
                        }
                        getters.push(("default".into(), "__default".into()));
                    }
                },
                Statement::ExportAllDeclaration(d) => {
                    removed.push((d.span.start, d.span.end));
                    let v = var_for(&jstr(d.source.value), &mut head, &mut deps, &mut counter);
                    match &d.exported {
                        Some(n) => getters.push((export_name(n), v)),
                        None => stars.push(v),
                    }
                }
                _ => {}
            }
        }
        for (sym, expr) in import_symbols {
            for r in semantic.scoping().get_resolved_references(sym) {
                let node = semantic.nodes().get_node(r.node_id());
                let span = node.kind().span();
                let parent = semantic.nodes().parent_kind(r.node_id());
                let text = match parent {
                    AstKind::ObjectProperty(p) if p.shorthand => format!("{}: {}", &js[span.start as usize..span.end as usize], expr),
                    AstKind::CallExpression(c) if c.callee.span() == span => format!("(0, {expr})"),
                    AstKind::TaggedTemplateExpression(t) if t.tag.span() == span => format!("(0, {expr})"),
                    _ => expr.clone(),
                };
                edits.push(Edit { start: span.start, end: span.end, text });
            }
        }
    }

    for (span, lit, src) in &scan.dynamic {
        let inner = &js[src.start as usize..src.end as usize];
        let text = match lit {
            Some(l) => format!("__ov_dyn({})", quote(l)),
            None => format!("__ov_dyn({inner})"),
        };
        edits.push(Edit { start: span.start, end: span.end, text });
    }
    for (span, spec) in &scan.workers {
        edits.push(Edit { start: span.start, end: span.end, text: format!("__ov_wk({req}, {})", quote(spec)) });
    }
    for m in &scan.metas {
        edits.push(Edit { start: m.start, end: m.end, text: "__ov_meta".to_string() });
    }
    for (s, e) in &removed {
        edits.push(Edit { start: *s, end: *e, text: String::new() });
    }
    let mut ranges = removed.clone();
    ranges.sort();
    edits.retain(|e| {
        let is_removal = e.text.is_empty() && ranges.iter().any(|r| r.0 == e.start && r.1 == e.end);
        is_removal || !ranges.iter().any(|r| e.start >= r.0 && e.end <= r.1)
    });
    edits.sort_by_key(|e| (e.start, e.end));
    let mut body = String::with_capacity(js.len() + 256);
    let mut at = 0usize;
    for e in &edits {
        if (e.start as usize) < at {
            continue;
        }
        body.push_str(&js[at..e.start as usize]);
        body.push_str(&e.text);
        at = e.end as usize;
    }
    body.push_str(&js[at..]);

    let mut code = String::new();
    if is_esm {
        code.push_str("\"use strict\";\n");
        code.push_str("Object.defineProperty(exports, \"__esModule\", { value: true });\n");
        if !getters.is_empty() {
            code.push_str("__ov_export(exports, {");
            let items: Vec<String> = getters.iter().map(|(n, e)| format!("{}: () => {}", quote(n), e)).collect();
            code.push_str(&items.join(", "));
            code.push_str("});\n");
        }
        code.push_str(&head);
        for s in &stars {
            code.push_str(&format!("__ov_star(exports, {s});\n"));
        }
    }
    code.push_str(&body);
    Ok(Rewritten { globals, code, deps, is_esm, has_tla: scan.tla, bun_props: scan.bun_props, bun_all: scan.bun_all, workers: scan.workers.iter().map(|w| w.1.clone()).collect() })
}
