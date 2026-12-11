use super::decls::e_span;
use super::*;
use oxc_ast_visit::{walk, Visit};
use oxc_span::GetSpan;
use oxc_syntax::scope::ScopeFlags;

#[derive(Default)]
pub struct AssignedNames {
    pub names: HashSet<String>,
}
impl<'a> Visit<'a> for AssignedNames {
    fn visit_assignment_expression(&mut self, it: &AssignmentExpression<'a>) {
        if let AssignmentTarget::AssignmentTargetIdentifier(id) = &it.left {
            self.names.insert(id.name.as_str().to_string());
        }
        walk::walk_assignment_expression(self, it);
    }
    fn visit_update_expression(&mut self, it: &UpdateExpression<'a>) {
        if let SimpleAssignmentTarget::AssignmentTargetIdentifier(id) = &it.argument {
            self.names.insert(id.name.as_str().to_string());
        }
        walk::walk_update_expression(self, it);
    }
}

#[derive(Default)]
pub struct FnRefs {
    depth: usize,
    pub names: HashSet<String>,
}
impl<'a> Visit<'a> for FnRefs {
    fn visit_function(&mut self, it: &Function<'a>, flags: ScopeFlags) {
        self.depth += 1;
        walk::walk_function(self, it, flags);
        self.depth -= 1;
    }
    fn visit_arrow_function_expression(&mut self, it: &ArrowFunctionExpression<'a>) {
        self.depth += 1;
        walk::walk_arrow_function_expression(self, it);
        self.depth -= 1;
    }
    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        if self.depth > 0 {
            self.names.insert(it.name.as_str().to_string());
        }
    }
}

fn diverges(s: &Statement) -> bool {
    match s {
        Statement::ReturnStatement(_)
        | Statement::ThrowStatement(_)
        | Statement::BreakStatement(_)
        | Statement::ContinueStatement(_) => true,
        Statement::BlockStatement(b) => b.body.last().map(diverges).unwrap_or(false),
        Statement::IfStatement(i) => match &i.alternate {
            Some(a) => diverges(&i.consequent) && diverges(a),
            None => false,
        },
        _ => false,
    }
}

impl<'r, 'a> Lowerer<'r, 'a> {
    pub fn check_assign(&self, from: &Ty, to: &Ty, pos: u32) -> R<()> {
        if from.assignable_to(to) {
            Ok(())
        } else {
            self.type_mismatch(pos, to, from)
        }
    }

    pub fn stmts(&mut self, ss: &'r [Statement<'a>]) -> R<()> {
        for s in ss {
            self.stmt(s)?;
        }
        Ok(())
    }

    fn scoped_stmt(&mut self, s: &'r Statement<'a>) -> R<()> {
        self.push_scope();
        let r = self.stmt(s);
        self.pop_scope();
        r
    }

    pub fn stmt(&mut self, s: &'r Statement<'a>) -> R<()> {
        let mark = self.f.temps.len();
        self.stmt_inner(s)?;
        self.release_temps(mark);
        Ok(())
    }

    fn stmt_inner(&mut self, s: &'r Statement<'a>) -> R<()> {
        match s {
            Statement::ExpressionStatement(e) => {
                self.expr_discard(&e.expression)?;
            }
            Statement::VariableDeclaration(d) => self.var_decl(d)?,
            Statement::ExportDeclaration(e) => match &e.declaration {
                Declaration::VariableDeclaration(d) => self.var_decl(d)?,
                _ => {}
            },
            Statement::FunctionDeclaration(_)
            | Statement::ClassDeclaration(_)
            | Statement::TSInterfaceDeclaration(_)
            | Statement::TSTypeAliasDeclaration(_)
            | Statement::EmptyStatement(_) => {
                if self.f.scopes.len() > 1
                    && matches!(s, Statement::FunctionDeclaration(_) | Statement::ClassDeclaration(_))
                {
                    return err(
                        s.span().start,
                        "nested function / class declarations are not supported yet (closures are on the roadmap)",
                    );
                }
            }
            Statement::BlockStatement(b) => {
                self.push_scope();
                let r = self.stmts(&b.body);
                self.pop_scope();
                r?;
            }
            Statement::IfStatement(i) => self.if_stmt(i)?,
            Statement::WhileStatement(w) => self.while_stmt(w)?,
            Statement::DoWhileStatement(w) => self.do_while(w)?,
            Statement::ForStatement(f) => self.for_stmt(f)?,
            Statement::ForOfStatement(f) => self.for_of(f)?,
            Statement::ReturnStatement(r) => {
                let pos = r.span.start;
                let val = match &r.argument {
                    Some(e) => {
                        let hint = self.f.ret_ty.clone();
                        Some(self.expr(e, hint.as_ref())?)
                    }
                    None => None,
                };
                self.do_return(val, pos)?;
            }
            Statement::BreakStatement(b) => {
                if b.label.is_some() {
                    return err(b.span.start, "labeled break is not supported yet");
                }
                let Some(l) = self.f.loops.last() else { return err(b.span.start, "`break` outside loop") };
                let (target, depth) = (l.brk, l.depth);
                self.release_scopes_from(depth);
                self.terminate_and_continue_dead(Term::Jump(target));
            }
            Statement::ContinueStatement(c) => {
                if c.label.is_some() {
                    return err(c.span.start, "labeled continue is not supported yet");
                }
                let Some(l) = self.f.loops.iter().rev().find(|l| l.cont.is_some()) else {
                    return err(c.span.start, "`continue` outside loop");
                };
                let (target, depth) = (l.cont.unwrap(), l.depth);
                self.release_scopes_from(depth);
                self.terminate_and_continue_dead(Term::Jump(target));
            }
            Statement::ThrowStatement(t) => {
                let mut arg = &t.argument;

                if let Expression::NewExpression(n) = arg {
                    if let Expression::Identifier(id) = &n.callee {
                        if matches!(id.name.as_str(), "Error" | "TypeError" | "RangeError") {
                            if let Some(a0) = n.arguments.first().and_then(|a| a.as_expression()) {
                                arg = a0;
                            }
                        }
                    }
                }
                let v = self.expr(arg, None)?;
                if v.ty != Ty::Str {
                    return err(
                        t.span.start,
                        "can only `throw` a string or `new Error(string)` (exceptions are on the roadmap)",
                    );
                }
                self.rt("rt_throw", &[v.v]);
                self.terminate_and_continue_dead(Term::Unreachable);
            }
            Statement::SwitchStatement(sw) => self.switch_stmt(sw)?,
            Statement::TryStatement(t) => {
                return err(t.span.start, "try/catch is not supported yet (zero-cost unwinding is on the roadmap)")
            }
            Statement::ImportDeclaration(i) => {
                return err(
                    i.span.start,
                    "imports are not supported yet (whole-program multi-module compilation is on the roadmap)",
                )
            }
            other => return err(other.span().start, "unsupported statement"),
        }
        Ok(())
    }

    fn var_decl(&mut self, d: &'r VariableDeclaration<'a>) -> R<()> {
        let is_const = matches!(d.kind, VariableDeclarationKind::Const);
        if matches!(d.kind, VariableDeclarationKind::Using | VariableDeclarationKind::AwaitUsing) {
            return err(d.span.start, "`using` is not supported");
        }
        for decl in &d.declarations {
            let name = match &decl.id {
                BindingPattern::BindingIdentifier(b) => b.name.as_str().to_string(),
                _ => return err(decl.span.start, "destructuring declarations are not supported yet"),
            };
            let ann = match &decl.type_annotation {
                Some(a) => Some(self.ty_from(&a.type_annotation)?),
                None => None,
            };
            let Some(init) = &decl.init else {
                return err(
                    decl.span.start,
                    format!("`{name}` needs an initializer (uninitialized variables could break memory safety)"),
                );
            };
            let top = self.f.is_main && self.f.scopes.len() == 1;

            if top && is_const && ann.as_ref().map(|t| matches!(t, Ty::Num | Ty::Bool)).unwrap_or(true) {
                if let Some(c) = const_literal(init) {
                    let (loc, ty) = match c {
                        Const::Num(x) => (Loc::ConstNum(x), Ty::Num),
                        Const::Bool(b) => (Loc::ConstBool(b), Ty::Bool),
                    };
                    let id = self.fresh_var_id();
                    self.global_scope.insert(name, Var { loc, ty, id, mutable: false });
                    continue;
                }
            }

            let val = self.expr(init, ann.as_ref())?;
            let ty = match &ann {
                Some(t) => {
                    self.check_assign(&val.ty, t, decl.span.start)?;
                    t.clone()
                }
                None => match val.ty {
                    Ty::Null => return err(decl.span.start, "cannot infer a type from `null`, add a type annotation"),
                    Ty::Void => return err(decl.span.start, "cannot assign a `void` value"),
                    ref t => t.clone(),
                },
            };
            let c = self.consume(&val);

            if top && self.fn_referenced.contains(&name) {
                let gid = self.globals.len() as GlobalId;
                self.globals.push(Global { name: name.clone(), mty: mty_of(&ty).unwrap() });
                self.emit(Inst::GlobalStore(gid, c));
                if ty.is_rc() {
                    self.rc_globals.push(gid);
                }
                let id = self.fresh_var_id();
                self.global_scope.insert(name, Var { loc: Loc::Global(gid), ty, id, mutable: !is_const });
            } else {
                let v = self.vreg_for(&ty);
                self.emit(Inst::Mov(v, c));
                let var = self.declare_local(&name, ty, v, !is_const);
                if top {
                    let _ = var;
                }
            }
        }
        Ok(())
    }

    pub fn do_return(&mut self, val: Option<Val>, pos: u32) -> R<()> {
        let rv = match val {
            None => {
                match &self.f.ret_ty {
                    Some(t) if *t != Ty::Void => {
                        return err(pos, format!("expected a `{}` return value", self.ty_name(t)))
                    }
                    None => self.f.ret_ty = Some(Ty::Void),
                    _ => {}
                }
                None
            }
            Some(val) => {
                if val.ty == Ty::Void {
                    if let Some(t) = &self.f.ret_ty {
                        if *t != Ty::Void {
                            return err(pos, "returning void from a non-void function");
                        }
                    } else {
                        self.f.ret_ty = Some(Ty::Void);
                    }
                    None
                } else {
                    match self.f.ret_ty.clone() {
                        Some(t) => {
                            self.check_assign(&val.ty, &t, pos)?;
                        }
                        None => {
                            if val.ty == Ty::Null {
                                self.f.ret_null_pending = true;
                            } else if self.f.ret_null_pending {
                                self.f.ret_ty = Some(self.make_nullable(val.ty.clone(), pos)?);
                            } else {
                                self.f.ret_ty = Some(val.ty.clone());
                            }
                        }
                    }
                    Some(self.consume(&val))
                }
            }
        };

        let temps: Vec<(V, bool)> = self.f.temps.clone();
        for (v, n) in temps.iter().rev() {
            self.emit(Inst::Release(*v, *n));
        }
        self.release_scopes_from(0);
        self.terminate_and_continue_dead(Term::Ret(rv));
        Ok(())
    }

    pub fn branch(&mut self, e: &'r Expression<'a>, t: Bb, f: Bb) -> R<()> {
        match e {
            Expression::ParenthesizedExpression(p) => self.branch(&p.expression, t, f),
            Expression::UnaryExpression(u) if matches!(u.operator, UnaryOperator::LogicalNot) => {
                self.branch(&u.argument, f, t)
            }
            Expression::LogicalExpression(l) if matches!(l.operator, LogicalOperator::And) => {
                let mid = self.new_block();
                self.branch(&l.left, mid, f)?;
                self.switch_to(mid);
                let saved = self.f.narrowed.clone();
                self.apply_narrow(&l.left, true);
                let r = self.branch(&l.right, t, f);
                self.f.narrowed = saved;
                r
            }
            Expression::LogicalExpression(l) if matches!(l.operator, LogicalOperator::Or) => {
                let mid = self.new_block();
                self.branch(&l.left, t, mid)?;
                self.switch_to(mid);
                let saved = self.f.narrowed.clone();
                self.apply_narrow(&l.left, false);
                let r = self.branch(&l.right, t, f);
                self.f.narrowed = saved;
                r
            }
            _ => {
                let mark = self.f.temps.len();
                let val = self.expr(e, None)?;
                let b = self.truthy(&val, e_span(e))?;
                self.release_temps(mark);
                self.terminate_and_continue_dead(Term::Br(b, t, f));
                Ok(())
            }
        }
    }

    pub fn truthy(&mut self, v: &Val, pos: u32) -> R<V> {
        match &v.ty {
            Ty::Bool => Ok(v.v),
            Ty::Num => {
                let z = self.num(0.0);
                let ne = self.vreg(MTy::I8);
                self.emit(Inst::Cmp(ne, CmpOp::Ne, v.v, z.v));
                let nn = self.vreg(MTy::I8);
                self.emit(Inst::Cmp(nn, CmpOp::Eq, v.v, v.v));
                let r = self.vreg(MTy::I8);
                self.emit(Inst::Bin(r, BinOp::And, ne, nn));
                Ok(r)
            }
            Ty::Nullable(inner) if matches!(**inner, Ty::Str) => {
                err(pos, "truthiness of `string | null` is ambiguous (\"\" vs null): compare explicitly")
            }
            Ty::Nullable(_) => {
                let n = self.null();
                let r = self.vreg(MTy::I8);
                self.emit(Inst::Cmp(r, CmpOp::Ne, v.v, n.v));
                Ok(r)
            }
            Ty::Str => {
                let l = self.rt("rt_str_len", &[v.v]).unwrap();
                let z = self.num(0.0);
                let r = self.vreg(MTy::I8);
                self.emit(Inst::Cmp(r, CmpOp::Ne, l, z.v));
                Ok(r)
            }
            Ty::Class(_) | Ty::Array(_) | Ty::Func(_) => Ok(self.boolean(true).v),
            Ty::Null => Ok(self.boolean(false).v),
            Ty::Void => err(pos, "a `void` value has no truthiness"),
        }
    }

    fn narrow_ids(&self, e: &Expression<'a>, when: bool, out: &mut Vec<usize>) {
        match e {
            Expression::ParenthesizedExpression(p) => self.narrow_ids(&p.expression, when, out),
            Expression::Identifier(id) if when => {
                if let Some(v) = self.lookup_var(id.name.as_str()) {
                    if v.ty.is_nullable() {
                        out.push(v.id);
                    }
                }
            }
            Expression::UnaryExpression(u) if matches!(u.operator, UnaryOperator::LogicalNot) => {
                self.narrow_ids(&u.argument, !when, out)
            }
            Expression::LogicalExpression(l) => match l.operator {
                LogicalOperator::And if when => {
                    self.narrow_ids(&l.left, true, out);
                    self.narrow_ids(&l.right, true, out);
                }
                LogicalOperator::Or if !when => {
                    self.narrow_ids(&l.left, false, out);
                    self.narrow_ids(&l.right, false, out);
                }
                _ => {}
            },
            Expression::BinaryExpression(b) => {
                let is_eq = matches!(b.operator, BinaryOperator::StrictEquality | BinaryOperator::Equality);
                let is_ne = matches!(b.operator, BinaryOperator::StrictInequality | BinaryOperator::Inequality);
                if !(is_eq || is_ne) {
                    return;
                }
                let non_null_when = (is_ne && when) || (is_eq && !when);
                if !non_null_when {
                    return;
                }
                let (id, other) = match (&b.left, &b.right) {
                    (Expression::Identifier(i), o) => (i, o),
                    (o, Expression::Identifier(i)) => (i, o),
                    _ => return,
                };
                let other_is_null = match other {
                    Expression::NullLiteral(_) => true,
                    Expression::Identifier(u) => u.name.as_str() == "undefined",
                    _ => false,
                };
                if other_is_null {
                    if let Some(v) = self.lookup_var(id.name.as_str()) {
                        if v.ty.is_nullable() {
                            out.push(v.id);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub fn apply_narrow(&mut self, e: &Expression<'a>, when: bool) {
        let mut ids = vec![];
        self.narrow_ids(e, when, &mut ids);
        for i in ids {
            self.f.narrowed.insert(i);
        }
    }

    fn kill_assigned<F: FnOnce(&mut AssignedNames)>(&mut self, f: F) {
        let mut a = AssignedNames::default();
        f(&mut a);
        for n in a.names {
            if let Some(v) = self.lookup_var(&n) {
                self.f.narrowed.remove(&v.id);
            }
        }
    }

    fn if_stmt(&mut self, i: &'r IfStatement<'a>) -> R<()> {
        let then_bb = self.new_block();
        let else_bb = self.new_block();
        let join = self.new_block();
        self.branch(&i.test, then_bb, else_bb)?;
        let saved = self.f.narrowed.clone();

        self.switch_to(then_bb);
        self.apply_narrow(&i.test, true);
        self.scoped_stmt(&i.consequent)?;
        self.terminate(Term::Jump(join));
        self.f.narrowed = saved.clone();

        self.switch_to(else_bb);
        self.apply_narrow(&i.test, false);
        if let Some(a) = &i.alternate {
            self.scoped_stmt(a)?;
        }
        self.terminate(Term::Jump(join));
        self.f.narrowed = saved;

        self.switch_to(join);

        if i.alternate.is_none() && diverges(&i.consequent) {
            self.apply_narrow(&i.test, false);
        } else if let Some(a) = &i.alternate {
            if diverges(a) && !diverges(&i.consequent) {
                self.apply_narrow(&i.test, true);
            }
        }
        Ok(())
    }

    fn while_stmt(&mut self, w: &'r WhileStatement<'a>) -> R<()> {
        let cond = self.new_block();
        let body = self.new_block();
        let end = self.new_block();
        self.kill_assigned(|a| {
            a.visit_expression(&w.test);
            a.visit_statement(&w.body);
        });
        self.terminate(Term::Jump(cond));
        self.switch_to(cond);
        self.branch(&w.test, body, end)?;
        let saved = self.f.narrowed.clone();
        self.switch_to(body);
        self.apply_narrow(&w.test, true);
        self.f.loops.push(LoopCtx { brk: end, cont: Some(cond), depth: self.f.scopes.len() });
        self.scoped_stmt(&w.body)?;
        self.f.loops.pop();
        self.terminate(Term::Jump(cond));
        self.f.narrowed = saved;
        self.switch_to(end);
        self.apply_narrow(&w.test, false);
        Ok(())
    }

    fn do_while(&mut self, w: &'r DoWhileStatement<'a>) -> R<()> {
        let body = self.new_block();
        let cond = self.new_block();
        let end = self.new_block();
        self.kill_assigned(|a| {
            a.visit_expression(&w.test);
            a.visit_statement(&w.body);
        });
        self.terminate(Term::Jump(body));
        self.switch_to(body);
        let saved = self.f.narrowed.clone();
        self.f.loops.push(LoopCtx { brk: end, cont: Some(cond), depth: self.f.scopes.len() });
        self.scoped_stmt(&w.body)?;
        self.f.loops.pop();
        self.terminate(Term::Jump(cond));
        self.f.narrowed = saved;
        self.switch_to(cond);
        self.branch(&w.test, body, end)?;
        self.switch_to(end);
        Ok(())
    }

    fn for_stmt(&mut self, f: &'r ForStatement<'a>) -> R<()> {
        self.push_scope();
        if let Some(init) = &f.init {
            let mark = self.f.temps.len();
            match init {
                ForStatementInit::VariableDeclaration(d) => self.var_decl(d)?,
                other => {
                    let e = other.as_expression().unwrap();
                    self.expr_discard(e)?;
                }
            }
            self.release_temps(mark);
        }
        self.kill_assigned(|a| {
            if let Some(t) = &f.test {
                a.visit_expression(t);
            }
            if let Some(u) = &f.update {
                a.visit_expression(u);
            }
            a.visit_statement(&f.body);
        });
        let cond = self.new_block();
        let body = self.new_block();
        let upd = self.new_block();
        let end = self.new_block();
        self.terminate(Term::Jump(cond));
        self.switch_to(cond);
        let saved = self.f.narrowed.clone();
        match &f.test {
            Some(t) => self.branch(t, body, end)?,
            None => self.terminate(Term::Jump(body)),
        }
        self.switch_to(body);
        if let Some(t) = &f.test {
            self.apply_narrow(t, true);
        }
        self.f.loops.push(LoopCtx { brk: end, cont: Some(upd), depth: self.f.scopes.len() });
        self.scoped_stmt(&f.body)?;
        self.f.loops.pop();
        self.terminate(Term::Jump(upd));
        self.switch_to(upd);
        if let Some(u) = &f.update {
            let mark = self.f.temps.len();
            self.expr_discard(u)?;
            self.release_temps(mark);
        }
        self.terminate(Term::Jump(cond));
        self.f.narrowed = saved;
        self.switch_to(end);
        self.pop_scope();
        Ok(())
    }

    fn for_of(&mut self, f: &'r ForOfStatement<'a>) -> R<()> {
        if f.r#await {
            return err(f.span.start, "`for await` is not supported");
        }
        let (name, is_const) = match &f.left {
            ForStatementLeft::VariableDeclaration(d) if d.declarations.len() == 1 => match &d.declarations[0].id {
                BindingPattern::BindingIdentifier(b) => {
                    (b.name.as_str().to_string(), matches!(d.kind, VariableDeclarationKind::Const))
                }
                _ => return err(d.span.start, "destructuring in `for…of` is not supported yet"),
            },
            _ => return err(f.span.start, "unsupported `for…of` binding"),
        };
        self.push_scope();
        let arr_val = self.expr(&f.right, None)?;
        let Ty::Array(elem_ty) = arr_val.ty.clone() else {
            return err(f.span.start, format!("`for…of` needs an array, found `{}`", self.ty_name(&arr_val.ty)));
        };
        let elem_ty = *elem_ty;
        let arr_v = self.vreg(MTy::Rc);
        let c = self.consume(&arr_val);
        self.emit(Inst::Mov(arr_v, c));
        self.declare_local("%iter", arr_val.ty.clone(), arr_v, false);
        let idx = self.vreg(MTy::F64);
        self.emit(Inst::F64(idx, 0.0));

        let cond = self.new_block();
        let body = self.new_block();
        let upd = self.new_block();
        let end = self.new_block();
        self.terminate(Term::Jump(cond));
        self.switch_to(cond);
        let len = self.vreg(MTy::F64);
        self.emit(Inst::ArrLen(len, arr_v));
        let lt = self.vreg(MTy::I8);
        self.emit(Inst::Cmp(lt, CmpOp::Lt, idx, len));
        self.terminate(Term::Br(lt, body, end));

        self.switch_to(body);
        self.kill_assigned(|a| a.visit_statement(&f.body));
        self.push_scope();
        let item = self.vreg_for(&elem_ty);
        self.emit(Inst::ArrGet(item, arr_v, idx));
        if elem_ty.is_rc() {
            self.emit(Inst::Retain(item, elem_ty.is_nullable()));
        }
        self.declare_local(&name, elem_ty, item, !is_const);
        self.f.loops.push(LoopCtx { brk: end, cont: Some(upd), depth: self.f.scopes.len() - 1 });
        let r = self.stmt(&f.body);
        self.f.loops.pop();
        r?;
        self.pop_scope();
        self.terminate(Term::Jump(upd));

        self.switch_to(upd);
        let one = self.num(1.0);
        self.emit(Inst::Bin(idx, BinOp::Add, idx, one.v));
        self.terminate(Term::Jump(cond));
        self.switch_to(end);
        self.pop_scope();
        Ok(())
    }

    fn switch_stmt(&mut self, sw: &'r SwitchStatement<'a>) -> R<()> {
        let disc = self.expr(&sw.discriminant, None)?;
        let end = self.new_block();
        let bodies: Vec<Bb> = sw.cases.iter().map(|_| self.new_block()).collect();
        let mut default_bb = None;

        for (i, c) in sw.cases.iter().enumerate() {
            match &c.test {
                Some(t) => {
                    let mark = self.f.temps.len();
                    let tv = self.expr(t, Some(&disc.ty))?;
                    let eq = self.equals(&disc, &tv, c.span.start, false)?;
                    self.release_temps(mark);
                    let next = self.new_block();
                    self.terminate(Term::Br(eq, bodies[i], next));
                    self.switch_to(next);
                }
                None => default_bb = Some(bodies[i]),
            }
        }
        self.terminate(Term::Jump(default_bb.unwrap_or(end)));
        self.push_scope();
        self.f.loops.push(LoopCtx { brk: end, cont: None, depth: self.f.scopes.len() });
        for (i, c) in sw.cases.iter().enumerate() {
            self.switch_to(bodies[i]);
            let r = self.stmts(&c.consequent);
            if r.is_err() {
                self.f.loops.pop();
                return r;
            }
            let next = bodies.get(i + 1).copied().unwrap_or(end);
            self.terminate(Term::Jump(next));
        }
        self.f.loops.pop();
        self.switch_to(end);
        self.pop_scope();
        Ok(())
    }
}

pub enum Const {
    Num(f64),
    Bool(bool),
}

pub fn const_literal(e: &Expression) -> Option<Const> {
    match e {
        Expression::NumericLiteral(n) => Some(Const::Num(n.value)),
        Expression::BooleanLiteral(b) => Some(Const::Bool(b.value)),
        Expression::ParenthesizedExpression(p) => const_literal(&p.expression),
        Expression::UnaryExpression(u) if matches!(u.operator, UnaryOperator::UnaryNegation) => {
            match const_literal(&u.argument) {
                Some(Const::Num(x)) => Some(Const::Num(-x)),
                _ => None,
            }
        }
        _ => None,
    }
}
