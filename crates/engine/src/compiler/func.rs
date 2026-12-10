use super::dispose::{using_kind, DISPOSABLES};
use super::scope::{bound_names, collect_annexb, AnnexB, collect_lexicals, collect_vars, function_decls, name_of};
use super::stmt::BindKind;
use super::scope::Res;
use super::{CResult, Compiler, FnState, Scope, ScopeKind};
use crate::bytecode::Op;
use crate::object::ClosureKind;
use crate::string::JsStr;
use oxc_ast::ast::*;

pub enum FnBody<'a, 'b> {
    Block(&'b FunctionBody<'a>),
    Stmts(&'b [Statement<'a>]),
    Module(&'b [Statement<'a>]),
    Expr(&'b Expression<'a>),
    Empty,
}

pub struct FnSpec<'a, 'b> {
    pub params: Option<&'b FormalParameters<'a>>,
    pub body: FnBody<'a, 'b>,
    pub kind: ClosureKind,
    pub name: JsStr,
    pub span: (u32, u32),
    pub self_name: Option<JsStr>,
    pub derived: bool,
    pub strict: bool,
    pub param_props: Vec<JsStr>,
    pub has_fields: bool,
    pub expr_name: Option<JsStr>,
}

fn declared_kind(generator: bool, is_async: bool) -> ClosureKind {
    match (generator, is_async) {
        (false, false) => ClosureKind::Normal,
        (true, false) => ClosureKind::Generator,
        (false, true) => ClosureKind::Async,
        (true, true) => ClosureKind::AsyncGenerator,
    }
}

fn escape_spells_eval(t: &str) -> bool {
    let mut from = 0;
    while let Some(off) = t[from..].find("\\u") {
        let i = from + off + 2;
        from = i;
        let rest = &t[i..];
        let hex = if let Some(r) = rest.strip_prefix('{') {
            match r.find('}') {
                Some(e) => &r[..e],
                None => return true,
            }
        } else {
            match rest.get(..4) {
                Some(h) => h,
                None => return true,
            }
        };
        match u32::from_str_radix(hex, 16) {
            Ok(v) if matches!(v, 0x65 | 0x76 | 0x61 | 0x6c) => return true,
            Ok(_) => {}
            Err(_) => return true,
        }
    }
    false
}

fn may_call_eval(t: &str) -> bool {
    if escape_spells_eval(t) {
        return true;
    }
    let b = t.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c >= 0x80;
    let mut from = 0;
    while let Some(off) = t[from..].find("eval") {
        let i = from + off;
        from = i + 4;
        if b.get(i + 4).is_some_and(|&c| ident(c)) || (i > 0 && ident(b[i - 1])) {
            continue;
        }
        let head = t[..i].trim_end();
        if head.ends_with('#') || (head.ends_with('.') && !head.ends_with("...")) {
            continue;
        }
        if head.split(|c: char| c.is_whitespace() || c == '*').filter(|w| !w.is_empty()).all(|w| matches!(w, "async" | "get" | "set" | "static")) {
            continue;
        }
        return true;
    }
    false
}

pub fn has_use_strict(directives: &[Directive<'_>]) -> bool {
    directives.iter().any(|d| d.directive.as_str() == "use strict")
}

impl<'s> Compiler<'s> {
    pub fn function_closure(&mut self, f: &Function<'_>, name: Option<JsStr>) -> CResult<()> {
        let own = f.id.as_ref().map(|i| name_of(i.name.as_str()));
        let display = own.clone().or(name).unwrap_or_else(JsStr::empty);
        let self_name = if f.r#type == FunctionType::FunctionExpression { own } else { None };
        let spec = FnSpec {
            params: Some(&f.params),
            body: match &f.body {
                Some(b) => FnBody::Block(b),
                None => FnBody::Empty,
            },
            kind: declared_kind(f.generator, f.r#async),
            name: display,
            span: (f.span.start, f.span.end),
            self_name,
            derived: false,
            strict: false,
            param_props: Vec::new(),
            has_fields: false,
            expr_name: None,
        };
        let idx = self.compile_function(spec)?;
        self.emit(Op::Closure(idx));
        Ok(())
    }

    pub fn method_closure(&mut self, f: &Function<'_>, name: Option<JsStr>, span: (u32, u32)) -> CResult<()> {
        let kind = match (f.generator, f.r#async) {
            (false, false) => ClosureKind::Method,
            (true, false) => ClosureKind::Generator,
            (false, true) => ClosureKind::Async,
            (true, true) => ClosureKind::AsyncGenerator,
        };
        let spec = FnSpec {
            params: Some(&f.params),
            body: match &f.body {
                Some(b) => FnBody::Block(b),
                None => FnBody::Empty,
            },
            kind,
            name: name.unwrap_or_else(JsStr::empty),
            span,
            self_name: None,
            derived: false,
            strict: false,
            param_props: Vec::new(),
            has_fields: false,
            expr_name: None,
        };
        let idx = self.compile_function(spec)?;
        self.emit(Op::Closure(idx));
        Ok(())
    }

    pub fn arrow_closure(&mut self, a: &ArrowFunctionExpression<'_>, name: Option<JsStr>) -> CResult<()> {
        let body = match &a.body {
            ArrowFunctionBody::FunctionBody(b) => FnBody::Block(b),
            other => FnBody::Expr(other.to_expression()),
        };
        let spec = FnSpec {
            params: Some(&a.params),
            body,
            kind: if a.r#async { ClosureKind::AsyncArrow } else { ClosureKind::Arrow },
            name: name.unwrap_or_else(JsStr::empty),
            span: (a.span.start, a.span.end),
            self_name: None,
            derived: false,
            strict: false,
            param_props: Vec::new(),
            has_fields: false,
            expr_name: None,
        };
        let idx = self.compile_function(spec)?;
        self.emit(Op::Closure(idx));
        Ok(())
    }

    fn declare_body_names(&mut self, vars: &[JsStr], using: bool, funcs: &[&Function<'_>], lex: &[(JsStr, bool)]) {
        for v in vars {
            if v.to_rust() == "arguments" && !self.f().is_arrow() && self.f().scopes[0].find(v).is_none() {
                self.resolve(v);
            }
            if self.f().scopes[0].find(v).is_none() {
                self.f().scopes[0].add(v.clone(), false, false);
            }
        }
        if using {
            self.f().scopes[0].add(name_of(DISPOSABLES), false, false);
        }
        for f in funcs.iter() {
            if let Some(id) = &f.id {
                self.f().scopes[0].add(name_of(id.name.as_str()), false, false);
            }
        }
        for (n, konst) in lex {
            let s = &mut self.f().scopes[0];
            match s.find(n) {
                Some(i) => {
                    s.tdz[i] = true;
                    s.konst[i] = *konst;
                }
                None => {
                    s.add(n.clone(), true, *konst);
                }
            }
        }
    }

    fn body_var_scope(&mut self, vars: &[JsStr], using: bool, fnames: &[JsStr], lex: &[(JsStr, bool)], params: &[JsStr]) {
        let mut sc = Scope::new(ScopeKind::Function);
        for v in vars {
            sc.add(v.clone(), false, false);
        }
        if using {
            sc.add(name_of(DISPOSABLES), false, false);
        }
        for f in fnames {
            sc.add(f.clone(), false, false);
        }
        for (n, konst) in lex {
            match sc.find(n) {
                Some(i) => {
                    sc.tdz[i] = true;
                    sc.konst[i] = *konst;
                }
                None => {
                    sc.add(n.clone(), true, *konst);
                }
            }
        }
        let args = JsStr::from("arguments");
        let arrow = self.f().is_arrow();
        let mut copies: Vec<(u32, u32)> = Vec::new();
        let mut seen: Vec<JsStr> = Vec::new();
        for v in vars {
            if seen.contains(v) || fnames.contains(v) {
                continue;
            }
            seen.push(v.clone());
            if !(params.contains(v) || (*v == args && !arrow)) {
                continue;
            }
            if let Res::Local { hops: 0, slot, .. } = self.resolve(v) {
                copies.push((slot, sc.find(v).unwrap() as u32));
            }
        }
        let idx = self.add_layout(sc.layout());
        self.f().scopes.push(sc);
        self.emit(Op::PushScope(idx));
        self.f().var_scope = self.f().scopes.len() - 1;
        for (from, to) in copies {
            self.emit(Op::GetVar(1, from));
            self.emit(Op::InitVar(0, to));
        }
    }

    pub fn compile_function(&mut self, spec: FnSpec<'_, '_>) -> CResult<u32> {
        let parent_strict = self.fns.last().map(|f| f.strict).unwrap_or(false);
        let body_strict = match &spec.body {
            FnBody::Block(b) => has_use_strict(&b.directives),
            _ => false,
        };
        let strict = parent_strict || spec.strict || body_strict;
        let is_module = matches!(spec.body, FnBody::Module(_));
        let mut st = FnState::new(spec.kind, strict, false);
        st.is_module = is_module;
        if let Some(info) = &self.module {
            if is_module {
                st.imports = info.import_index.clone();
            }
        }
        st.name = spec.name.clone();
        st.span = spec.span;
        st.derived = spec.derived;
        st.has_fields = spec.has_fields;
        st.field_init = spec.params.is_none() && spec.kind == ClosureKind::Method && matches!(spec.body, FnBody::Expr(_));
        self.fns.push(st);
        self.f().scopes.push(Scope::new(ScopeKind::Function));
        let placeholder = self.emit(Op::Nop);
        self.f().args_placeholder = Some(placeholder);
        let scan = match (spec.kind, spec.params, &spec.body) {
            (ClosureKind::ClassConstructor | ClosureKind::DerivedConstructor, Some(p), FnBody::Block(b)) => (p.span.start, b.span.end),
            _ => spec.span,
        };
        let mentions_eval = scan.1 == 0 || self.src.get(scan.0 as usize..scan.1 as usize).is_none_or(may_call_eval);
        if mentions_eval {
            self.f().sloppy_eval = !strict && !is_module;
            if !matches!(spec.kind, ClosureKind::Arrow | ClosureKind::AsyncArrow) && !is_module {
                for special in ["%this", "%newtarget", "%home", "%func", "arguments"] {
                    self.resolve(&JsStr::from(special));
                }
            }
        }

        let empty_items = Vec::new();
        let items: &[FormalParameter<'_>] = match spec.params {
            Some(p) => &p.items,
            None => &empty_items,
        };
        let rest = spec.params.and_then(|p| p.rest.as_ref());
        let mut simple_names = Vec::new();
        for p in items.iter() {
            bound_names(&p.pattern, &mut simple_names);
        }
        if let Some(r) = rest {
            bound_names(&r.rest.argument, &mut simple_names);
        }
        let statements: &[Statement<'_>] = match &spec.body {
            FnBody::Block(b) => &b.statements,
            FnBody::Stmts(s) | FnBody::Module(s) => s,
            _ => &[],
        };
        let mut vars = Vec::new();
        for s in statements {
            collect_vars(s, &mut vars);
        }
        if !strict {
            let mut annexb = AnnexB::default();
            let mut reserved = simple_names.clone();
            if !self.f().sloppy_eval {
                reserved.push(JsStr::from("arguments"));
            }
            collect_annexb(statements, &reserved, &mut annexb);
            vars.extend(annexb.names.iter().cloned());
            self.f().annexb = annexb.names;
            self.f().annexb_spans = annexb.spans;
        }
        let using = using_kind(statements);
        let funcs = function_decls(statements);
        let mut lex = Vec::new();
        collect_lexicals(statements, false, &mut lex);
        if let Some(n) = &spec.self_name {
            let shadowed = simple_names.contains(n)
                || vars.contains(n)
                || lex.iter().any(|(l, _)| l == n)
                || funcs.iter().any(|f| f.id.as_ref().is_some_and(|i| name_of(i.name.as_str()) == *n));
            if !shadowed {
                let slot = self.f().scopes[0].add(n.clone(), false, true);
                self.f().scopes[0].fname = Some(slot);
                self.f().self_slot = Some(slot as u32);
            }
        }
        let has_defaults = items.iter().any(|p| p.initializer.is_some() || !matches!(p.pattern, BindingPattern::BindingIdentifier(_)));
        for n in simple_names.iter() {
            self.f().scopes[0].add(n.clone(), has_defaults, false);
        }
        self.f().simple_params = rest.is_none() && !has_defaults;
        if !strict && rest.is_none() && !has_defaults && !matches!(spec.kind, ClosureKind::Arrow | ClosureKind::AsyncArrow) {
            let mut seen: Vec<JsStr> = Vec::new();
            let mut slots = vec![u32::MAX; items.len()];
            for (i, p) in items.iter().enumerate().rev() {
                if let BindingPattern::BindingIdentifier(b) = &p.pattern {
                    let name = name_of(b.name.as_str());
                    if !seen.contains(&name) {
                        if let Some(slot) = self.f().scopes[0].find(&name) {
                            slots[i] = slot as u32;
                        }
                        seen.push(name);
                    }
                }
            }
            self.f().param_slots = slots;
        }
        let mut length = 0u32;
        for p in items.iter() {
            if p.initializer.is_some() || matches!(p.pattern, BindingPattern::AssignmentPattern(_)) {
                break;
            }
            length += 1;
        }
        self.f().param_count = length;

        if is_module {
            self.module_scope();
        }
        if !has_defaults {
            self.declare_body_names(&vars, using.is_some(), &funcs, &lex);
        }

        self.f().in_params = true;
        for (i, p) in items.iter().enumerate() {
            self.emit(Op::GetArg(i as u32));
            if let Some(init) = &p.initializer {
                let hint = match &p.pattern {
                    BindingPattern::BindingIdentifier(b) => Some(name_of(b.name.as_str())),
                    _ => None,
                };
                self.default_value(init, hint.as_ref())?;
            }
            self.bind_pattern(&p.pattern, BindKind::Init)?;
        }
        if let Some(r) = rest {
            self.emit(Op::GetRestArgs(items.len() as u32));
            self.bind_pattern(&r.rest.argument, BindKind::Init)?;
        }
        self.f().in_params = false;
        if has_defaults {
            let fnames: Vec<JsStr> = funcs.iter().filter_map(|f| f.id.as_ref().map(|i| name_of(i.name.as_str()))).collect();
            let args = JsStr::from("arguments");
            let arrow = self.f().is_arrow();
            let clash = vars.iter().chain(fnames.iter()).any(|v| simple_names.contains(v) || (*v == args && !arrow));
            if !is_module && (clash || self.f().sloppy_eval) {
                self.body_var_scope(&vars, using.is_some(), &fnames, &lex, &simple_names);
            } else {
                self.declare_body_names(&vars, using.is_some(), &funcs, &lex);
            }
        }
        for n in spec.param_props.iter() {
            let i = self.str_idx(n);
            self.load_this();
            self.load_name(n);
            self.emit(Op::SetProp(i));
            self.emit(Op::Pop);
        }
        if matches!(spec.kind, ClosureKind::Generator | ClosureKind::AsyncGenerator) {
            self.emit(Op::GeneratorStart);
        }
        for f in funcs {
            match &f.id {
                Some(id) => {
                    self.function_closure(f, None)?;
                    self.store_name(&name_of(id.name.as_str()), true);
                }
                None => {
                    self.function_closure(f, Some(name_of("default")))?;
                    self.store_name(&name_of("*default*"), true);
                }
            }
        }
        if is_module {
            self.emit(Op::GeneratorStart);
        }
        match &spec.body {
            FnBody::Block(_) | FnBody::Stmts(_) | FnBody::Module(_) => {
                let run = |c: &mut Self| -> CResult<()> {
                    for s in statements.iter() {
                        c.stmt(s)?;
                    }
                    Ok(())
                };
                match using {
                    Some(is_async) => self.disposal_scope(is_async, run)?,
                    None => run(self)?,
                }
                self.emit(Op::Undefined);
                self.emit(Op::Return);
            }
            FnBody::Expr(e) => {
                self.named_expr(e, spec.expr_name.as_ref())?;
                self.emit(Op::Return);
            }
            FnBody::Empty => {
                self.emit(Op::Undefined);
                self.emit(Op::Return);
            }
        }
        let code = self.finish_fn();
        let f = self.f();
        f.funcs.push(code);
        Ok((f.funcs.len() - 1) as u32)
    }
}
