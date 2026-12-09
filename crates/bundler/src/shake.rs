use oxc_allocator::Allocator;
use oxc_ast::ast::*;
use oxc_ast_visit::{walk, Visit};
use oxc_parser::Parser;
use oxc_span::{GetSpan, SourceType};
use std::collections::{HashMap, HashSet};

pub enum Usage {
    All,
    Names(HashSet<String>),
}

impl Usage {
    pub fn merge(&mut self, other: Usage) {
        match (&mut *self, other) {
            (Usage::All, _) => {}
            (_, Usage::All) => *self = Usage::All,
            (Usage::Names(a), Usage::Names(b)) => a.extend(b),
        }
    }

    fn names(&self) -> Option<&HashSet<String>> {
        match self {
            Usage::All => None,
            Usage::Names(n) => Some(n),
        }
    }
}

pub struct Imports {
    pub all_deps: bool,
    pub per_spec: HashMap<String, Usage>,
}

fn wrap(body: &str, tla: bool) -> (String, usize) {
    let head = format!("{}function __ov_module(exports, module, __ov_require, require, __ov_dyn, __ov_meta, __filename, __dirname) {{\n", if tla { "async " } else { "" });
    let n = head.len();
    (format!("{head}{body}\n}}"), n)
}

fn jstr(v: oxc_str::JSStr<'_>) -> String {
    v.display().to_string()
}

struct Scan<'s> {
    heads: HashMap<String, String>,
    head_calls: HashSet<u32>,
    specs: &'s HashSet<String>,
    out: Imports,
}

impl<'s> Scan<'s> {
    fn note(&mut self, spec: &str, u: Usage) {
        match self.out.per_spec.get_mut(spec) {
            Some(cur) => cur.merge(u),
            None => {
                self.out.per_spec.insert(spec.to_string(), u);
            }
        }
    }
}

fn head_decl(d: &VariableDeclarator<'_>) -> Option<(String, String, u32)> {
    let id = d.id.get_binding_identifier()?;
    if !id.name.starts_with("__i") {
        return None;
    }
    let Expression::CallExpression(ns) = d.init.as_ref()? else { return None };
    let Expression::Identifier(f) = &ns.callee else { return None };
    if f.name != "__ov_ns" || ns.arguments.is_empty() || ns.arguments.len() > 2 {
        return None;
    }
    let Some(Expression::CallExpression(req)) = ns.arguments[0].as_expression() else { return None };
    let Expression::Identifier(r) = &req.callee else { return None };
    if (r.name != "__ov_require" && r.name != "require") || req.arguments.len() != 1 {
        return None;
    }
    let Some(Expression::StringLiteral(s)) = req.arguments[0].as_expression() else { return None };
    Some((id.name.to_string(), jstr(s.value), req.span.start))
}

impl<'a, 's> Visit<'a> for Scan<'s> {
    fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
        if let Expression::Identifier(id) = &it.callee {
            if matches!(id.name.as_str(), "require" | "__ov_require" | "__ov_dyn" | "__ov_wk") {
                if self.head_calls.contains(&it.span.start) {
                    return;
                }
                for a in &it.arguments {
                    match a.as_expression() {
                        Some(Expression::StringLiteral(s)) => {
                            let v = jstr(s.value);
                            if self.specs.contains(&v) {
                                self.note(&v, Usage::All);
                            }
                        }
                        Some(Expression::Identifier(i)) if matches!(i.name.as_str(), "require" | "__ov_require") => {}
                        Some(e) => {
                            self.out.all_deps = true;
                            self.visit_expression(e);
                        }
                        None => self.out.all_deps = true,
                    }
                }
                return;
            }
        }
        walk::walk_call_expression(self, it);
    }

    fn visit_static_member_expression(&mut self, it: &StaticMemberExpression<'a>) {
        if let Expression::Identifier(o) = &it.object {
            if let Some(spec) = self.heads.get(o.name.as_str()).cloned() {
                let mut s = HashSet::new();
                s.insert(it.property.name.to_string());
                self.note(&spec, Usage::Names(s));
                return;
            }
        }
        walk::walk_static_member_expression(self, it);
    }

    fn visit_computed_member_expression(&mut self, it: &ComputedMemberExpression<'a>) {
        if let (Expression::Identifier(o), Expression::StringLiteral(l)) = (&it.object, &it.expression) {
            if let Some(spec) = self.heads.get(o.name.as_str()).cloned() {
                let mut s = HashSet::new();
                s.insert(jstr(l.value));
                self.note(&spec, Usage::Names(s));
                return;
            }
        }
        walk::walk_computed_member_expression(self, it);
    }

    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        if let Some(spec) = self.heads.get(it.name.as_str()).cloned() {
            self.note(&spec, Usage::All);
        } else if matches!(it.name.as_str(), "require" | "__ov_require" | "__ov_dyn") {
            self.out.all_deps = true;
        }
    }
}

pub fn imports_of(body: &str, tla: bool, specs: &HashSet<String>) -> Imports {
    let all = |specs: &HashSet<String>| Imports { all_deps: true, per_spec: specs.iter().map(|s| (s.clone(), Usage::All)).collect() };
    let (src, _) = wrap(body, tla);
    let allocator = Allocator::default();
    let ret = Parser::new(&allocator, &src, SourceType::script()).parse();
    if !ret.diagnostics.is_empty() {
        return all(specs);
    }
    let Some(Statement::FunctionDeclaration(f)) = ret.program.body.first() else { return all(specs) };
    let Some(fb) = &f.body else { return all(specs) };
    let mut scan = Scan { heads: HashMap::new(), head_calls: HashSet::new(), specs, out: Imports { all_deps: false, per_spec: HashMap::new() } };
    for s in &fb.statements {
        if let Statement::VariableDeclaration(v) = s {
            for d in &v.declarations {
                if let Some((name, spec, at)) = head_decl(d) {
                    scan.heads.insert(name, spec);
                    scan.head_calls.insert(at);
                }
            }
        }
    }
    for s in &fb.statements {
        scan.visit_statement(s);
    }
    if scan.out.all_deps {
        for s in specs {
            scan.out.per_spec.insert(s.clone(), Usage::All);
        }
    }
    scan.out
}

struct Refs {
    refs: Vec<(String, u32)>,
}

impl<'a> Visit<'a> for Refs {
    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        self.refs.push((it.name.to_string(), it.span.start));
    }
}

fn pure(e: &Expression<'_>) -> bool {
    match e {
        Expression::BooleanLiteral(_)
        | Expression::NullLiteral(_)
        | Expression::NumericLiteral(_)
        | Expression::StringLiteral(_)
        | Expression::BigIntLiteral(_)
        | Expression::RegExpLiteral(_)
        | Expression::FunctionExpression(_)
        | Expression::ArrowFunctionExpression(_)
        | Expression::Identifier(_) => true,
        Expression::TemplateLiteral(t) => t.expressions.iter().all(pure),
        Expression::ParenthesizedExpression(p) => pure(&p.expression),
        Expression::UnaryExpression(u) => !matches!(u.operator, UnaryOperator::Delete) && pure(&u.argument),
        Expression::StaticMemberExpression(m) => pure(&m.object),
        Expression::ArrayExpression(a) => a.elements.iter().all(|x| match x {
            ArrayExpressionElement::SpreadElement(_) => false,
            ArrayExpressionElement::Elision(_) => true,
            other => other.as_expression().map(pure).unwrap_or(false),
        }),
        Expression::ObjectExpression(o) => o.properties.iter().all(|p| match p {
            ObjectPropertyKind::ObjectProperty(p) => static_key(&p.key) && pure(&p.value),
            ObjectPropertyKind::MethodProperty(m) => static_key(&m.key),
            ObjectPropertyKind::SpreadProperty(_) => false,
        }),
        Expression::LogicalExpression(l) => pure(&l.left) && pure(&l.right),
        Expression::ConditionalExpression(c) => pure(&c.test) && pure(&c.consequent) && pure(&c.alternate),
        Expression::BinaryExpression(b) => {
            !matches!(b.operator, BinaryOperator::In | BinaryOperator::Instanceof) && pure(&b.left) && pure(&b.right)
        }
        Expression::NewExpression(n) => {
            matches!(&n.callee, Expression::Identifier(i) if matches!(i.name.as_str(), "Map" | "Set" | "WeakMap" | "WeakSet" | "WeakRef" | "Object" | "Array"))
                && n.arguments.iter().all(|a| a.as_expression().map(pure).unwrap_or(false))
        }
        Expression::CallExpression(c) => match &c.callee {
            Expression::Identifier(i) => {
                matches!(i.name.as_str(), "Symbol" | "Object" | "Array" | "Number" | "String" | "Boolean")
                    && c.arguments.iter().all(|a| a.as_expression().map(pure).unwrap_or(false))
            }
            Expression::StaticMemberExpression(m) => {
                matches!((&m.object, m.property.name.as_str()), (Expression::Identifier(o), "create" | "freeze" | "for") if matches!(o.name.as_str(), "Object" | "Symbol"))
                    && c.arguments.iter().all(|a| a.as_expression().map(pure).unwrap_or(false))
            }
            _ => false,
        },
        _ => false,
    }
}

fn static_key(k: &PropertyKey<'_>) -> bool {
    matches!(
        k,
        PropertyKey::StaticIdentifier(_)
            | PropertyKey::StaticStringLiteral(_)
            | PropertyKey::StaticNumericLiteral(_)
            | PropertyKey::StaticBigIntLiteral(_)
            | PropertyKey::PrivateIdentifier(_)
    )
}

fn pure_class(c: &Class<'_>) -> bool {
    if !c.decorators.is_empty() {
        return false;
    }
    if let Some(s) = &c.heritage {
        if !matches!(s.expression, Expression::Identifier(_) | Expression::StaticMemberExpression(_)) {
            return false;
        }
    }
    c.body.body.iter().all(|m| match m {
        ClassElement::MethodDefinition(m) => static_key(&m.key) && m.decorators.is_empty(),
        ClassElement::PropertyDefinition(p) => !p.r#static && static_key(&p.key) && p.decorators.is_empty(),
        _ => false,
    })
}

struct Candidate {
    start: u32,
    end: u32,
    names: Vec<String>,
}

fn candidates(stmts: &[Statement<'_>], off: u32) -> Vec<Candidate> {
    let mut out = Vec::new();
    for s in stmts {
        let span = s.span();
        let (start, end) = (span.start - off, span.end - off);
        match s {
            Statement::FunctionDeclaration(f) => {
                if let Some(id) = &f.id {
                    out.push(Candidate { start, end, names: vec![id.name.to_string()] });
                }
            }
            Statement::ClassDeclaration(c) => {
                if let (Some(id), true) = (&c.id, pure_class(c)) {
                    out.push(Candidate { start, end, names: vec![id.name.to_string()] });
                }
            }
            Statement::VariableDeclaration(v) => {
                let mut names = Vec::new();
                let mut ok = true;
                for d in &v.declarations {
                    match (d.id.get_binding_identifier(), &d.init) {
                        (Some(id), None) => names.push(id.name.to_string()),
                        (Some(id), Some(e)) if pure(e) => names.push(id.name.to_string()),
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok && !names.is_empty() && !names.iter().any(|n| n.starts_with("__i")) {
                    out.push(Candidate { start, end, names });
                }
            }
            _ => {}
        }
    }
    out
}

struct Edit {
    start: u32,
    end: u32,
    text: String,
}

fn getter_edits(src: &str, stmts: &[Statement<'_>], off: u32, keep: Option<&HashSet<String>>, edits: &mut Vec<Edit>, dropped: &mut Vec<(u32, u32)>) {
    let Some(keep) = keep else { return };
    for s in stmts {
        let Statement::ExpressionStatement(es) = s else { continue };
        let Expression::CallExpression(c) = &es.expression else { continue };
        let Expression::Identifier(f) = &c.callee else { continue };
        if f.name != "__ov_export" || c.arguments.len() != 2 {
            continue;
        }
        let Some(Expression::ObjectExpression(o)) = c.arguments[1].as_expression() else { continue };
        let mut kept: Vec<String> = Vec::new();
        let mut drop: Vec<(u32, u32)> = Vec::new();
        let mut ok = true;
        for p in &o.properties {
            let ObjectPropertyKind::ObjectProperty(p) = p else {
                ok = false;
                break;
            };
            let name = match &p.key {
                PropertyKey::StaticStringLiteral(l) => Some(jstr(l.value)),
                PropertyKey::StaticIdentifier(i) => Some(i.name.to_string()),
                _ => None,
            };
            match name {
                Some(n) if !keep.contains(&n) => drop.push((p.span.start - off, p.span.end - off)),
                _ => kept.push(src[p.span.start as usize..p.span.end as usize].to_string()),
            }
        }
        if !ok || drop.is_empty() {
            continue;
        }
        let text = if kept.is_empty() { String::new() } else { format!("__ov_export(exports, {{{}}});", kept.join(", ")) };
        edits.push(Edit { start: es.span.start - off, end: es.span.end - off, text });
        dropped.extend(drop);
    }
}

pub struct Shaken {
    pub body: String,
    pub changed: bool,
}

pub fn shake(body: &str, tla: bool, usage: &Usage, prune_exports: bool, local: bool) -> Shaken {
    let unchanged = || Shaken { body: body.to_string(), changed: false };
    if body.contains("eval(") || body.contains("with (") || body.contains("new Function") {
        return unchanged();
    }
    let (src, off) = wrap(body, tla);
    let off = off as u32;
    let allocator = Allocator::default();
    let ret = Parser::new(&allocator, &src, SourceType::script()).parse();
    if !ret.diagnostics.is_empty() {
        return unchanged();
    }
    let Some(Statement::FunctionDeclaration(f)) = ret.program.body.first() else { return unchanged() };
    let Some(fb) = &f.body else { return unchanged() };
    let mut edits: Vec<Edit> = Vec::new();
    let mut dropped: Vec<(u32, u32)> = Vec::new();
    if prune_exports {
        getter_edits(&src, &fb.statements, off, usage.names(), &mut edits, &mut dropped);
    }
    if local {
        let cands = candidates(&fb.statements, off);
        let mut refs = Refs { refs: Vec::new() };
        for s in &fb.statements {
            refs.visit_statement(s);
        }
        let refs: Vec<(String, u32)> = refs.refs.into_iter().map(|(n, p)| (n, p.saturating_sub(off))).collect();
        let mut dead: Vec<bool> = vec![false; cands.len()];
        loop {
            let mut progress = false;
            for (i, c) in cands.iter().enumerate() {
                if dead[i] {
                    continue;
                }
                let live = c.names.iter().any(|n| {
                    refs.iter().any(|(rn, rp)| {
                        rn == n && !(*rp >= c.start && *rp < c.end) && !dropped.iter().any(|(a, b)| *rp >= *a && *rp < *b)
                    })
                });
                if !live {
                    dead[i] = true;
                    dropped.push((c.start, c.end));
                    progress = true;
                }
            }
            if !progress {
                break;
            }
        }
        for (i, c) in cands.iter().enumerate() {
            if dead[i] {
                edits.push(Edit { start: c.start, end: c.end, text: String::new() });
            }
        }
    }
    if edits.is_empty() {
        return unchanged();
    }
    edits.sort_by_key(|e| e.start);
    let mut out = String::with_capacity(body.len());
    let mut at = 0usize;
    for e in edits {
        let (a, b) = (e.start as usize, e.end as usize);
        if a < at || b > body.len() {
            continue;
        }
        out.push_str(&body[at..a]);
        out.push_str(&e.text);
        at = b;
    }
    out.push_str(&body[at..]);
    Shaken { changed: out != body, body: out }
}
