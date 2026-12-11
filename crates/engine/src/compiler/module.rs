use super::func::{FnBody, FnSpec};
use super::scope::{bound_names, name_of};
use super::{fail, jsstr, CResult, Compiler, FnState};
use crate::bytecode::Op;
use crate::module::code::{IndirectExport, ModuleCode, NamedImport};
use crate::object::ClosureKind;
use crate::string::JsStr;
use oxc_allocator::Allocator;
use oxc_ast::ast::*;
use oxc_parser::{ParseOptions, Parser};
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;
use rustc_hash::FxHashMap;
use std::rc::Rc;

pub struct Info {
    pub import_index: FxHashMap<JsStr, u32>,
    pub import_locals: Vec<JsStr>,
}

struct Analysis {
    requests: Vec<JsStr>,
    request_defer: Vec<bool>,
    request_type: Vec<Option<JsStr>>,
    named_imports: Vec<NamedImport>,
    ns_imports: Vec<(usize, JsStr)>,
    local_exports: Vec<(JsStr, JsStr)>,
    indirect_exports: Vec<IndirectExport>,
    star_exports: Vec<usize>,
}

fn attribute_type(clause: Option<&WithClause<'_>>) -> Option<JsStr> {
    let clause = clause?;
    clause.with_entries.iter().find_map(|entry| {
        let key = match &entry.key {
            ImportAttributeKey::Identifier(i) => i.name.to_string(),
            ImportAttributeKey::StringLiteral(s) => jsstr(s.value).to_rust(),
        };
        (key == "type").then(|| jsstr(entry.value.value))
    })
}

fn export_name(n: &ModuleExportName<'_>) -> JsStr {
    match n {
        ModuleExportName::IdentifierName(i) => name_of(i.name.as_str()),
        ModuleExportName::IdentifierReference(i) => name_of(i.name.as_str()),
        ModuleExportName::StringLiteral(s) => jsstr(s.value),
    }
}

impl Analysis {
    fn request(&mut self, spec: JsStr, defer: bool, ty: Option<JsStr>) -> usize {
        let found = (0..self.requests.len())
            .find(|&i| self.requests[i] == spec && self.request_defer[i] == defer && self.request_type[i] == ty);
        match found {
            Some(i) => i,
            None => {
                self.requests.push(spec);
                self.request_defer.push(defer);
                self.request_type.push(ty);
                self.requests.len() - 1
            }
        }
    }

    fn statement(&mut self, s: &Statement<'_>) {
        match s {
            Statement::ImportDeclaration(d) => {
                let req = self.request(
                    jsstr(d.source.value),
                    matches!(d.phase, Some(ImportPhase::Defer)),
                    attribute_type(d.with_clause.as_deref()),
                );
                let Some(specs) = &d.specifiers else { return };
                for spec in specs.iter() {
                    match spec {
                        ImportDeclarationSpecifier::ImportSpecifier(i) => self.named_imports.push(NamedImport {
                            request: req,
                            name: export_name(&i.imported),
                            local: name_of(i.local.name.as_str()),
                        }),
                        ImportDeclarationSpecifier::ImportDefaultSpecifier(i) => {
                            self.named_imports.push(NamedImport {
                                request: req,
                                name: name_of("default"),
                                local: name_of(i.local.name.as_str()),
                            })
                        }
                        ImportDeclarationSpecifier::ImportNamespaceSpecifier(i) => {
                            self.ns_imports.push((req, name_of(i.local.name.as_str())))
                        }
                    }
                }
            }
            Statement::ExportFromDeclaration(e) => {
                let req = self.request(jsstr(e.source.value), false, attribute_type(e.with_clause.as_deref()));
                for sp in e.specifiers.iter() {
                    self.indirect_exports.push(IndirectExport {
                        export: export_name(&sp.exported),
                        request: req,
                        name: Some(export_name(&sp.local)),
                    });
                }
            }
            Statement::ExportDeclaration(e) => match &e.declaration {
                Declaration::VariableDeclaration(d) => {
                    let mut names = Vec::new();
                    for decl in d.declarations.iter() {
                        bound_names(&decl.id, &mut names);
                    }
                    for n in names {
                        self.local_exports.push((n.clone(), n));
                    }
                }
                Declaration::FunctionDeclaration(f) => {
                    if let Some(id) = &f.id {
                        let n = name_of(id.name.as_str());
                        self.local_exports.push((n.clone(), n));
                    }
                }
                Declaration::ClassDeclaration(c) => {
                    if let Some(id) = &c.id {
                        let n = name_of(id.name.as_str());
                        self.local_exports.push((n.clone(), n));
                    }
                }
                _ => {}
            },
            Statement::ExportNamedDeclaration(e) => {
                for sp in e.specifiers.iter() {
                    self.local_exports.push((export_name(&sp.exported), export_name(&sp.local)));
                }
            }
            Statement::ExportDefaultDeclaration(e) => {
                let local = match &e.declaration {
                    ExportDefaultDeclarationKind::FunctionDeclaration(f) => f.id.as_ref().map(|i| i.name.as_str()),
                    ExportDefaultDeclarationKind::ClassDeclaration(c) => c.id.as_ref().map(|i| i.name.as_str()),
                    _ => None,
                };
                let local = local.map_or_else(|| name_of("*default*"), name_of);
                self.local_exports.push((name_of("default"), local));
            }
            Statement::ExportAllDeclaration(e) => {
                let req = self.request(jsstr(e.source.value), false, attribute_type(e.with_clause.as_deref()));
                match &e.exported {
                    Some(n) => {
                        self.indirect_exports.push(IndirectExport { export: export_name(n), request: req, name: None })
                    }
                    None => self.star_exports.push(req),
                }
            }
            _ => {}
        }
    }

    fn finish(&mut self) {
        let exports = std::mem::take(&mut self.local_exports);
        for (export, local) in exports {
            if let Some((req, _)) = self.ns_imports.iter().find(|(_, l)| *l == local) {
                self.indirect_exports.push(IndirectExport { export, request: *req, name: None });
            } else if let Some(ni) = self.named_imports.iter().find(|n| n.local == local) {
                self.indirect_exports.push(IndirectExport {
                    export,
                    request: ni.request,
                    name: Some(ni.name.clone()),
                });
            } else {
                self.local_exports.push((export, local));
            }
        }
    }
}

pub fn compile_module(source: &str, origin: Rc<str>) -> CResult<ModuleCode> {
    let allocator = Allocator::default();
    let options = ParseOptions { parse_regular_expression: true, ..ParseOptions::default() };
    let ret = Parser::new(&allocator, source, SourceType::default().with_module(true)).with_options(options).parse();
    if ret.fatal_error || ret.diagnostics.has_errors() {
        let msg = ret.diagnostics.iter().next().map(|d| d.to_string()).unwrap_or_else(|| "parse error".into());
        return fail(format!("SyntaxError: {msg}"));
    }
    let semantic = SemanticBuilder::new().with_check_syntax_error(true).build(&ret.program);
    if let Some(d) = semantic.diagnostics.first() {
        return fail(format!("SyntaxError: {d}"));
    }
    let mut a = Analysis {
        requests: Vec::new(),
        request_defer: Vec::new(),
        request_type: Vec::new(),
        named_imports: Vec::new(),
        ns_imports: Vec::new(),
        local_exports: Vec::new(),
        indirect_exports: Vec::new(),
        star_exports: Vec::new(),
    };
    for s in ret.program.body.iter() {
        a.statement(s);
    }
    a.finish();
    let mut import_index = FxHashMap::default();
    let mut import_locals = Vec::new();
    for (i, n) in a.named_imports.iter().enumerate() {
        import_index.insert(n.local.clone(), i as u32);
        import_locals.push(n.local.clone());
    }
    for (_, l) in a.ns_imports.iter() {
        import_locals.push(l.clone());
    }
    let mut c = Compiler {
        src: source,
        src_rc: Rc::from(source),
        fns: Vec::new(),
        origin,
        module: Some(Info { import_index, import_locals }),
        lines: crate::srcpos::LineMap::new(source),
        selfhost: false,
    };
    let code = c.module_function(&ret.program)?;
    let has_tla = code.ops.iter().any(|o| matches!(o, Op::Await | Op::GetAsyncIterator | Op::ForAwaitNext));
    for s in a.requests.iter().chain(a.request_type.iter().flatten()).chain(a.ns_imports.iter().map(|x| &x.1)) {
        crate::gc::root::perm(s.word());
    }
    for (x, y) in a.local_exports.iter() {
        crate::gc::root::perm(x.word());
        crate::gc::root::perm(y.word());
    }
    for n in a.named_imports.iter() {
        crate::gc::root::perm(n.name.word());
        crate::gc::root::perm(n.local.word());
    }
    for e in a.indirect_exports.iter() {
        crate::gc::root::perm(e.export.word());
        if let Some(n) = &e.name {
            crate::gc::root::perm(n.word());
        }
    }
    Ok(ModuleCode {
        code,
        requests: a.requests,
        request_defer: a.request_defer,
        request_type: a.request_type,
        named_imports: a.named_imports,
        ns_imports: a.ns_imports,
        local_exports: a.local_exports,
        indirect_exports: a.indirect_exports,
        star_exports: a.star_exports,
        has_tla,
    })
}

impl<'s> Compiler<'s> {
    fn module_function(&mut self, p: &Program<'_>) -> CResult<Rc<crate::bytecode::FuncCode>> {
        self.fns.push(FnState::new(ClosureKind::Normal, true, true));
        let spec = FnSpec {
            params: None,
            body: FnBody::Module(&p.body),
            kind: ClosureKind::Async,
            name: JsStr::empty(),
            span: (p.span.start, p.span.end),
            self_name: None,
            derived: false,
            strict: true,
            param_props: Vec::new(),
            has_fields: false,
            expr_name: None,
        };
        let idx = self.compile_function(spec)?;
        Ok(self.fns[0].funcs[idx as usize].clone())
    }

    pub fn module_scope(&mut self) {
        let locals = self.module.as_ref().map(|m| m.import_locals.clone()).unwrap_or_default();
        let sc = &mut self.f().scopes[0];
        sc.add(name_of("%imports"), false, false);
        sc.add(name_of("*default*"), true, false);
        for l in locals {
            sc.add(l, false, true);
        }
    }

    pub fn export_statement(&mut self, s: &Statement<'_>) -> CResult<()> {
        match s {
            Statement::ExportDeclaration(e) => match &e.declaration {
                Declaration::VariableDeclaration(d) => self.var_decl(d)?,
                Declaration::ClassDeclaration(c) => self.class_declaration(c)?,
                _ => {}
            },
            Statement::ExportDefaultDeclaration(e) => match &e.declaration {
                ExportDefaultDeclarationKind::FunctionDeclaration(_) => {}
                ExportDefaultDeclarationKind::ClassDeclaration(c) => match &c.id {
                    Some(id) => {
                        self.class_expr(c, None)?;
                        self.store_name(&name_of(id.name.as_str()), true);
                    }
                    None => {
                        self.class_expr(c, Some(name_of("default")))?;
                        self.store_name(&name_of("*default*"), true);
                    }
                },
                other => {
                    let hint = name_of("default");
                    self.named_expr(other.to_expression(), Some(&hint))?;
                    self.store_name(&name_of("*default*"), true);
                }
            },
            _ => {}
        }
        Ok(())
    }
}
