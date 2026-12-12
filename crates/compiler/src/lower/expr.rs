use super::decls::{e_span, prop_key_name};
use super::*;
use oxc_span::GetSpan;
use std::rc::Rc;

pub enum Place {
    Var(Var),
    Field { obj: Val, off: i32, ty: Ty },
    Elem { arr: V, idx: V, ty: Ty },
}

impl<'r, 'a> Lowerer<'r, 'a> {
    pub fn expr_discard(&mut self, e: &'r Expression<'a>) -> R<()> {
        self.expr(e, None)?;
        Ok(())
    }

    pub fn arg_expr(&self, a: &'r Argument<'a>) -> R<&'r Expression<'a>> {
        match a.as_expression() {
            Some(e) => Ok(e),
            None => err(a.span().start, "spread arguments are not supported yet"),
        }
    }

    pub fn expr(&mut self, e: &'r Expression<'a>, hint: Option<&Ty>) -> R<Val> {
        match e {
            Expression::NumericLiteral(n) => Ok(self.num(n.value)),
            Expression::StringLiteral(s) => {
                let text = match s.value.as_str() {
                    Some(t) => t.to_string(),
                    None => return err(s.span.start, "string literals with lone surrogates are not supported"),
                };
                Ok(self.str_const(&text))
            }
            Expression::BooleanLiteral(b) => Ok(self.boolean(b.value)),
            Expression::NullLiteral(_) => Ok(self.null()),
            Expression::ParenthesizedExpression(p) => self.expr(&p.expression, hint),
            Expression::TemplateLiteral(t) => self.template(t),
            Expression::Identifier(id) => self.ident(id),
            Expression::ThisExpression(t) => match &self.f.this {
                Some((var, cid)) => {
                    let Loc::Reg(v) = var.loc else { unreachable!() };
                    Ok(Val { v, ty: Ty::Class(*cid), own: false })
                }
                None => err(t.span.start, "`this` is only available inside methods"),
            },
            Expression::BinaryExpression(b) => self.binary(b),
            Expression::LogicalExpression(l) => self.logical(l, hint),
            Expression::UnaryExpression(u) => self.unary(u),
            Expression::UpdateExpression(u) => self.update(u),
            Expression::AssignmentExpression(a) => self.assign(a),
            Expression::ConditionalExpression(c) => self.conditional(c, hint),
            Expression::CallExpression(c) => self.call(c, hint),
            Expression::NewExpression(n) => self.new_expr(n),
            Expression::StaticMemberExpression(m) => self.member_static(m),
            Expression::ComputedMemberExpression(m) => self.member_computed(m),
            Expression::ArrayExpression(a) => self.array_lit(a, hint),
            Expression::ObjectExpression(o) => self.object_lit(o, hint),
            Expression::ArrowFunctionExpression(a) => self.arrow(a, hint),
            Expression::SequenceExpression(s) => {
                let mut last = None;
                for (i, x) in s.expressions.iter().enumerate() {
                    if i + 1 == s.expressions.len() {
                        last = Some(self.expr(x, hint)?);
                    } else {
                        self.expr_discard(x)?;
                    }
                }
                Ok(last.unwrap())
            }
            Expression::TSAsExpression(a) => {
                let target = self.ty_from(&a.type_annotation)?;
                let v = self.expr(&a.expression, Some(&target))?;
                if v.ty.assignable_to(&target) {
                    Ok(Val { ty: target, ..v })
                } else if target.assignable_to(&v.ty) {
                    let id = self.intern("TypeError: non-null assertion failed");
                    self.emit(Inst::NullCheck(v.v, id));
                    Ok(Val { ty: target, ..v })
                } else {
                    err(
                        a.span.start,
                        format!("cannot convert `{}` to `{}` with `as`", self.ty_name(&v.ty), self.ty_name(&target)),
                    )
                }
            }
            Expression::TSSatisfiesExpression(a) => self.expr(&a.expression, hint),
            Expression::TSNonNullExpression(n) => {
                let v = self.expr(&n.expression, hint)?;
                if let Ty::Nullable(inner) = &v.ty {
                    let id = self.intern("TypeError: non-null assertion failed");
                    self.emit(Inst::NullCheck(v.v, id));
                    Ok(Val { ty: (**inner).clone(), ..v })
                } else {
                    Ok(v)
                }
            }
            Expression::ChainExpression(c) => err(c.span.start, "optional chaining (`?.`) is not supported yet"),
            Expression::FunctionExpression(f) => {
                err(f.span.start, "function expressions are not supported yet, use an arrow function instead")
            }
            Expression::ClassExpression(c) => err(c.span.start, "class expressions are not supported"),
            Expression::AwaitExpression(a) => err(a.span.start, "async/await is not supported yet"),
            other => err(other.span().start, "unsupported expression"),
        }
    }

    fn ident(&mut self, id: &'r IdentifierReference<'a>) -> R<Val> {
        let name = id.name.as_str();
        if let Some(var) = self.lookup_var(name) {
            return Ok(self.read_var(&var));
        }
        if let Some(&fid) = self.func_names.get(name) {
            return self.func_value(fid);
        }
        match name {
            "undefined" => Ok(self.null()),
            "NaN" => Ok(self.num(f64::NAN)),
            "Infinity" => Ok(self.num(f64::INFINITY)),
            _ => err(
                id.span.start,
                format!("cannot find `{name}` (captured variables / closures are not supported yet)"),
            ),
        }
    }

    pub fn func_value(&mut self, fid: Fid) -> R<Val> {
        self.ensure_lowered(fid)?;
        let slot = &self.funcs[fid as usize];
        if slot.this_class.is_some() {
            return err(0, "methods cannot be used as first-class values yet");
        }
        let ft = FnTy {
            params: slot.params.iter().map(|(_, t)| t.clone()).collect(),
            ret: slot.ret.clone().unwrap_or(Ty::Void),
        };
        let v = self.vreg(MTy::Ptr);
        self.emit(Inst::FuncAddr(v, fid));
        Ok(Val { v, ty: Ty::Func(Rc::new(ft)), own: false })
    }

    pub fn read_var(&mut self, var: &Var) -> Val {
        let ty = if self.f.narrowed.contains(&var.id) { var.ty.non_null() } else { var.ty.clone() };
        match &var.loc {
            Loc::Reg(v) => Val { v: *v, ty, own: false },
            Loc::ConstNum(x) => self.num(*x),
            Loc::ConstBool(b) => self.boolean(*b),
            Loc::Global(g) => {
                let d = self.vreg_for(&var.ty);
                self.emit(Inst::GlobalLoad(d, *g));
                if var.ty.is_rc() {
                    self.emit(Inst::Retain(d, var.ty.is_nullable()));
                }
                let v = self.owned_result(d, var.ty.clone());
                Val { ty, ..v }
            }
        }
    }

    fn place_ident(&mut self, id: &IdentifierReference<'a>) -> R<Place> {
        match self.lookup_var(id.name.as_str()) {
            Some(v) => Ok(Place::Var(v)),
            None => err(id.span.start, format!("cannot assign to unknown variable `{}`", id.name.as_str())),
        }
    }

    fn place_static(&mut self, m: &'r StaticMemberExpression<'a>) -> R<Place> {
        let obj = self.expr(&m.object, None)?;
        let name = m.property.name.as_str();
        match &obj.ty {
            Ty::Class(cid) => {
                let Some((idx, fty)) = self.classes[*cid].field(name) else {
                    return err(m.span.start, format!("no field `{name}` on `{}`", self.ty_name(&obj.ty)));
                };
                let ty = fty.clone();
                Ok(Place::Field { obj, off: 16 + 8 * idx as i32, ty })
            }
            Ty::Nullable(_) => err(m.span.start, "object is possibly null: check it first, or use `!`"),
            t => err(m.span.start, format!("cannot assign to a property of `{}`", self.ty_name(t))),
        }
    }

    fn place_computed(&mut self, m: &'r ComputedMemberExpression<'a>) -> R<Place> {
        let arr = self.expr(&m.object, None)?;
        let Ty::Array(elem) = arr.ty.clone() else {
            return err(m.span.start, format!("cannot index-assign into `{}`", self.ty_name(&arr.ty)));
        };
        let idx = self.expr(&m.expression, Some(&Ty::Num))?;
        if idx.ty != Ty::Num {
            return err(m.span.start, "array index must be a number");
        }
        Ok(Place::Elem { arr: arr.v, idx: idx.v, ty: *elem })
    }

    fn place_of_target(&mut self, t: &'r AssignmentTarget<'a>) -> R<Place> {
        match t {
            AssignmentTarget::AssignmentTargetIdentifier(id) => self.place_ident(id),
            AssignmentTarget::StaticMemberExpression(m) => self.place_static(m),
            AssignmentTarget::ComputedMemberExpression(m) => self.place_computed(m),
            other => {
                err(other.span().start, "unsupported assignment target (destructuring assignment is not supported yet)")
            }
        }
    }

    fn place_of_simple(&mut self, t: &'r SimpleAssignmentTarget<'a>) -> R<Place> {
        match t {
            SimpleAssignmentTarget::AssignmentTargetIdentifier(id) => self.place_ident(id),
            SimpleAssignmentTarget::StaticMemberExpression(m) => self.place_static(m),
            SimpleAssignmentTarget::ComputedMemberExpression(m) => self.place_computed(m),
            other => err(other.span().start, "unsupported update target"),
        }
    }

    fn place_ty(&self, p: &Place) -> Ty {
        match p {
            Place::Var(v) => v.ty.clone(),
            Place::Field { ty, .. } | Place::Elem { ty, .. } => ty.clone(),
        }
    }

    fn load_place(&mut self, p: &Place) -> Val {
        match p {
            Place::Var(v) => self.read_var(v),
            Place::Field { obj, off, ty } => {
                let d = self.vreg_for(ty);
                self.emit(Inst::Load(d, obj.v, *off));
                if ty.is_rc() {
                    self.emit(Inst::Retain(d, ty.is_nullable()));
                }
                self.owned_result(d, ty.clone())
            }
            Place::Elem { arr, idx, ty } => {
                let d = self.vreg_for(ty);
                self.emit(Inst::ArrGet(d, *arr, *idx));
                if ty.is_rc() {
                    self.emit(Inst::Retain(d, ty.is_nullable()));
                }
                self.owned_result(d, ty.clone())
            }
        }
    }

    fn store_place(&mut self, p: &Place, val: &Val, pos: u32) -> R<()> {
        let pty = self.place_ty(p);
        self.check_assign(&val.ty, &pty, pos)?;
        match p {
            Place::Var(var) => {
                if !var.mutable {
                    return err(pos, "cannot assign to a `const` variable");
                }
                match &var.loc {
                    Loc::Reg(v) => {
                        let c = self.consume(val);
                        if pty.is_rc() {
                            self.emit(Inst::Release(*v, pty.is_nullable()));
                        }
                        self.emit(Inst::Mov(*v, c));
                    }
                    Loc::Global(g) => {
                        let c = self.consume(val);
                        if pty.is_rc() {
                            let old = self.vreg_for(&pty);
                            self.emit(Inst::GlobalLoad(old, *g));
                            self.emit(Inst::GlobalStore(*g, c));
                            self.emit(Inst::Release(old, pty.is_nullable()));
                        } else {
                            self.emit(Inst::GlobalStore(*g, c));
                        }
                    }
                    _ => return err(pos, "cannot assign to a constant"),
                }

                if var.ty.is_nullable() {
                    if val.ty.is_nullable() || val.ty == Ty::Null {
                        self.f.narrowed.remove(&var.id);
                    } else {
                        self.f.narrowed.insert(var.id);
                    }
                }
            }
            Place::Field { obj, off, ty } => {
                let c = self.consume(val);
                if ty.is_rc() {
                    let old = self.vreg_for(ty);
                    self.emit(Inst::Load(old, obj.v, *off));
                    self.emit(Inst::Store(obj.v, *off, c));
                    self.emit(Inst::Release(old, ty.is_nullable()));
                } else {
                    self.emit(Inst::Store(obj.v, *off, c));
                }
            }
            Place::Elem { arr, idx, .. } => {
                let c = self.consume(val);
                self.emit(Inst::ArrSet(*arr, *idx, c));
            }
        }
        Ok(())
    }

    fn assign(&mut self, a: &'r AssignmentExpression<'a>) -> R<Val> {
        let pos = a.span.start;
        let place = self.place_of_target(&a.left)?;
        let pty = self.place_ty(&place);
        let op = match a.operator {
            AssignmentOperator::Assign => None,
            AssignmentOperator::Addition => Some(BinaryOperator::Addition),
            AssignmentOperator::Subtraction => Some(BinaryOperator::Subtraction),
            AssignmentOperator::Multiplication => Some(BinaryOperator::Multiplication),
            AssignmentOperator::Division => Some(BinaryOperator::Division),
            AssignmentOperator::Remainder => Some(BinaryOperator::Remainder),
            AssignmentOperator::Exponential => Some(BinaryOperator::Exponential),
            AssignmentOperator::ShiftLeft => Some(BinaryOperator::ShiftLeft),
            AssignmentOperator::ShiftRight => Some(BinaryOperator::ShiftRight),
            AssignmentOperator::ShiftRightZeroFill => Some(BinaryOperator::ShiftRightZeroFill),
            AssignmentOperator::BitwiseOR => Some(BinaryOperator::BitwiseOR),
            AssignmentOperator::BitwiseXOR => Some(BinaryOperator::BitwiseXOR),
            AssignmentOperator::BitwiseAnd => Some(BinaryOperator::BitwiseAnd),
            _ => return err(pos, "logical assignment operators (`&&=`, `||=`, `??=`) are not supported yet"),
        };
        let val = match op {
            None => self.expr(&a.right, Some(&pty))?,
            Some(op) => {
                let old = self.load_place(&place);
                let rhs = self.expr(&a.right, None)?;
                self.arith(op, &old, &rhs, pos)?
            }
        };
        self.store_place(&place, &val, pos)?;
        Ok(Val { v: val.v, ty: pty, own: false })
    }

    fn update(&mut self, u: &'r UpdateExpression<'a>) -> R<Val> {
        let pos = u.span.start;
        let place = self.place_of_simple(&u.argument)?;
        let ty = self.place_ty(&place);
        if ty != Ty::Num {
            return err(pos, "`++` / `--` need a number");
        }
        let old = self.load_place(&place);
        let keep = self.vreg(MTy::F64);
        self.emit(Inst::Mov(keep, old.v));
        let one = self.num(1.0);
        let nv = self.vreg(MTy::F64);
        let op = if matches!(u.operator, UpdateOperator::Increment) { BinOp::Add } else { BinOp::Sub };
        self.emit(Inst::Bin(nv, op, keep, one.v));
        let newv = Val { v: nv, ty: Ty::Num, own: false };
        self.store_place(&place, &newv, pos)?;
        Ok(Val { v: if u.prefix { nv } else { keep }, ty: Ty::Num, own: false })
    }

    pub fn to_str(&mut self, v: &Val, pos: u32) -> R<Val> {
        match &v.ty {
            Ty::Str => Ok(v.clone()),
            Ty::Num => Ok(self.rt_val("rt_num_to_str", &[v.v], Ty::Str)),
            Ty::Bool => Ok(self.rt_val("rt_bool_to_str", &[v.v], Ty::Str)),
            t => err(pos, format!("cannot convert `{}` to string implicitly", self.ty_name(t))),
        }
    }

    pub fn arith(&mut self, op: BinaryOperator, l: &Val, r: &Val, pos: u32) -> R<Val> {
        use BinaryOperator as B;
        if matches!(op, B::Addition) && (l.ty == Ty::Str || r.ty == Ty::Str) {
            let ls = self.to_str(l, pos)?;
            let rs = self.to_str(r, pos)?;
            return Ok(self.rt_val("rt_str_concat", &[ls.v, rs.v], Ty::Str));
        }
        if l.ty != Ty::Num || r.ty != Ty::Num {
            return err(
                pos,
                format!(
                    "operator needs numbers, found `{}` and `{}` (no implicit coercions in the strict subset)",
                    self.ty_name(&l.ty),
                    self.ty_name(&r.ty)
                ),
            );
        }
        let bop = match op {
            B::Addition => BinOp::Add,
            B::Subtraction => BinOp::Sub,
            B::Multiplication => BinOp::Mul,
            B::Division => BinOp::Div,
            B::Remainder => BinOp::Rem,
            B::Exponential => BinOp::Pow,
            B::BitwiseAnd => BinOp::BitAnd,
            B::BitwiseOR => BinOp::BitOr,
            B::BitwiseXOR => BinOp::BitXor,
            B::ShiftLeft => BinOp::Shl,
            B::ShiftRight => BinOp::Shr,
            B::ShiftRightZeroFill => BinOp::UShr,
            _ => return err(pos, "unsupported operator"),
        };
        let d = self.vreg(MTy::F64);
        self.emit(Inst::Bin(d, bop, l.v, r.v));
        Ok(Val { v: d, ty: Ty::Num, own: false })
    }

    pub fn equals(&mut self, a: &Val, b: &Val, pos: u32, negate: bool) -> R<V> {
        let cop = if negate { CmpOp::Ne } else { CmpOp::Eq };
        let r = self.vreg(MTy::I8);
        match (&a.ty, &b.ty) {
            (Ty::Num, Ty::Num) | (Ty::Bool, Ty::Bool) => {
                self.emit(Inst::Cmp(r, cop, a.v, b.v));
            }
            (Ty::Str, Ty::Str) => {
                let e = self.rt("rt_str_eq", &[a.v, b.v]).unwrap();
                if negate {
                    self.emit(Inst::Un(r, UnOp::Not, e));
                } else {
                    return Ok(e);
                }
            }
            (x, y) if x.is_rc() && y.is_rc() || *x == Ty::Null || *y == Ty::Null => {
                let strs = matches!(x.non_null(), Ty::Str) && !matches!(y, Ty::Null) && !matches!(x, Ty::Null);
                if strs {
                    return err(pos, "comparing `string | null` values by content needs a null check first");
                }
                self.emit(Inst::Cmp(r, cop, a.v, b.v));
            }
            (x, y) => {
                return err(pos, format!("cannot compare `{}` with `{}`", self.ty_name(x), self.ty_name(y)));
            }
        }
        Ok(r)
    }

    fn add_chain(&mut self, ops: &[&'r Expression<'a>], pos: u32) -> R<Val> {
        let mut acc = self.expr(ops[0], None)?;
        let mut pieces: Vec<Val> = vec![];
        let mut str_mode = false;
        for e in &ops[1..] {
            let r = self.expr(e, None)?;
            if !str_mode {
                if acc.ty == Ty::Str || r.ty == Ty::Str {
                    str_mode = true;
                    let a = self.to_str(&acc, pos)?;
                    let b = self.to_str(&r, pos)?;
                    pieces.push(a);
                    pieces.push(b);
                } else {
                    acc = self.arith(BinaryOperator::Addition, &acc, &r, pos)?;
                }
            } else {
                let b = self.to_str(&r, pos)?;
                pieces.push(b);
            }
        }
        if str_mode {
            Ok(self.concat_vals(pieces))
        } else {
            Ok(acc)
        }
    }

    pub fn concat_vals(&mut self, mut parts: Vec<Val>) -> Val {
        while parts.len() > 6 {
            let rest = parts.split_off(6);
            let vs: Vec<V> = parts.iter().map(|p| p.v).collect();
            let head = self.rt_val("rt_str_concat6", &vs, Ty::Str);
            parts = std::iter::once(head).chain(rest).collect();
        }
        let vs: Vec<V> = parts.iter().map(|p| p.v).collect();
        match parts.len() {
            0 => self.str_const(""),
            1 => parts.pop().unwrap(),
            2 => self.rt_val("rt_str_concat", &vs, Ty::Str),
            3 => self.rt_val("rt_str_concat3", &vs, Ty::Str),
            4 => self.rt_val("rt_str_concat4", &vs, Ty::Str),
            5 => self.rt_val("rt_str_concat5", &vs, Ty::Str),
            _ => self.rt_val("rt_str_concat6", &vs, Ty::Str),
        }
    }

    fn binary(&mut self, b: &'r BinaryExpression<'a>) -> R<Val> {
        use BinaryOperator as B;
        let pos = b.span.start;
        if matches!(b.operator, B::Addition) {
            if let Expression::BinaryExpression(l) = &b.left {
                if matches!(l.operator, B::Addition) {
                    let mut ops: Vec<&'r Expression<'a>> = vec![];
                    fn collect<'r, 'a>(e: &'r Expression<'a>, out: &mut Vec<&'r Expression<'a>>) {
                        match e {
                            Expression::BinaryExpression(x) if matches!(x.operator, BinaryOperator::Addition) => {
                                collect(&x.left, out);
                                out.push(&x.right);
                            }
                            _ => out.push(e),
                        }
                    }
                    collect(&b.left, &mut ops);
                    ops.push(&b.right);
                    return self.add_chain(&ops, pos);
                }
            }
        }
        let l = self.expr(&b.left, None)?;
        let r = self.expr(&b.right, Some(&l.ty))?;
        match b.operator {
            B::StrictEquality | B::Equality => {
                let v = self.equals(&l, &r, pos, false)?;
                Ok(Val { v, ty: Ty::Bool, own: false })
            }
            B::StrictInequality | B::Inequality => {
                let v = self.equals(&l, &r, pos, true)?;
                Ok(Val { v, ty: Ty::Bool, own: false })
            }
            B::LessThan | B::LessEqualThan | B::GreaterThan | B::GreaterEqualThan => {
                let cop = match b.operator {
                    B::LessThan => CmpOp::Lt,
                    B::LessEqualThan => CmpOp::Le,
                    B::GreaterThan => CmpOp::Gt,
                    _ => CmpOp::Ge,
                };
                let d = self.vreg(MTy::I8);
                match (&l.ty, &r.ty) {
                    (Ty::Num, Ty::Num) => self.emit(Inst::Cmp(d, cop, l.v, r.v)),
                    (Ty::Str, Ty::Str) => {
                        let c = self.rt("rt_str_cmp", &[l.v, r.v]).unwrap();
                        let z = self.int(MTy::I64, 0);
                        self.emit(Inst::Cmp(d, cop, c, z));
                    }
                    (x, y) => return err(pos, format!("cannot order `{}` and `{}`", self.ty_name(x), self.ty_name(y))),
                }
                Ok(Val { v: d, ty: Ty::Bool, own: false })
            }
            B::In | B::Instanceof => {
                err(pos, "`in` / `instanceof` are not supported (static types make them unnecessary)")
            }
            op => self.arith(op, &l, &r, pos),
        }
    }

    fn logical(&mut self, l: &'r LogicalExpression<'a>, hint: Option<&Ty>) -> R<Val> {
        let pos = l.span.start;
        match l.operator {
            LogicalOperator::Coalesce => {
                let left = self.expr(&l.left, None)?;
                let Ty::Nullable(inner) = left.ty.clone() else {
                    return Ok(left);
                };
                let res_ty_hint = (*inner).clone();
                let n = self.null();
                let isnull = self.vreg(MTy::I8);
                self.emit(Inst::Cmp(isnull, CmpOp::Eq, left.v, n.v));
                let rhs_bb = self.new_block();
                let lhs_bb = self.new_block();
                let join = self.new_block();
                let res = self.vreg(MTy::Rc);
                self.terminate(Term::Br(isnull, rhs_bb, lhs_bb));

                self.switch_to(lhs_bb);
                let c = self.consume(&left);
                self.emit(Inst::Mov(res, c));
                self.terminate(Term::Jump(join));

                self.switch_to(rhs_bb);
                let mark = self.f.temps.len();
                let right = self.expr(&l.right, Some(&res_ty_hint))?;
                let rty = if right.ty == res_ty_hint || right.ty.assignable_to(&res_ty_hint) {
                    res_ty_hint.clone()
                } else if right.ty.assignable_to(&left.ty) {
                    left.ty.clone()
                } else {
                    return self.type_mismatch(pos, &res_ty_hint, &right.ty);
                };
                let rc = self.consume(&right);
                self.emit(Inst::Mov(res, rc));
                self.release_temps(mark);
                self.terminate(Term::Jump(join));

                self.switch_to(join);
                Ok(self.owned_result(res, rty))
            }
            LogicalOperator::And | LogicalOperator::Or => {
                let is_and = matches!(l.operator, LogicalOperator::And);
                let left = self.expr(&l.left, hint)?;
                if left.ty != Ty::Bool {
                    return err(
                        pos,
                        "`&&` / `||` in value position need boolean operands (use `?:` or `??` for value selection)",
                    );
                }
                let res = self.vreg(MTy::I8);
                self.emit(Inst::Mov(res, left.v));
                let rhs = self.new_block();
                let join = self.new_block();
                if is_and {
                    self.terminate(Term::Br(left.v, rhs, join));
                } else {
                    self.terminate(Term::Br(left.v, join, rhs));
                }
                self.switch_to(rhs);
                let saved = self.f.narrowed.clone();
                self.apply_narrow(&l.left, is_and);
                let mark = self.f.temps.len();
                let right = self.expr(&l.right, hint)?;
                if right.ty != Ty::Bool {
                    return err(pos, "`&&` / `||` in value position need boolean operands");
                }
                self.emit(Inst::Mov(res, right.v));
                self.release_temps(mark);
                self.f.narrowed = saved;
                self.terminate(Term::Jump(join));
                self.switch_to(join);
                Ok(Val { v: res, ty: Ty::Bool, own: false })
            }
        }
    }

    fn unary(&mut self, u: &'r UnaryExpression<'a>) -> R<Val> {
        let pos = u.span.start;
        match u.operator {
            UnaryOperator::LogicalNot => {
                let v = self.expr(&u.argument, None)?;
                let t = self.truthy(&v, pos)?;
                let d = self.vreg(MTy::I8);
                self.emit(Inst::Un(d, UnOp::Not, t));
                Ok(Val { v: d, ty: Ty::Bool, own: false })
            }
            UnaryOperator::UnaryNegation | UnaryOperator::UnaryPlus | UnaryOperator::BitwiseNot => {
                let v = self.expr(&u.argument, None)?;
                if v.ty != Ty::Num {
                    return err(pos, "unary operator needs a number");
                }
                let op = match u.operator {
                    UnaryOperator::UnaryNegation => UnOp::Neg,
                    UnaryOperator::BitwiseNot => UnOp::BitNot,
                    _ => return Ok(v),
                };
                let d = self.vreg(MTy::F64);
                self.emit(Inst::Un(d, op, v.v));
                Ok(Val { v: d, ty: Ty::Num, own: false })
            }
            UnaryOperator::Void => {
                self.expr_discard(&u.argument)?;
                Ok(self.null())
            }
            UnaryOperator::Typeof => err(pos, "`typeof` is not supported (types are static)"),
            UnaryOperator::Delete => err(pos, "`delete` is not supported (objects have fixed layout)"),
        }
    }

    fn conditional(&mut self, c: &'r ConditionalExpression<'a>, hint: Option<&Ty>) -> R<Val> {
        let pos = c.span.start;
        let t_bb = self.new_block();
        let f_bb = self.new_block();
        let join = self.new_block();
        self.branch(&c.test, t_bb, f_bb)?;
        let saved = self.f.narrowed.clone();

        self.switch_to(t_bb);
        self.apply_narrow(&c.test, true);
        let mark = self.f.temps.len();
        let tv = self.expr(&c.consequent, hint)?;
        let Some(res_mty) = mty_of(&tv.ty) else { return err(pos, "conditional with void branches") };
        let res = self.vreg(res_mty);
        let tc = self.consume(&tv);
        self.emit(Inst::Mov(res, tc));
        self.release_temps(mark);
        self.terminate(Term::Jump(join));
        self.f.narrowed = saved.clone();

        self.switch_to(f_bb);
        self.apply_narrow(&c.test, false);
        let mark = self.f.temps.len();
        let fv = self.expr(&c.alternate, hint)?;
        if mty_of(&fv.ty) != Some(res_mty) {
            return err(
                pos,
                format!("branches have incompatible types `{}` and `{}`", self.ty_name(&tv.ty), self.ty_name(&fv.ty)),
            );
        }
        let fc = self.consume(&fv);
        self.emit(Inst::Mov(res, fc));
        self.release_temps(mark);
        self.terminate(Term::Jump(join));
        self.f.narrowed = saved;

        let ty = if tv.ty == fv.ty {
            tv.ty.clone()
        } else if tv.ty == Ty::Null && fv.ty.is_rc() {
            fv.ty.clone().nullable()
        } else if fv.ty == Ty::Null && tv.ty.is_rc() {
            tv.ty.clone().nullable()
        } else if fv.ty.assignable_to(&tv.ty) {
            tv.ty.clone()
        } else if tv.ty.assignable_to(&fv.ty) {
            fv.ty.clone()
        } else {
            return err(
                pos,
                format!("branches have incompatible types `{}` and `{}`", self.ty_name(&tv.ty), self.ty_name(&fv.ty)),
            );
        };
        self.switch_to(join);
        Ok(self.owned_result(res, ty))
    }

    fn template(&mut self, t: &'r TemplateLiteral<'a>) -> R<Val> {
        let mut pieces: Vec<Val> = vec![];
        for (i, q) in t.quasis.iter().enumerate() {
            let text = q.value.cooked.and_then(|c| c.as_str()).unwrap_or("").to_string();
            if !text.is_empty() {
                pieces.push(self.str_const(&text));
            }
            if let Some(e) = t.expressions.get(i) {
                let v = self.expr(e, None)?;
                let s = self.to_str(&v, e_span(e))?;
                pieces.push(s);
            }
        }
        Ok(self.concat_vals(pieces))
    }
    fn array_lit(&mut self, a: &'r ArrayExpression<'a>, hint: Option<&Ty>) -> R<Val> {
        let pos = a.span.start;
        let mut elem_ty: Option<Ty> = match hint {
            Some(Ty::Array(t)) => Some((**t).clone()),
            Some(Ty::Nullable(inner)) => match &**inner {
                Ty::Array(t) => Some((**t).clone()),
                _ => None,
            },
            _ => None,
        };

        let mut vals: Vec<Val> = vec![];
        for el in &a.elements {
            let Some(e) = el.as_expression() else {
                return err(pos, "spread / holes in array literals are not supported yet");
            };
            let v = self.expr(e, elem_ty.as_ref())?;
            if elem_ty.is_none() {
                if v.ty == Ty::Null || v.ty == Ty::Void {
                    return err(pos, "cannot infer the array element type, add a type annotation");
                }
                elem_ty = Some(v.ty.clone());
            }
            self.check_assign(&v.ty, elem_ty.as_ref().unwrap(), e_span(e))?;
            vals.push(v);
        }
        let Some(elem_ty) = elem_ty else {
            return err(pos, "cannot infer the type of an empty array literal, add a type annotation such as `const xs: number[] = []`");
        };
        let d = self.vreg(MTy::Rc);
        let kind = if elem_ty.is_rc() {
            ElemKind::Ptr
        } else if matches!(elem_ty, Ty::Bool) {
            ElemKind::Byte
        } else {
            ElemKind::Num
        };
        self.emit(Inst::ArrNew(d, kind, vals.len() as u32));
        let res = self.owned_result(d, Ty::Array(Box::new(elem_ty)));
        for v in vals {
            let c = self.consume(&v);
            self.emit(Inst::ArrPush(d, c));
        }
        Ok(res)
    }

    fn object_lit(&mut self, o: &'r ObjectExpression<'a>, hint: Option<&Ty>) -> R<Val> {
        let pos = o.span.start;
        let target: Option<ClassId> = match hint {
            Some(Ty::Class(c)) if self.classes[*c].is_record => Some(*c),
            Some(Ty::Nullable(inner)) => match &**inner {
                Ty::Class(c) if self.classes[*c].is_record => Some(*c),
                _ => None,
            },
            _ => None,
        };

        let mut props: Vec<(String, &'r Expression<'a>)> = vec![];
        for p in &o.properties {
            match p {
                ObjectPropertyKind::ObjectProperty(op) => {
                    let Some(name) = prop_key_name(&op.key) else {
                        return err(op.span.start, "computed property keys are not supported");
                    };
                    props.push((name.to_string(), &op.value));
                }
                other => {
                    return err(
                        pos,
                        format!("unsupported object literal member at {:?}", std::mem::discriminant(other)),
                    )
                }
            }
        }

        let mut lowered: Vec<(String, Val)> = vec![];
        for (name, e) in &props {
            let hint_ty = target.and_then(|c| self.classes[c].field(name).map(|(_, t)| t.clone()));
            let v = self.expr(e, hint_ty.as_ref())?;
            lowered.push((name.clone(), v));
        }
        let cid = match target {
            Some(c) => c,
            None => {
                let fields: Vec<(String, Ty)> = lowered.iter().map(|(n, v)| (n.clone(), v.ty.clone())).collect();
                for (n, t) in &fields {
                    if *t == Ty::Null || *t == Ty::Void {
                        return err(pos, format!("cannot infer the type of property `{n}`, annotate the object"));
                    }
                }
                self.record_for(fields)
            }
        };
        let (nslots, mask) = (self.classes[cid].fields.len() as u32, self.classes[cid].ptr_mask());
        let d = self.vreg(MTy::Rc);
        self.emit(Inst::Alloc(d, nslots, mask));
        let res = self.owned_result(d, Ty::Class(cid));
        let mut seen = HashSet::default();
        for (name, v) in lowered {
            let Some((idx, fty)) = self.classes[cid].field(&name) else {
                return err(pos, format!("object literal has unknown property `{name}`"));
            };
            let fty = fty.clone();
            self.check_assign(&v.ty, &fty, pos)?;
            seen.insert(name);
            let c = self.consume(&v);
            self.emit(Inst::Store(d, 16 + 8 * idx as i32, c));
        }
        for (n, t) in self.classes[cid].fields.clone() {
            if !seen.contains(&n) && !t.is_nullable() {
                return err(pos, format!("missing property `{n}` in object literal"));
            }
        }
        Ok(res)
    }

    fn arrow(&mut self, a: &'r ArrowFunctionExpression<'a>, hint: Option<&Ty>) -> R<Val> {
        if a.r#async || a.type_parameters.is_some() {
            return err(a.span.start, "async / generic arrow functions are not supported yet");
        }
        let hint_fn: Option<Rc<FnTy>> = match hint {
            Some(Ty::Func(f)) => Some(f.clone()),
            _ => None,
        };
        let mut params = vec![];
        for (i, p) in a.params.items.iter().enumerate() {
            let BindingPattern::BindingIdentifier(b) = &p.pattern else {
                return err(p.span.start, "destructuring parameters are not supported yet");
            };
            let ty = match &p.type_annotation {
                Some(t) => self.ty_from(&t.type_annotation)?,
                None => match hint_fn.as_ref().and_then(|h| h.params.get(i)) {
                    Some(t) => t.clone(),
                    None => {
                        return err(p.span.start, format!("parameter `{}` needs a type annotation", b.name.as_str()))
                    }
                },
            };
            params.push((b.name.as_str().to_string(), ty));
        }
        let ret = match &a.return_type {
            Some(r) => Some(self.ty_from(&r.type_annotation)?),
            None => hint_fn.as_ref().map(|h| h.ret.clone()).filter(|r| *r != Ty::Void),
        };
        self.arrow_count += 1;
        let name = format!("{}::arrow{}", self.f.f.name, self.arrow_count);
        let fid = self.add_slot(FnSlot {
            name,
            src: FnSrc::Arrow(a),
            this_class: None,
            params,
            ret,
            state: FnState::Declared,
            is_ctor: false,
            exported: false,
        });
        self.func_value(fid)
    }

    fn member_static(&mut self, m: &'r StaticMemberExpression<'a>) -> R<Val> {
        let name = m.property.name.as_str();
        let pos = m.span.start;
        if m.optional {
            return err(pos, "optional chaining (`?.`) is not supported yet");
        }
        if let Expression::Identifier(o) = &m.object {
            if self.lookup_var(o.name.as_str()).is_none() {
                if let Some(v) = self.namespace_const(o.name.as_str(), name) {
                    return Ok(self.num(v));
                }
            }
        }
        let obj = self.expr(&m.object, None)?;
        match &obj.ty {
            Ty::Array(_) if name == "length" => {
                let d = self.vreg(MTy::F64);
                self.emit(Inst::ArrLen(d, obj.v));
                Ok(Val { v: d, ty: Ty::Num, own: false })
            }
            Ty::Str if name == "length" => {
                let d = self.rt("rt_str_len", &[obj.v]).unwrap();
                Ok(Val { v: d, ty: Ty::Num, own: false })
            }
            Ty::Class(cid) => {
                let Some((idx, fty)) = self.classes[*cid].field(name) else {
                    return err(pos, format!("property `{name}` does not exist on `{}`", self.ty_name(&obj.ty)));
                };
                let ty = fty.clone();
                let d = self.vreg_for(&ty);
                self.emit(Inst::Load(d, obj.v, 16 + 8 * idx as i32));
                if ty.is_rc() {
                    self.emit(Inst::Retain(d, ty.is_nullable()));
                }
                Ok(self.owned_result(d, ty))
            }
            Ty::Nullable(_) => {
                err(pos, format!("cannot read `{name}`: object is possibly null (check it, or use `!`)"))
            }
            t => err(pos, format!("property `{name}` does not exist on `{}`", self.ty_name(t))),
        }
    }

    fn member_computed(&mut self, m: &'r ComputedMemberExpression<'a>) -> R<Val> {
        let pos = m.span.start;
        if m.optional {
            return err(pos, "optional chaining (`?.`) is not supported yet");
        }
        let obj = self.expr(&m.object, None)?;
        let idx = self.expr(&m.expression, Some(&Ty::Num))?;
        if idx.ty != Ty::Num {
            return err(pos, "index must be a number");
        }
        match &obj.ty {
            Ty::Array(elem) => {
                let ety = (**elem).clone();
                let d = self.vreg_for(&ety);
                self.emit(Inst::ArrGet(d, obj.v, idx.v));
                if ety.is_rc() {
                    self.emit(Inst::Retain(d, ety.is_nullable()));
                }
                Ok(self.owned_result(d, ety))
            }
            Ty::Str => Ok(self.rt_val("rt_str_char_at", &[obj.v, idx.v], Ty::Str)),
            t => err(pos, format!("`{}` is not indexable", self.ty_name(t))),
        }
    }

    fn new_expr(&mut self, n: &'r NewExpression<'a>) -> R<Val> {
        let pos = n.span.start;
        let Expression::Identifier(id) = &n.callee else {
            return err(pos, "unsupported `new` target");
        };
        let name = id.name.as_str();
        let cid = match self.type_names.get(name) {
            Some(TypeDef::Class(c)) if !self.classes[*c].is_record => *c,
            _ => return err(pos, format!("`{name}` is not a class (builtin constructors are not supported yet)")),
        };
        let ctor = self.classes[cid].ctor.expect("class has ctor slot");
        let (nslots, mask) = (self.classes[cid].fields.len() as u32, self.classes[cid].ptr_mask());
        let d = self.vreg(MTy::Rc);
        self.emit(Inst::Alloc(d, nslots, mask));
        let res = self.owned_result(d, Ty::Class(cid));
        let params = self.funcs[ctor as usize].params.clone();
        if params.len() != n.arguments.len() {
            return err(
                pos,
                format!("`{name}` constructor expects {} argument(s), got {}", params.len(), n.arguments.len()),
            );
        }
        let mut args = vec![d];
        for (a, (_, pty)) in n.arguments.iter().zip(params.iter()) {
            let e = self.arg_expr(a)?;
            let v = self.expr(e, Some(pty))?;
            self.check_assign(&v.ty, pty, e_span(e))?;
            args.push(v.v);
        }
        self.emit(Inst::Call(None, ctor, args));
        Ok(res)
    }

    pub fn call_fn(&mut self, fid: Fid, this: Option<V>, args: &'r [Argument<'a>], pos: u32) -> R<Val> {
        self.ensure_lowered(fid)?;
        let (params, ret, name) = {
            let s = &self.funcs[fid as usize];
            (s.params.clone(), s.ret.clone().unwrap_or(Ty::Void), s.name.clone())
        };
        if params.len() != args.len() {
            return err(pos, format!("`{name}` expects {} argument(s), got {}", params.len(), args.len()));
        }
        let mut avs: Vec<V> = this.into_iter().collect();
        for (a, (_, pty)) in args.iter().zip(params.iter()) {
            let e = self.arg_expr(a)?;
            let v = self.expr(e, Some(pty))?;
            self.check_assign(&v.ty, pty, e_span(e))?;
            avs.push(v.v);
        }
        self.finish_call(Some(fid), None, avs, ret)
    }

    pub fn call_value(&mut self, f: &Val, args: &'r [Argument<'a>], pos: u32) -> R<Val> {
        let Ty::Func(ft) = &f.ty else { return err(pos, "not callable") };
        let ft = ft.clone();
        if ft.params.len() != args.len() {
            return err(pos, format!("function expects {} argument(s), got {}", ft.params.len(), args.len()));
        }
        let mut avs = vec![];
        for (a, pty) in args.iter().zip(ft.params.iter()) {
            let e = self.arg_expr(a)?;
            let v = self.expr(e, Some(pty))?;
            self.check_assign(&v.ty, pty, e_span(e))?;
            avs.push(v.v);
        }
        self.finish_call(None, Some((f.v, ft.clone())), avs, ft.ret.clone())
    }

    fn finish_call(&mut self, fid: Option<Fid>, ind: Option<(V, Rc<FnTy>)>, args: Vec<V>, ret: Ty) -> R<Val> {
        let dst = mty_of(&ret).map(|m| self.vreg(m));
        match (fid, ind) {
            (Some(f), _) => self.emit(Inst::Call(dst, f, args)),
            (None, Some((fp, ft))) => {
                let ptys: Vec<MTy> = ft.params.iter().map(|t| mty_of(t).unwrap()).collect();
                self.emit(Inst::CallInd(dst, fp, args, ptys, mty_of(&ret)));
            }
            _ => unreachable!(),
        }
        match dst {
            Some(d) => Ok(self.owned_result(d, ret)),
            None => Ok(Val { v: u32::MAX, ty: Ty::Void, own: false }),
        }
    }

    fn call(&mut self, c: &'r CallExpression<'a>, hint: Option<&Ty>) -> R<Val> {
        let pos = c.span.start;
        if c.optional {
            return err(pos, "optional calls are not supported yet");
        }
        if c.type_arguments.is_some() {
            return err(pos, "explicit type arguments are not supported (no generics yet)");
        }
        match &c.callee {
            Expression::Identifier(id) => {
                let name = id.name.as_str();
                if let Some(var) = self.lookup_var(name) {
                    if let Ty::Func(_) = var.ty {
                        let fv = self.read_var(&var);
                        return self.call_value(&fv, &c.arguments, pos);
                    }
                    return err(pos, format!("`{name}` is not callable"));
                }
                if let Some(&fid) = self.func_names.get(name) {
                    return self.call_fn(fid, None, &c.arguments, pos);
                }
                self.global_call(name, &c.arguments, pos)
            }
            Expression::StaticMemberExpression(m) => {
                let mname = m.property.name.as_str();
                if let Expression::Identifier(o) = &m.object {
                    let on = o.name.as_str();
                    if self.lookup_var(on).is_none() {
                        if let Some(r) = self.namespace_call(on, mname, &c.arguments, pos, hint)? {
                            return Ok(r);
                        }
                        if let Some(TypeDef::Class(cid)) = self.type_names.get(on) {
                            let cid = *cid;
                            return match self.classes[cid].static_method(mname) {
                                Some(fid) => self.call_fn(fid, None, &c.arguments, pos),
                                None => err(pos, format!("`{on}` has no static method `{mname}`")),
                            };
                        }
                    }
                }
                let recv = self.expr(&m.object, None)?;
                match recv.ty.clone() {
                    Ty::Str => self.str_method(&recv, mname, &c.arguments, pos),
                    Ty::Num => self.num_method(&recv, mname, &c.arguments, pos),
                    Ty::Bool if mname == "toString" => Ok(self.rt_val("rt_bool_to_str", &[recv.v], Ty::Str)),
                    Ty::Array(elem) => self.array_method(&recv, &elem, mname, &c.arguments, pos),
                    Ty::Class(cid) => {
                        if let Some(fid) = self.classes[cid].method(mname) {
                            return self.call_fn(fid, Some(recv.v), &c.arguments, pos);
                        }
                        if let Some((idx, fty)) = self.classes[cid].field(mname) {
                            if let Ty::Func(_) = fty {
                                let fty = fty.clone();
                                let d = self.vreg(MTy::Ptr);
                                self.emit(Inst::Load(d, recv.v, 16 + 8 * idx as i32));
                                let fv = Val { v: d, ty: fty, own: false };
                                return self.call_value(&fv, &c.arguments, pos);
                            }
                        }
                        err(pos, format!("`{}` has no method `{mname}`", self.ty_name(&recv.ty)))
                    }
                    Ty::Nullable(_) => {
                        err(pos, format!("cannot call `{mname}`: object is possibly null (check it, or use `!`)"))
                    }
                    t => err(pos, format!("`{}` has no method `{mname}`", self.ty_name(&t))),
                }
            }
            other => {
                let f = self.expr(other, None)?;
                if !matches!(f.ty, Ty::Func(_)) {
                    return err(pos, "expression is not callable");
                }
                self.call_value(&f, &c.arguments, pos)
            }
        }
    }
}
