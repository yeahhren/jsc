use super::dispose::{declaration_using, using_kind, DISPOSABLES};
use super::scope::{bound_names, collect_lexicals, function_decls, name_of};
use super::{fail, CResult, Cleanup, Compiler, Ctl, Scope, ScopeKind, TargetKind};
use crate::bytecode::Op;
use crate::string::JsStr;
use oxc_ast::ast::*;
use oxc_span::GetSpan;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BindKind {
    Init,
    Assign,
}

enum Dest<'a> {
    Return,
    Break(Option<&'a str>),
    Continue(Option<&'a str>),
}

fn is_loop(s: &Statement<'_>) -> bool {
    matches!(
        s,
        Statement::ForStatement(_)
            | Statement::ForInStatement(_)
            | Statement::ForOfStatement(_)
            | Statement::WhileStatement(_)
            | Statement::DoWhileStatement(_)
    )
}

impl<'s> Compiler<'s> {
    pub fn open_scope(&mut self, lex: &[(JsStr, bool)], funcs: &[JsStr]) -> bool {
        let pushed = self.push_block_scope(lex, funcs);
        if pushed {
            self.f().ctl.push(Ctl::Scope);
        }
        pushed
    }

    pub fn close_scope(&mut self, pushed: bool) {
        if pushed {
            self.f().ctl.pop();
            self.pop_scope();
        }
    }

    fn branch(&mut self, s: &Statement<'_>) -> CResult<()> {
        if matches!(s, Statement::FunctionDeclaration(_)) {
            return self.block_body(std::slice::from_ref(s));
        }
        self.stmt(s)
    }

    pub fn block_body(&mut self, stmts: &[Statement<'_>]) -> CResult<()> {
        let mut lex = Vec::new();
        collect_lexicals(stmts, false, &mut lex);
        let using = using_kind(stmts);
        if using.is_some() {
            lex.push((name_of(DISPOSABLES), false));
        }
        let funcs = function_decls(stmts);
        let names: Vec<JsStr> = funcs.iter().filter_map(|f| f.id.as_ref().map(|i| name_of(i.name.as_str()))).collect();
        let pushed = self.open_scope(&lex, &names);
        for f in funcs {
            if let Some(id) = &f.id {
                self.function_closure(f, None)?;
                self.store_name(&name_of(id.name.as_str()), true);
            }
        }
        let run = |c: &mut Self| -> CResult<()> {
            for s in stmts {
                c.stmt(s)?;
            }
            Ok(())
        };
        match using {
            Some(is_async) => self.disposal_scope(is_async, run)?,
            None => run(self)?,
        }
        self.close_scope(pushed);
        Ok(())
    }

    fn annexb_function(&mut self, f: &Function<'_>) {
        let Some(id) = &f.id else { return };
        let name = name_of(id.name.as_str());
        let depth = self.f().scopes.len();
        let nested = if self.f().is_script { depth >= 1 } else { depth >= 2 + self.f().var_scope };
        if !nested || !self.f().annexb_spans.contains(&f.span.start) || f.generator || f.r#async {
            return;
        }
        self.load_name(&name);
        self.store_function_scope_var(&name);
    }

    pub(super) fn class_declaration(&mut self, c: &Class<'_>) -> CResult<()> {
        self.class_expr(c, None)?;
        if let Some(id) = &c.id {
            self.store_name(&name_of(id.name.as_str()), true);
        } else {
            self.emit(Op::Pop);
        }
        Ok(())
    }

    pub fn stmt(&mut self, s: &Statement<'_>) -> CResult<()> {
        let labels = std::mem::take(&mut self.f().pending_labels);
        self.mark(s.span().start);
        if self.f().is_script
            && matches!(
                s,
                Statement::IfStatement(_)
                    | Statement::WhileStatement(_)
                    | Statement::DoWhileStatement(_)
                    | Statement::ForStatement(_)
                    | Statement::ForInStatement(_)
                    | Statement::ForOfStatement(_)
                    | Statement::SwitchStatement(_)
                    | Statement::TryStatement(_)
                    | Statement::WithStatement(_)
            )
        {
            self.emit(Op::Undefined);
            self.emit(Op::StashRet);
        }
        match s {
            Statement::ExpressionStatement(e) => {
                self.expr(&e.expression)?;
                if self.f().is_script {
                    self.emit(Op::StashRet);
                } else {
                    self.emit(Op::Pop);
                }
            }
            Statement::VariableDeclaration(d) => self.var_decl(d)?,
            Statement::FunctionDeclaration(f) => self.annexb_function(f),
            Statement::EmptyStatement(_) | Statement::DebuggerStatement(_) => {}
            Statement::ClassDeclaration(c) => self.class_declaration(c)?,
            Statement::ImportDeclaration(_)
            | Statement::ExportAllDeclaration(_)
            | Statement::ExportFromDeclaration(_)
            | Statement::ExportNamedDeclaration(_) => {}
            Statement::ExportDeclaration(_) | Statement::ExportDefaultDeclaration(_) => self.export_statement(s)?,
            Statement::BlockStatement(b) => {
                if labels.is_empty() {
                    self.block_body(&b.body)?;
                } else {
                    self.labeled_block(labels, |c| c.block_body(&b.body))?;
                }
            }
            Statement::IfStatement(i) => {
                let body = |c: &mut Self| -> CResult<()> {
                    c.expr(&i.test)?;
                    let jf = c.emit(Op::JumpIfFalse(0));
                    c.branch(&i.consequent)?;
                    match &i.alternate {
                        Some(a) => {
                            let je = c.emit(Op::Jump(0));
                            c.patch(jf);
                            c.branch(a)?;
                            c.patch(je);
                        }
                        None => c.patch(jf),
                    }
                    Ok(())
                };
                if labels.is_empty() {
                    body(self)?;
                } else {
                    self.labeled_block(labels, body)?;
                }
            }
            Statement::WhileStatement(w) => self.while_stmt(w, labels)?,
            Statement::DoWhileStatement(w) => self.do_while(w, labels)?,
            Statement::ForStatement(f) => self.for_stmt(f, labels)?,
            Statement::ForInStatement(f) => self.for_in(f, labels)?,
            Statement::ForOfStatement(f) => self.for_of(f, labels)?,
            Statement::ReturnStatement(r) => {
                match &r.argument {
                    Some(a) => self.expr(a)?,
                    None => {
                        self.emit(Op::Undefined);
                    }
                }
                if self.f().kind == crate::object::ClosureKind::AsyncGenerator {
                    self.emit(Op::Await);
                }
                self.unwind(Dest::Return)?;
            }
            Statement::BreakStatement(b) => {
                let label = b.label.as_ref().map(|l| l.name.as_str());
                self.unwind(Dest::Break(label))?;
            }
            Statement::ContinueStatement(c) => {
                let label = c.label.as_ref().map(|l| l.name.as_str());
                self.unwind(Dest::Continue(label))?;
            }
            Statement::ThrowStatement(t) => {
                self.expr(&t.argument)?;
                self.mark(t.span.start);
                self.emit(Op::Throw);
            }
            Statement::TryStatement(t) => {
                if labels.is_empty() {
                    self.try_stmt(t)?;
                } else {
                    self.labeled_block(labels, |c| c.try_stmt(t))?;
                }
            }
            Statement::SwitchStatement(sw) => self.switch_stmt(sw, labels)?,
            Statement::LabeledStatement(l) => {
                let mut all = labels;
                all.push(name_of(l.label.name.as_str()));
                self.f().pending_labels = all.clone();
                if is_loop(&l.body) || matches!(l.body, Statement::SwitchStatement(_)) {
                    self.stmt(&l.body)?;
                } else {
                    self.f().pending_labels.clear();
                    self.labeled_block(all, |c| c.stmt(&l.body))?;
                }
            }
            Statement::WithStatement(w) => {
                self.expr(&w.object)?;
                self.emit(Op::PushWith);
                self.f().scopes.push(Scope::new(ScopeKind::With));
                self.f().ctl.push(Ctl::Scope);
                self.stmt(&w.body)?;
                self.f().ctl.pop();
                self.f().scopes.pop();
                self.emit(Op::PopScope);
            }
            Statement::TSTypeAliasDeclaration(_) | Statement::TSInterfaceDeclaration(_) => {}
            _ => return fail("SyntaxError: unsupported statement"),
        }
        Ok(())
    }

    fn labeled_block<F>(&mut self, labels: Vec<JsStr>, body: F) -> CResult<()>
    where
        F: FnOnce(&mut Self) -> CResult<()>,
    {
        self.f().ctl.push(Ctl::Target {
            labels,
            breaks: Vec::new(),
            continues: Vec::new(),
            kind: TargetKind::Block,
            cleanup: Cleanup::None,
        });
        body(self)?;
        self.pop_target_patch(None);
        Ok(())
    }

    fn pop_target_patch(&mut self, continue_to: Option<usize>) {
        let Some(Ctl::Target { breaks, continues, .. }) = self.f().ctl.pop() else {
            panic!("control stack out of sync");
        };
        for b in breaks {
            self.patch(b);
        }
        if let Some(c) = continue_to {
            for j in continues {
                self.patch_to(j, c);
            }
        }
    }

    fn push_target(&mut self, labels: Vec<JsStr>, kind: TargetKind, cleanup: Cleanup) {
        self.f().ctl.push(Ctl::Target { labels, breaks: Vec::new(), continues: Vec::new(), kind, cleanup });
    }

    fn unwind(&mut self, dest: Dest<'_>) -> CResult<()> {
        let n = self.f().ctl.len();
        let target_idx = match &dest {
            Dest::Return => None,
            Dest::Break(label) => {
                let found = (0..n).rev().find(|&i| match &self.f().ctl[i] {
                    Ctl::Target { labels, kind, .. } => match label {
                        Some(l) => labels.iter().any(|x| x.to_rust() == *l),
                        None => matches!(kind, TargetKind::Loop | TargetKind::Switch),
                    },
                    _ => false,
                });
                match found {
                    Some(i) => Some(i),
                    None => return fail("SyntaxError: Illegal break statement"),
                }
            }
            Dest::Continue(label) => {
                let found = (0..n).rev().find(|&i| match &self.f().ctl[i] {
                    Ctl::Target { labels, kind, .. } => {
                        *kind == TargetKind::Loop && label.is_none_or(|l| labels.iter().any(|x| x.to_rust() == l))
                    }
                    _ => false,
                });
                match found {
                    Some(i) => Some(i),
                    None => return fail("SyntaxError: Illegal continue statement"),
                }
            }
        };
        let bottom = target_idx.map_or(0, |i| i + 1);
        let needs_stash = matches!(dest, Dest::Return)
            && (bottom..n).any(|i| {
                matches!(
                    &self.f().ctl[i],
                    Ctl::Handler
                        | Ctl::Finally { .. }
                        | Ctl::FinallyBody { .. }
                        | Ctl::Target { cleanup: Cleanup::IterClose | Cleanup::Pop, .. }
                )
            });
        if needs_stash {
            self.emit(Op::StashRet);
        }
        for i in (bottom..n).rev() {
            enum Step {
                Op(Op),
                Finally,
                Pops(usize),
                Nothing,
            }
            let step = match &self.f().ctl[i] {
                Ctl::Scope => Step::Op(Op::PopScope),
                Ctl::Handler => Step::Op(Op::TryEnd),
                Ctl::Finally { .. } => Step::Finally,
                Ctl::FinallyBody { saved } => Step::Pops(if *saved { 3 } else { 2 }),
                Ctl::Target { cleanup: Cleanup::IterClose, .. } => Step::Op(Op::IterClose),
                Ctl::Target { cleanup: Cleanup::Pop, .. } => Step::Op(Op::Pop),
                Ctl::Target { .. } => Step::Nothing,
            };
            match step {
                Step::Op(op) => {
                    self.emit(op);
                }
                Step::Finally => {
                    self.emit(Op::TryEnd);
                    self.emit(Op::Undefined);
                    let site = self.emit(Op::Gosub(0));
                    if let Ctl::Finally { sites } = &mut self.f().ctl[i] {
                        sites.push(site);
                    }
                    self.emit(Op::Pop);
                }
                Step::Pops(n) => {
                    for _ in 0..n {
                        self.emit(Op::Pop);
                    }
                }
                Step::Nothing => {}
            }
        }
        match dest {
            Dest::Return => {
                if needs_stash {
                    self.emit(Op::UnstashRet);
                }
                self.emit(Op::Return);
            }
            Dest::Break(_) => {
                let i = target_idx.expect("break target");
                let cleanup = match &self.f().ctl[i] {
                    Ctl::Target { cleanup, .. } => *cleanup,
                    _ => Cleanup::None,
                };
                match cleanup {
                    Cleanup::IterClose => {
                        self.emit(Op::IterClose);
                    }
                    Cleanup::Pop => {
                        self.emit(Op::Pop);
                    }
                    Cleanup::None => {}
                }
                let site = self.emit(Op::Jump(0));
                if let Ctl::Target { breaks, .. } = &mut self.f().ctl[i] {
                    breaks.push(site);
                }
            }
            Dest::Continue(_) => {
                let i = target_idx.expect("continue target");
                let site = self.emit(Op::Jump(0));
                if let Ctl::Target { continues, .. } = &mut self.f().ctl[i] {
                    continues.push(site);
                }
            }
        }
        Ok(())
    }

    pub(super) fn var_decl(&mut self, d: &VariableDeclaration<'_>) -> CResult<()> {
        let kind = if d.kind == VariableDeclarationKind::Var { BindKind::Assign } else { BindKind::Init };
        for decl in d.declarations.iter() {
            match (&decl.init, &decl.id) {
                (Some(init), BindingPattern::BindingIdentifier(b)) => {
                    let name = name_of(b.name.as_str());
                    if kind == BindKind::Assign && matches!(self.resolve(&name), super::Res::Dynamic) {
                        let i = self.str_idx(&name);
                        self.emit(Op::ResolveName(i));
                        self.named_expr(init, Some(&name))?;
                        self.emit(Op::SetNameRef(i, false));
                        self.emit(Op::Pop);
                        continue;
                    }
                    self.named_expr(init, Some(&name))?;
                    self.store_name(&name, kind == BindKind::Init);
                    if let Some(is_async) = declaration_using(d) {
                        self.load_name(&name_of(DISPOSABLES));
                        self.load_name(&name);
                        self.register_disposable(is_async);
                    }
                }
                (Some(init), pat) => {
                    self.expr(init)?;
                    self.bind_pattern(pat, kind)?;
                }
                (None, BindingPattern::BindingIdentifier(b)) => {
                    if d.kind != VariableDeclarationKind::Var {
                        self.emit(Op::Undefined);
                        self.store_name(&name_of(b.name.as_str()), true);
                    }
                }
                (None, _) => return fail("SyntaxError: Missing initializer in destructuring declaration"),
            }
        }
        Ok(())
    }

    fn while_stmt(&mut self, w: &WhileStatement<'_>, labels: Vec<JsStr>) -> CResult<()> {
        self.push_target(labels, TargetKind::Loop, Cleanup::None);
        let top = self.here();
        self.expr(&w.test)?;
        let jf = self.emit(Op::JumpIfFalse(0));
        self.stmt(&w.body)?;
        let j = self.emit(Op::Jump(0));
        self.patch_to(j, top);
        self.patch(jf);
        self.pop_target_patch(Some(top));
        Ok(())
    }

    fn do_while(&mut self, w: &DoWhileStatement<'_>, labels: Vec<JsStr>) -> CResult<()> {
        self.push_target(labels, TargetKind::Loop, Cleanup::None);
        let top = self.here();
        self.stmt(&w.body)?;
        let test = self.here();
        self.expr(&w.test)?;
        let jt = self.emit(Op::JumpIfTrue(0));
        self.patch_to(jt, top);
        self.pop_target_patch(Some(test));
        Ok(())
    }

    fn for_stmt(&mut self, f: &ForStatement<'_>, labels: Vec<JsStr>) -> CResult<()> {
        let mut lex: Vec<(JsStr, bool)> = Vec::new();
        if let Some(ForStatementInit::VariableDeclaration(d)) = &f.init {
            if d.kind != VariableDeclarationKind::Var {
                let konst = d.kind != VariableDeclarationKind::Let;
                let mut names = Vec::new();
                for decl in d.declarations.iter() {
                    bound_names(&decl.id, &mut names);
                }
                lex.extend(names.into_iter().map(|n| (n, konst)));
            }
        }
        let using = match &f.init {
            Some(ForStatementInit::VariableDeclaration(d)) => declaration_using(d),
            _ => None,
        };
        if using.is_some() {
            lex.push((name_of(DISPOSABLES), false));
        }
        let scoped = self.open_scope(&lex, &[]);
        let per_iteration = scoped && lex.iter().any(|(_, konst)| !konst);
        let disposal = using.map(|a| self.disposal_begin(a));
        match &f.init {
            Some(ForStatementInit::VariableDeclaration(d)) => self.var_decl(d)?,
            Some(other) => {
                self.expr(other.to_expression())?;
                self.emit(Op::Pop);
            }
            None => {}
        }
        if per_iteration {
            self.emit(Op::CopyScope);
        }
        self.push_target(labels, TargetKind::Loop, Cleanup::None);
        let top = self.here();
        let mut exit = None;
        if let Some(t) = &f.test {
            self.expr(t)?;
            exit = Some(self.emit(Op::JumpIfFalse(0)));
        }
        self.stmt(&f.body)?;
        let cont = self.here();
        if per_iteration {
            self.emit(Op::CopyScope);
        }
        if let Some(u) = &f.update {
            self.expr(u)?;
            self.emit(Op::Pop);
        }
        let j = self.emit(Op::Jump(0));
        self.patch_to(j, top);
        if let Some(e) = exit {
            self.patch(e);
        }
        self.pop_target_patch(Some(cont));
        if let Some(d) = disposal {
            self.disposal_end(d);
        }
        self.close_scope(scoped);
        Ok(())
    }

    fn for_left_names(&self, left: &ForStatementLeft<'_>) -> Option<(Vec<JsStr>, bool, bool)> {
        match left {
            ForStatementLeft::VariableDeclaration(d) if d.kind != VariableDeclarationKind::Var => {
                let mut names = Vec::new();
                for decl in d.declarations.iter() {
                    bound_names(&decl.id, &mut names);
                }
                Some((names, d.kind != VariableDeclarationKind::Let, true))
            }
            _ => None,
        }
    }

    fn bind_for_left(&mut self, left: &ForStatementLeft<'_>) -> CResult<()> {
        match left {
            ForStatementLeft::VariableDeclaration(d) => {
                let kind = if d.kind == VariableDeclarationKind::Var { BindKind::Assign } else { BindKind::Init };
                let Some(decl) = d.declarations.first() else {
                    return fail("SyntaxError: Invalid left-hand side in for loop");
                };
                self.bind_pattern(&decl.id, kind)
            }
            other => self.assign_target(other.to_assignment_target()),
        }
    }

    fn for_in(&mut self, f: &ForInStatement<'_>, labels: Vec<JsStr>) -> CResult<()> {
        if let ForStatementLeft::VariableDeclaration(d) = &f.left {
            if let (Some(init), Some(decl)) =
                (&d.declarations.first().and_then(|x| x.init.as_ref()), d.declarations.first())
            {
                if let BindingPattern::BindingIdentifier(b) = &decl.id {
                    if d.kind == VariableDeclarationKind::Var {
                        self.expr(init)?;
                        self.store_name(&name_of(b.name.as_str()), false);
                    }
                }
            }
        }
        let names = self.for_left_names(&f.left);
        let tdz_pushed = match &names {
            Some((n, konst, _)) => {
                let lex: Vec<(JsStr, bool)> = n.iter().map(|x| (x.clone(), *konst)).collect();
                self.open_scope(&lex, &[])
            }
            None => false,
        };
        self.expr(&f.right)?;
        self.close_scope(tdz_pushed);
        self.emit(Op::ForInStart);
        self.push_target(labels, TargetKind::Loop, Cleanup::Pop);
        let top = self.here();
        let next = self.emit(Op::ForInNext(0));
        let using = match &f.left {
            ForStatementLeft::VariableDeclaration(d) => declaration_using(d),
            _ => None,
        };
        let pushed = match &names {
            Some((n, konst, _)) => {
                let mut lex: Vec<(JsStr, bool)> = n.iter().map(|x| (x.clone(), *konst)).collect();
                if using.is_some() {
                    lex.push((name_of(DISPOSABLES), false));
                }
                self.open_scope(&lex, &[])
            }
            None => false,
        };
        let disposal = using.map(|a| self.disposal_begin(a));
        self.bind_for_left(&f.left)?;
        if let (Some(is_async), Some((n, _, _))) = (using, &names) {
            for name in n {
                self.load_name(&name_of(DISPOSABLES));
                self.load_name(name);
                self.register_disposable(is_async);
            }
        }
        self.stmt(&f.body)?;
        if let Some(d) = disposal {
            self.disposal_end(d);
        }
        self.close_scope(pushed);
        let j = self.emit(Op::Jump(0));
        self.patch_to(j, top);
        self.patch(next);
        self.pop_target_patch(Some(top));
        Ok(())
    }

    fn for_of(&mut self, f: &ForOfStatement<'_>, labels: Vec<JsStr>) -> CResult<()> {
        let names = self.for_left_names(&f.left);
        let tdz_pushed = match &names {
            Some((n, konst, _)) => {
                let lex: Vec<(JsStr, bool)> = n.iter().map(|x| (x.clone(), *konst)).collect();
                self.open_scope(&lex, &[])
            }
            None => false,
        };
        self.expr(&f.right)?;
        self.close_scope(tdz_pushed);
        self.emit(if f.r#await { Op::GetAsyncIterator } else { Op::GetIterator });
        self.push_target(labels, TargetKind::Loop, Cleanup::IterClose);
        let top = self.here();
        let next = if f.r#await {
            self.emit(Op::ForAwaitNext);
            self.emit(Op::Await);
            self.emit(Op::ForAwaitResult(0))
        } else {
            self.emit(Op::ForOfNext(0))
        };
        let try_start = self.emit(Op::TryStart(0));
        self.f().ctl.push(Ctl::Handler);
        let pushed = match &names {
            Some((n, konst, _)) => {
                let lex: Vec<(JsStr, bool)> = n.iter().map(|x| (x.clone(), *konst)).collect();
                self.open_scope(&lex, &[])
            }
            None => false,
        };
        self.bind_for_left(&f.left)?;
        self.stmt(&f.body)?;
        self.close_scope(pushed);
        self.f().ctl.pop();
        self.emit(Op::TryEnd);
        let j = self.emit(Op::Jump(0));
        self.patch_to(j, top);
        self.patch(try_start);
        self.emit(Op::IterCloseSilent);
        self.emit(Op::Throw);
        self.patch(next);
        self.pop_target_patch(Some(top));
        Ok(())
    }

    fn switch_stmt(&mut self, sw: &SwitchStatement<'_>, labels: Vec<JsStr>) -> CResult<()> {
        self.expr(&sw.discriminant)?;
        let mut lex = Vec::new();
        let mut funcs: Vec<&Function<'_>> = Vec::new();
        for c in sw.cases.iter() {
            collect_lexicals(&c.consequent, false, &mut lex);
            funcs.extend(function_decls(&c.consequent));
        }
        let names: Vec<JsStr> = funcs.iter().filter_map(|f| f.id.as_ref().map(|i| name_of(i.name.as_str()))).collect();
        let scoped = self.open_scope(&lex, &names);
        for f in funcs {
            if let Some(id) = &f.id {
                self.function_closure(f, None)?;
                self.store_name(&name_of(id.name.as_str()), true);
            }
        }
        self.push_target(labels, TargetKind::Switch, Cleanup::None);
        let mut test_jumps = Vec::new();
        for (i, c) in sw.cases.iter().enumerate() {
            if let Some(t) = &c.test {
                self.emit(Op::Dup);
                self.expr(t)?;
                self.emit(Op::StrictEq);
                test_jumps.push((i, self.emit(Op::JumpIfTrue(0))));
            }
        }
        self.emit(Op::Pop);
        let default_jump = self.emit(Op::Jump(0));
        let mut stubs = Vec::new();
        for (i, j) in test_jumps {
            self.patch(j);
            self.emit(Op::Pop);
            stubs.push((i, self.emit(Op::Jump(0))));
        }
        let mut starts = Vec::new();
        for c in sw.cases.iter() {
            starts.push(self.here());
            for s in c.consequent.iter() {
                self.stmt(s)?;
            }
        }
        let end_of_bodies = self.here();
        for (i, j) in stubs {
            self.patch_to(j, starts[i]);
        }
        match sw.cases.iter().position(|c| c.test.is_none()) {
            Some(d) => self.patch_to(default_jump, starts[d]),
            None => self.patch_to(default_jump, end_of_bodies),
        }
        self.pop_target_patch(None);
        self.close_scope(scoped);
        Ok(())
    }

    fn try_stmt(&mut self, t: &TryStatement<'_>) -> CResult<()> {
        match (&t.handler, &t.finalizer) {
            (Some(h), None) => self.try_catch(&t.block, h),
            (None, Some(f)) => self.try_finally(f, |c| c.block_body(&t.block.body)),
            (Some(h), Some(f)) => self.try_finally(f, |c| c.try_catch(&t.block, h)),
            (None, None) => self.block_body(&t.block.body),
        }
    }

    fn try_catch(&mut self, block: &BlockStatement<'_>, h: &CatchClause<'_>) -> CResult<()> {
        let start = self.emit(Op::TryStart(0));
        self.f().ctl.push(Ctl::Handler);
        self.block_body(&block.body)?;
        self.f().ctl.pop();
        self.emit(Op::TryEnd);
        let end = self.emit(Op::Jump(0));
        self.patch(start);
        match &h.param {
            Some(p) => {
                let mut names = Vec::new();
                bound_names(&p.pattern, &mut names);
                let lex: Vec<(JsStr, bool)> = names.into_iter().map(|n| (n, false)).collect();
                let pushed = self.open_scope(&lex, &[]);
                self.bind_pattern(&p.pattern, BindKind::Init)?;
                self.block_body(&h.body.body)?;
                self.close_scope(pushed);
            }
            None => {
                self.emit(Op::Pop);
                self.block_body(&h.body.body)?;
            }
        }
        self.patch(end);
        Ok(())
    }

    fn try_finally<F>(&mut self, fin: &BlockStatement<'_>, body: F) -> CResult<()>
    where
        F: FnOnce(&mut Self) -> CResult<()>,
    {
        let start = self.emit(Op::TryStart(0));
        self.f().ctl.push(Ctl::Finally { sites: Vec::new() });
        body(self)?;
        let Some(Ctl::Finally { sites }) = self.f().ctl.pop() else {
            panic!("control stack out of sync");
        };
        self.emit(Op::TryEnd);
        self.emit(Op::Undefined);
        let normal = self.emit(Op::Gosub(0));
        self.emit(Op::Pop);
        let end = self.emit(Op::Jump(0));
        self.patch(start);
        let exc = self.emit(Op::Gosub(0));
        self.emit(Op::Throw);
        let fin_start = self.here();
        self.patch_to(normal, fin_start);
        self.patch_to(exc, fin_start);
        for s in sites {
            self.patch_to(s, fin_start);
        }
        let saved = self.f().is_script;
        self.f().ctl.push(Ctl::FinallyBody { saved });
        if saved {
            self.emit(Op::UnstashRet);
        }
        self.block_body(&fin.body)?;
        self.f().ctl.pop();
        if saved {
            self.emit(Op::StashRet);
        }
        self.emit(Op::Ret);
        self.patch(end);
        Ok(())
    }
}
