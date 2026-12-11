use super::{CResult, Compiler, Scope, ScopeKind};
use crate::bytecode::{FuncCode, Op, ScopeLayout};
use crate::object::ClosureKind;
use crate::string::JsStr;
use oxc_ast::ast::*;
use std::rc::Rc;

#[derive(Clone, Copy, Debug)]
pub enum Res {
    Local { hops: u32, slot: u32, konst: bool },
    Global,
    Dynamic,
    Import { hops: u32, host: u32, idx: u32 },
}

pub fn name_of(s: &str) -> JsStr {
    JsStr::from(s)
}

pub fn bound_names(p: &BindingPattern<'_>, out: &mut Vec<JsStr>) {
    match p {
        BindingPattern::BindingIdentifier(b) => out.push(name_of(b.name.as_str())),
        BindingPattern::ObjectPattern(o) => {
            for prop in o.properties.iter() {
                bound_names(&prop.value, out);
            }
            if let Some(r) = &o.rest {
                bound_names(&r.argument, out);
            }
        }
        BindingPattern::ArrayPattern(a) => {
            for el in a.elements.iter().flatten() {
                bound_names(el, out);
            }
            if let Some(r) = &a.rest {
                bound_names(&r.argument, out);
            }
        }
        BindingPattern::AssignmentPattern(a) => bound_names(&a.left, out),
    }
}

pub fn collect_vars(s: &Statement<'_>, out: &mut Vec<JsStr>) {
    match s {
        Statement::VariableDeclaration(d) if d.kind == VariableDeclarationKind::Var => {
            for decl in d.declarations.iter() {
                bound_names(&decl.id, out);
            }
        }
        Statement::ExportDeclaration(e) => {
            if let Declaration::VariableDeclaration(d) = &e.declaration {
                if d.kind == VariableDeclarationKind::Var {
                    for decl in d.declarations.iter() {
                        bound_names(&decl.id, out);
                    }
                }
            }
        }
        Statement::IfStatement(i) => {
            collect_vars(&i.consequent, out);
            if let Some(a) = &i.alternate {
                collect_vars(a, out);
            }
        }
        Statement::ForStatement(f) => {
            if let Some(ForStatementInit::VariableDeclaration(d)) = &f.init {
                if d.kind == VariableDeclarationKind::Var {
                    for decl in d.declarations.iter() {
                        bound_names(&decl.id, out);
                    }
                }
            }
            collect_vars(&f.body, out);
        }
        Statement::ForInStatement(f) => {
            if let ForStatementLeft::VariableDeclaration(d) = &f.left {
                if d.kind == VariableDeclarationKind::Var {
                    for decl in d.declarations.iter() {
                        bound_names(&decl.id, out);
                    }
                }
            }
            collect_vars(&f.body, out);
        }
        Statement::ForOfStatement(f) => {
            if let ForStatementLeft::VariableDeclaration(d) = &f.left {
                if d.kind == VariableDeclarationKind::Var {
                    for decl in d.declarations.iter() {
                        bound_names(&decl.id, out);
                    }
                }
            }
            collect_vars(&f.body, out);
        }
        Statement::WhileStatement(w) => collect_vars(&w.body, out),
        Statement::DoWhileStatement(w) => collect_vars(&w.body, out),
        Statement::BlockStatement(b) => b.body.iter().for_each(|s| collect_vars(s, out)),
        Statement::LabeledStatement(l) => collect_vars(&l.body, out),
        Statement::WithStatement(w) => collect_vars(&w.body, out),
        Statement::TryStatement(t) => {
            t.block.body.iter().for_each(|s| collect_vars(s, out));
            if let Some(h) = &t.handler {
                h.body.body.iter().for_each(|s| collect_vars(s, out));
            }
            if let Some(f) = &t.finalizer {
                f.body.iter().for_each(|s| collect_vars(s, out));
            }
        }
        Statement::SwitchStatement(sw) => {
            for c in sw.cases.iter() {
                c.consequent.iter().for_each(|s| collect_vars(s, out));
            }
        }
        _ => {}
    }
}

pub fn collect_lexicals(stmts: &[Statement<'_>], include_functions: bool, out: &mut Vec<(JsStr, bool)>) {
    for s in stmts {
        match s {
            Statement::VariableDeclaration(d) if d.kind != VariableDeclarationKind::Var => {
                let konst = d.kind != VariableDeclarationKind::Let;
                let mut names = Vec::new();
                for decl in d.declarations.iter() {
                    bound_names(&decl.id, &mut names);
                }
                out.extend(names.into_iter().map(|n| (n, konst)));
            }
            Statement::ClassDeclaration(c) => {
                if let Some(id) = &c.id {
                    out.push((name_of(id.name.as_str()), false));
                }
            }
            Statement::FunctionDeclaration(f) if include_functions => {
                if let Some(id) = &f.id {
                    out.push((name_of(id.name.as_str()), false));
                }
            }
            Statement::ExportDeclaration(e) => match &e.declaration {
                Declaration::VariableDeclaration(d) if d.kind != VariableDeclarationKind::Var => {
                    let konst = d.kind != VariableDeclarationKind::Let;
                    let mut names = Vec::new();
                    for decl in d.declarations.iter() {
                        bound_names(&decl.id, &mut names);
                    }
                    out.extend(names.into_iter().map(|n| (n, konst)));
                }
                Declaration::ClassDeclaration(c) => {
                    if let Some(id) = &c.id {
                        out.push((name_of(id.name.as_str()), false));
                    }
                }
                _ => {}
            },
            Statement::ExportDefaultDeclaration(e) => {
                if let ExportDefaultDeclarationKind::ClassDeclaration(c) = &e.declaration {
                    if let Some(id) = &c.id {
                        out.push((name_of(id.name.as_str()), false));
                    }
                }
            }
            _ => {}
        }
    }
}

#[derive(Default)]
pub struct AnnexB {
    pub names: Vec<JsStr>,
    pub spans: Vec<u32>,
}

impl AnnexB {
    fn add(&mut self, name: JsStr, span: u32) {
        if !self.names.contains(&name) {
            self.names.push(name);
        }
        self.spans.push(span);
    }
}

pub fn collect_annexb(stmts: &[Statement<'_>], params: &[JsStr], out: &mut AnnexB) {
    let mut top = Vec::new();
    collect_lexicals(stmts, false, &mut top);
    let mut ancestors: Vec<JsStr> = top.into_iter().map(|(n, _)| n).collect();
    ancestors.extend(params.iter().cloned());
    for s in stmts {
        annexb_stmt(s, &mut ancestors, out);
    }
}

fn annexb_block(stmts: &[Statement<'_>], ancestors: &mut Vec<JsStr>, out: &mut AnnexB) {
    for f in function_decls(stmts) {
        if f.generator || f.r#async {
            continue;
        }
        if let Some(id) = &f.id {
            let n = name_of(id.name.as_str());
            if !ancestors.contains(&n) {
                out.add(n, f.span.start);
            }
        }
    }
    let mut lex = Vec::new();
    collect_lexicals(stmts, true, &mut lex);
    let mark = ancestors.len();
    ancestors.extend(lex.into_iter().map(|(n, _)| n));
    for s in stmts {
        annexb_stmt(s, ancestors, out);
    }
    ancestors.truncate(mark);
}

fn lexical_head(d: &VariableDeclaration<'_>, out: &mut Vec<JsStr>) {
    if d.kind != VariableDeclarationKind::Var {
        for decl in d.declarations.iter() {
            bound_names(&decl.id, out);
        }
    }
}

fn annexb_scoped(body: &Statement<'_>, names: Vec<JsStr>, ancestors: &mut Vec<JsStr>, out: &mut AnnexB) {
    let mark = ancestors.len();
    ancestors.extend(names);
    annexb_stmt(body, ancestors, out);
    ancestors.truncate(mark);
}

fn annexb_branch(s: &Statement<'_>, ancestors: &mut Vec<JsStr>, out: &mut AnnexB) {
    if matches!(s, Statement::FunctionDeclaration(_)) {
        annexb_block(std::slice::from_ref(s), ancestors, out);
    } else {
        annexb_stmt(s, ancestors, out);
    }
}

fn annexb_stmt(s: &Statement<'_>, ancestors: &mut Vec<JsStr>, out: &mut AnnexB) {
    match s {
        Statement::BlockStatement(b) => annexb_block(&b.body, ancestors, out),
        Statement::IfStatement(i) => {
            annexb_branch(&i.consequent, ancestors, out);
            if let Some(a) = &i.alternate {
                annexb_branch(a, ancestors, out);
            }
        }
        Statement::ForStatement(f) => {
            let mut names = Vec::new();
            if let Some(ForStatementInit::VariableDeclaration(d)) = &f.init {
                lexical_head(d, &mut names);
            }
            annexb_scoped(&f.body, names, ancestors, out);
        }
        Statement::ForInStatement(f) => {
            let mut names = Vec::new();
            if let ForStatementLeft::VariableDeclaration(d) = &f.left {
                lexical_head(d, &mut names);
            }
            annexb_scoped(&f.body, names, ancestors, out);
        }
        Statement::ForOfStatement(f) => {
            let mut names = Vec::new();
            if let ForStatementLeft::VariableDeclaration(d) = &f.left {
                lexical_head(d, &mut names);
            }
            annexb_scoped(&f.body, names, ancestors, out);
        }
        Statement::WhileStatement(w) => annexb_stmt(&w.body, ancestors, out),
        Statement::DoWhileStatement(w) => annexb_stmt(&w.body, ancestors, out),
        Statement::LabeledStatement(l) => annexb_stmt(&l.body, ancestors, out),
        Statement::WithStatement(w) => annexb_stmt(&w.body, ancestors, out),
        Statement::TryStatement(t) => {
            annexb_block(&t.block.body, ancestors, out);
            if let Some(h) = &t.handler {
                let mut names = Vec::new();
                if let Some(p) = &h.param {
                    if !matches!(p.pattern, BindingPattern::BindingIdentifier(_)) {
                        bound_names(&p.pattern, &mut names);
                    }
                }
                let mark = ancestors.len();
                ancestors.extend(names);
                annexb_block(&h.body.body, ancestors, out);
                ancestors.truncate(mark);
            }
            if let Some(f) = &t.finalizer {
                annexb_block(&f.body, ancestors, out);
            }
        }
        Statement::SwitchStatement(sw) => {
            let mut lex = Vec::new();
            for c in sw.cases.iter() {
                collect_lexicals(&c.consequent, true, &mut lex);
            }
            let mark = ancestors.len();
            ancestors.extend(lex.into_iter().map(|(n, _)| n));
            for c in sw.cases.iter() {
                for s in c.consequent.iter() {
                    annexb_stmt(s, ancestors, out);
                }
                let funcs = function_decls(&c.consequent);
                for f in funcs {
                    if f.generator || f.r#async {
                        continue;
                    }
                    if let Some(id) = &f.id {
                        let n = name_of(id.name.as_str());
                        if !ancestors[..mark].contains(&n) {
                            out.add(n, f.span.start);
                        }
                    }
                }
            }
            ancestors.truncate(mark);
        }
        _ => {}
    }
}

pub fn function_decls<'a, 'b>(stmts: &'b [Statement<'a>]) -> Vec<&'b Function<'a>> {
    stmts
        .iter()
        .filter_map(|s| match s {
            Statement::FunctionDeclaration(f) => Some(&**f),
            Statement::ExportDeclaration(e) => match &e.declaration {
                Declaration::FunctionDeclaration(f) => Some(&**f),
                _ => None,
            },
            Statement::ExportDefaultDeclaration(e) => match &e.declaration {
                ExportDefaultDeclarationKind::FunctionDeclaration(f) => Some(&**f),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

impl<'s> Compiler<'s> {
    pub fn resolve(&mut self, name: &JsStr) -> Res {
        let special = name.units().first() == Some(&(b'%' as u16));
        let mut hops = 0u32;
        for fi in (0..self.fns.len()).rev() {
            for si in (0..self.fns[fi].scopes.len()).rev() {
                let kind = self.fns[fi].scopes[si].kind;
                if kind == ScopeKind::With && !special {
                    return Res::Dynamic;
                }
                let shadowable = !special && si < self.fns[fi].var_scope && self.fns[fi].sloppy_eval;
                if let Some(slot) = self.fns[fi].scopes[si].find(name) {
                    if shadowable {
                        return Res::Dynamic;
                    }
                    if si == 0 && self.fns[fi].is_module {
                        if let Some(&idx) = self.fns[fi].imports.get(name) {
                            let host = self.fns[fi].scopes[0].find(&JsStr::from("%imports")).unwrap_or(0) as u32;
                            return Res::Import { hops, host, idx };
                        }
                    }
                    let konst = self.fns[fi].scopes[si].konst[slot];
                    return Res::Local { hops, slot: slot as u32, konst };
                }
                let wants_arguments = name.units() == "arguments".encode_utf16().collect::<Vec<_>>().as_slice();
                if wants_arguments
                    && si == 0
                    && kind == ScopeKind::Function
                    && !self.fns[fi].is_arrow()
                    && !self.fns[fi].is_script
                    && !self.fns[fi].is_module
                {
                    let slot = self.fns[fi].scopes[0].add(name.clone(), false, false);
                    if let Some(p) = self.fns[fi].args_placeholder {
                        self.fns[fi].ops[p] = Op::CreateArguments;
                    }
                    if shadowable {
                        return Res::Dynamic;
                    }
                    return Res::Local { hops, slot: slot as u32, konst: false };
                }
                if special
                    && si == 0
                    && kind == ScopeKind::Function
                    && !self.fns[fi].is_arrow()
                    && !self.fns[fi].is_script
                {
                    let tdz = self.fns[fi].derived && name.to_rust() == "%this";
                    let slot = self.fns[fi].scopes[0].add(name.clone(), tdz, false);
                    return Res::Local { hops, slot: slot as u32, konst: false };
                }
                if si == 0 && kind == ScopeKind::Function && self.fns[fi].sloppy_eval && !self.fns[fi].is_script {
                    return Res::Dynamic;
                }
                hops += 1;
            }
        }
        if self.fns.first().is_some_and(|f| f.is_eval) {
            return Res::Dynamic;
        }
        Res::Global
    }

    pub fn load_name(&mut self, name: &JsStr) {
        match self.resolve(name) {
            Res::Local { hops, slot, .. } => {
                self.emit(Op::GetVar(hops, slot));
            }
            Res::Global => {
                let i = self.str_idx(name);
                self.emit(Op::GetGlobal(i));
            }
            Res::Dynamic => {
                let i = self.str_idx(name);
                self.emit(Op::GetName(i));
            }
            Res::Import { hops, host, idx } => {
                self.emit(Op::GetVar(hops, host));
                self.emit(Op::GetImport(idx));
            }
        }
    }

    pub fn typeof_name(&mut self, name: &JsStr) {
        match self.resolve(name) {
            Res::Local { hops, slot, .. } => {
                self.emit(Op::GetVar(hops, slot));
            }
            Res::Global => {
                let i = self.str_idx(name);
                self.emit(Op::TypeofGlobal(i));
            }
            Res::Dynamic => {
                let i = self.str_idx(name);
                self.emit(Op::TypeofName(i));
            }
            Res::Import { hops, host, idx } => {
                self.emit(Op::GetVar(hops, host));
                self.emit(Op::GetImport(idx));
            }
        }
    }

    fn is_function_name(&self, name: &JsStr) -> bool {
        for st in self.fns.iter().rev() {
            for (si, scope) in st.scopes.iter().enumerate().rev() {
                if let Some(slot) = scope.find(name) {
                    return si == 0 && st.self_slot == Some(slot as u32);
                }
            }
        }
        false
    }

    pub fn store_name(&mut self, name: &JsStr, init: bool) {
        match self.resolve(name) {
            Res::Local { hops, slot, konst } => {
                if init {
                    self.emit(Op::InitVar(hops, slot));
                } else if konst {
                    self.emit(Op::Pop);
                    if self.is_function_name(name) && !self.f().strict {
                        return;
                    }
                    let i = self.str_idx(name);
                    self.emit(Op::ThrowConstAssign(i));
                } else {
                    self.emit(Op::SetVar(hops, slot));
                }
            }
            Res::Global => {
                let i = self.str_idx(name);
                if init {
                    self.emit(Op::InitGlobalLex(i));
                } else {
                    self.emit(Op::SetGlobal(i));
                }
            }
            Res::Dynamic => {
                let i = self.str_idx(name);
                self.emit(Op::SetName(i));
            }
            Res::Import { .. } => {
                let i = self.str_idx(name);
                self.emit(Op::Pop);
                self.emit(Op::ThrowConstAssign(i));
            }
        }
    }

    pub fn push_block_scope(&mut self, lex: &[(JsStr, bool)], functions: &[JsStr]) -> bool {
        if lex.is_empty() && functions.is_empty() {
            return false;
        }
        let mut sc = Scope::new(ScopeKind::Block);
        for (n, konst) in lex {
            sc.add(n.clone(), true, *konst);
        }
        for n in functions {
            sc.add(n.clone(), false, false);
        }
        let layout = sc.layout();
        let idx = self.add_layout(layout);
        self.f().scopes.push(sc);
        self.emit(Op::PushScope(idx));
        true
    }

    pub fn pop_scope(&mut self) {
        self.f().scopes.pop();
        self.emit(Op::PopScope);
    }

    pub fn store_function_scope_var(&mut self, name: &JsStr) {
        if self.f().is_eval {
            let i = self.str_idx(name);
            self.emit(Op::SetEvalVar(i));
            return;
        }
        let script = self.f().is_script;
        let vs = self.f().var_scope;
        let found = self.f().scopes.get(vs).and_then(|s| s.find(name));
        match (script, found) {
            (false, Some(slot)) => {
                let hops = (self.f().scopes.len() - 1 - vs) as u32;
                self.emit(Op::SetVar(hops, slot as u32));
            }
            _ => {
                let i = self.str_idx(name);
                self.emit(Op::SetGlobal(i));
            }
        }
    }

    pub fn script_prologue(&mut self, body: &[Statement<'_>]) -> CResult<()> {
        let mut vars = Vec::new();
        for s in body {
            collect_vars(s, &mut vars);
        }
        if !self.f().strict {
            let mut annexb = AnnexB::default();
            collect_annexb(body, &[], &mut annexb);
            vars.extend(annexb.names.iter().cloned());
            self.f().annexb = annexb.names;
            self.f().annexb_spans = annexb.spans;
        }
        let mut lex = Vec::new();
        collect_lexicals(body, false, &mut lex);
        for (n, _) in lex.iter() {
            let i = self.str_idx(n);
            self.emit(Op::CheckGlobalLex(i));
        }
        let mut seen = rustc_hash::FxHashSet::default();
        let mut unique = Vec::new();
        for v in vars {
            if seen.insert(v.clone()) {
                let i = self.str_idx(&v);
                self.emit(Op::CheckGlobalVar(i));
                unique.push(i);
            }
        }
        for f in function_decls(body) {
            if let Some(id) = &f.id {
                let i = self.str_idx(&name_of(id.name.as_str()));
                self.emit(Op::CheckGlobalFunc(i));
            }
        }
        for i in unique {
            self.emit(Op::DeclareGlobalVar(i));
        }
        for (n, konst) in lex {
            let i = self.str_idx(&n);
            self.emit(Op::DeclareGlobalLex(i, !konst));
        }
        for f in function_decls(body) {
            let Some(id) = &f.id else { continue };
            self.function_closure(f, None)?;
            let i = self.str_idx(&name_of(id.name.as_str()));
            self.emit(Op::DeclareGlobalFunc(i));
        }
        Ok(())
    }

    pub fn finish_fn(&mut self) -> Rc<FuncCode> {
        let mut st = self.fns.pop().expect("function state");
        if st.strict
            && overture_base::options().lang_tail_calls
            && !(st.is_script || st.is_eval || st.is_module)
            && matches!(st.kind, ClosureKind::Normal | ClosureKind::Arrow | ClosureKind::Method)
        {
            super::tail::mark_tail_calls(&mut st.ops);
        }
        if st.positions.first().map_or(true, |p| p.0 != 0) {
            let (line, col) = self.lines.locate(self.src, st.span.0);
            st.positions.insert(0, (0, line, col));
        }
        let fn_scope = st.scopes.first();
        let slot =|n: &str| fn_scope.and_then(|s| s.find(&JsStr::from(n))).map(|i| i as u32);
        let fn_layout = match fn_scope {
            Some(s) if !st.is_script => s.layout(),
            _ => ScopeLayout::empty(),
        };
        let code = Rc::new(FuncCode {
            name: st.name.clone(),
            this_slot: slot("%this"),
            new_target_slot: slot("%newtarget"),
            home_slot: slot("%home"),
            func_slot: slot("%func"),
            args_slot: slot("arguments"),
            param_slots: st.param_slots,
            simple_params: st.simple_params,
            self_slot: st.self_slot,
            ops: st.ops,
            strs: st.strs,
            funcs: st.funcs,
            layouts: st.layouts,
            templates: st.templates,
            kind: st.kind,
            strict: st.strict,
            param_count: st.param_count,
            fn_layout,
            source: self.src_rc.clone(),
            span: st.span,
            is_class_constructor: matches!(st.kind, ClosureKind::ClassConstructor | ClosureKind::DerivedConstructor),
            has_fields: st.has_fields,
            positions: st.positions,
            inl: Vec::new(),
            origin: self.origin.clone(),
            native: std::cell::Cell::new(None),
            fast: std::cell::Cell::new(None),
            resume: std::cell::Cell::new(None),
            num: std::cell::Cell::new(0),
            ctor_cap: std::cell::Cell::new(0),
            hot: std::cell::Cell::new(0),
            selfhost: self.selfhost,
        });
        code.perm_strs();
        code
    }
}
