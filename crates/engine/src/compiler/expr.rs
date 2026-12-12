use super::scope::name_of;
use super::{fail, jsstr, CResult, Compiler, Res};
use crate::bytecode::{Op, Template};
use crate::object::ClosureKind;
use crate::string::JsStr;
use oxc_ast::ast::*;
use oxc_span::GetSpan;

pub fn static_key(k: &PropertyKey<'_>) -> Option<JsStr> {
    match k {
        PropertyKey::StaticIdentifier(i) => Some(name_of(i.name.as_str())),
        PropertyKey::StaticStringLiteral(s) => Some(jsstr(s.value)),
        PropertyKey::StaticNumericLiteral(n) => Some(JsStr::from(overture_rt::js_num_to_string(n.value))),
        PropertyKey::StaticBigIntLiteral(b) => Some(JsStr::from(b.value.to_string())),
        _ => None,
    }
}

pub fn is_anonymous_fn(e: &Expression<'_>) -> bool {
    match e {
        Expression::FunctionExpression(f) => f.id.is_none(),
        Expression::ArrowFunctionExpression(_) => true,
        Expression::ClassExpression(c) => c.id.is_none(),
        Expression::ParenthesizedExpression(p) => is_anonymous_fn(&p.expression),
        _ => false,
    }
}

fn call_position(callee: &Expression<'_>) -> u32 {
    match callee {
        Expression::StaticMemberExpression(m) => m.property.span.start,
        other => other.span().start,
    }
}

pub fn has_spread(args: &[Argument<'_>]) -> bool {
    args.iter().any(|a| matches!(a, Argument::SpreadElement(_)))
}

pub fn strip_parens<'a, 'b>(e: &'b Expression<'a>) -> &'b Expression<'a> {
    match e {
        Expression::ParenthesizedExpression(p) => strip_parens(&p.expression),
        Expression::TSAsExpression(x) => strip_parens(&x.expression),
        Expression::TSNonNullExpression(x) => strip_parens(&x.expression),
        Expression::TSSatisfiesExpression(x) => strip_parens(&x.expression),
        Expression::TSTypeAssertion(x) => strip_parens(&x.expression),
        other => other,
    }
}

pub fn binary_op(op: BinaryOperator) -> Op {
    use BinaryOperator as B;
    match op {
        B::Equality => Op::Eq,
        B::Inequality => Op::Ne,
        B::StrictEquality => Op::StrictEq,
        B::StrictInequality => Op::StrictNe,
        B::LessThan => Op::Lt,
        B::LessEqualThan => Op::Le,
        B::GreaterThan => Op::Gt,
        B::GreaterEqualThan => Op::Ge,
        B::Addition => Op::Add,
        B::Subtraction => Op::Sub,
        B::Multiplication => Op::Mul,
        B::Division => Op::Div,
        B::Remainder => Op::Mod,
        B::Exponential => Op::Exp,
        B::ShiftLeft => Op::Shl,
        B::ShiftRight => Op::Shr,
        B::ShiftRightZeroFill => Op::UShr,
        B::BitwiseOR => Op::BitOr,
        B::BitwiseXOR => Op::BitXor,
        B::BitwiseAnd => Op::BitAnd,
        B::In => Op::In,
        B::Instanceof => Op::InstanceOf,
    }
}

pub fn compound_op(op: AssignmentOperator) -> Op {
    use AssignmentOperator as A;
    match op {
        A::Addition => Op::Add,
        A::Subtraction => Op::Sub,
        A::Multiplication => Op::Mul,
        A::Division => Op::Div,
        A::Remainder => Op::Mod,
        A::Exponential => Op::Exp,
        A::ShiftLeft => Op::Shl,
        A::ShiftRight => Op::Shr,
        A::ShiftRightZeroFill => Op::UShr,
        A::BitwiseOR => Op::BitOr,
        A::BitwiseXOR => Op::BitXor,
        A::BitwiseAnd => Op::BitAnd,
        _ => Op::Nop,
    }
}

fn private_name(id: &PrivateIdentifier<'_>) -> JsStr {
    JsStr::from(format!("#{}", id.name.as_str()))
}

fn cooked_or_empty(q: &TemplateElement<'_>) -> JsStr {
    q.value.cooked.map(jsstr).unwrap_or_else(JsStr::empty)
}

impl<'s> Compiler<'s> {
    pub fn expr(&mut self, e: &Expression<'_>) -> CResult<()> {
        let mut sites = Vec::new();
        self.expr_chain(e, &mut sites)
    }

    pub fn test_jump(&mut self, e: &Expression<'_>, when: bool) -> CResult<Vec<usize>> {
        match e {
            Expression::ParenthesizedExpression(p) => self.test_jump(&p.expression, when),
            Expression::UnaryExpression(u) if u.operator == UnaryOperator::LogicalNot => self.test_jump(&u.argument, !when),
            Expression::LogicalExpression(l) if l.operator != LogicalOperator::Coalesce => {
                let and = l.operator == LogicalOperator::And;
                if and != when {
                    let mut j = self.test_jump(&l.left, when)?;
                    j.extend(self.test_jump(&l.right, when)?);
                    Ok(j)
                } else {
                    let skip = self.test_jump(&l.left, !when)?;
                    let j = self.test_jump(&l.right, when)?;
                    for s in skip {
                        self.patch(s);
                    }
                    Ok(j)
                }
            }
            _ => {
                self.expr(e)?;
                Ok(vec![self.emit(if when { Op::JumpIfTrue(0) } else { Op::JumpIfFalse(0) })])
            }
        }
    }

    pub fn patch_all(&mut self, js: Vec<usize>) {
        for j in js {
            self.patch(j);
        }
    }

    pub fn named_expr(&mut self, e: &Expression<'_>, name: Option<&JsStr>) -> CResult<()> {
        match (e, name) {
            (Expression::FunctionExpression(f), Some(n)) if f.id.is_none() => self.function_closure(f, Some(n.clone())),
            (Expression::ArrowFunctionExpression(a), Some(n)) => self.arrow_closure(a, Some(n.clone())),
            (Expression::ClassExpression(c), Some(n)) if c.id.is_none() => self.class_expr(c, Some(n.clone())),
            (Expression::ParenthesizedExpression(p), Some(_)) => self.named_expr(&p.expression, name),
            _ => self.expr(e),
        }
    }

    pub fn expr_chain(&mut self, e: &Expression<'_>, sites: &mut Vec<usize>) -> CResult<()> {
        match e {
            Expression::BooleanLiteral(b) => {
                self.emit(if b.value { Op::True } else { Op::False });
            }
            Expression::NullLiteral(_) => {
                self.emit(Op::Null);
            }
            Expression::NumericLiteral(n) => {
                self.emit(Op::Num(n.value));
            }
            Expression::StringLiteral(s) => {
                let i = self.str_idx(&jsstr(s.value));
                self.emit(Op::Str(i));
            }
            Expression::BigIntLiteral(b) => {
                let text = b
                    .raw
                    .as_ref()
                    .map_or_else(|| b.value.to_string(), |r| r.as_str().trim_end_matches('n').to_string());
                let i = self.str_idx(&JsStr::from(text));
                self.emit(Op::BigInt(i));
            }
            Expression::RegExpLiteral(r) => {
                let pattern = self.str_idx(&JsStr::from(r.regex.pattern.text.as_str()));
                let flags = self.str_idx(&JsStr::from(r.regex.flags.to_string()));
                self.emit(Op::RegExp(pattern, flags));
            }
            Expression::TemplateLiteral(t) => self.template_literal(t)?,
            Expression::Identifier(id) => {
                let name = name_of(id.name.as_str());
                if id.name.as_str() == "undefined" && matches!(self.resolve(&name), Res::Global) {
                    self.emit(Op::Undefined);
                } else {
                    self.load_name(&name);
                }
            }
            Expression::ThisExpression(_) => self.load_this(),
            Expression::Super(_) => return fail("SyntaxError: 'super' keyword unexpected here"),
            Expression::ArrayExpression(a) => {
                self.emit(Op::NewArray);
                for el in a.elements.iter() {
                    match el {
                        ArrayExpressionElement::SpreadElement(s) => {
                            self.expr(&s.argument)?;
                            self.emit(Op::ArraySpread);
                        }
                        ArrayExpressionElement::Elision(_) => {
                            self.emit(Op::ArrayHole);
                        }
                        other => {
                            self.expr(other.to_expression())?;
                            self.emit(Op::ArrayPush);
                        }
                    }
                }
            }
            Expression::ObjectExpression(o) => self.object_literal(o)?,
            Expression::FunctionExpression(f) => self.function_closure(f, None)?,
            Expression::ArrowFunctionExpression(a) => self.arrow_closure(a, None)?,
            Expression::ClassExpression(c) => self.class_expr(c, None)?,
            Expression::ParenthesizedExpression(p) => self.expr_chain(&p.expression, sites)?,
            Expression::SequenceExpression(s) => {
                let n = s.expressions.len();
                for (i, x) in s.expressions.iter().enumerate() {
                    self.expr(x)?;
                    if i + 1 < n {
                        self.emit(Op::Pop);
                    }
                }
            }
            Expression::UnaryExpression(u) => self.unary(u)?,
            Expression::UpdateExpression(u) => self.update(u)?,
            Expression::BinaryExpression(b) if b.operator == BinaryOperator::In && matches!(&b.left, Expression::StringLiteral(s) if !crate::poly_ic::numeric_key(&crate::property::PropKey::from_jsstr(jsstr(s.value)))) => {
                let Expression::StringLiteral(s) = &b.left else { unreachable!() };
                let i = self.str_idx(&jsstr(s.value));
                self.expr(&b.right)?;
                self.emit(Op::HasProp(i));
            }
            Expression::BinaryExpression(b) => {
                let swap = matches!(b.operator, BinaryOperator::StrictEquality | BinaryOperator::StrictInequality)
                    && matches!(b.left, Expression::StringLiteral(_))
                    && !matches!(b.right, Expression::StringLiteral(_));
                if swap {
                    self.expr(&b.right)?;
                    self.expr(&b.left)?;
                } else {
                    self.expr(&b.left)?;
                    self.expr(&b.right)?;
                }
                self.emit(binary_op(b.operator));
            }
            Expression::PrivateInExpression(p) => {
                self.load_name(&private_name_ident(&p.left));
                self.expr(&p.right)?;
                self.emit(Op::HasPrivate);
            }
            Expression::LogicalExpression(l) => {
                self.expr(&l.left)?;
                let j = match l.operator {
                    LogicalOperator::And => self.emit(Op::JumpIfFalseKeep(0)),
                    LogicalOperator::Or => self.emit(Op::JumpIfTrueKeep(0)),
                    LogicalOperator::Coalesce => self.emit(Op::JumpIfNotNullishKeep(0)),
                };
                self.expr(&l.right)?;
                self.patch(j);
            }
            Expression::ConditionalExpression(c) => {
                let jf = self.test_jump(&c.test, false)?;
                self.expr(&c.consequent)?;
                let je = self.emit(Op::Jump(0));
                self.patch_all(jf);
                self.expr(&c.alternate)?;
                self.patch(je);
            }
            Expression::AssignmentExpression(a) => self.assignment(a)?,
            Expression::CallExpression(c) => self.call(c, sites)?,
            Expression::NewExpression(n) => {
                self.expr(&n.callee)?;
                if has_spread(&n.arguments) {
                    self.spread_args(&n.arguments)?;
                    self.mark(n.span.start);
                    self.emit(Op::NewSpread);
                } else {
                    for a in n.arguments.iter() {
                        self.expr(a.to_expression())?;
                    }
                    self.mark(n.span.start);
                    self.emit(Op::New(n.arguments.len() as u32));
                }
            }
            Expression::ChainExpression(c) => {
                let mut inner = Vec::new();
                match &c.expression {
                    ChainElement::CallExpression(call) => self.call(call, &mut inner)?,
                    ChainElement::TSNonNullExpression(n) => self.expr_chain(&n.expression, &mut inner)?,
                    other => self.member_get(other.to_member_expression(), &mut inner)?,
                }
                for s in inner {
                    self.patch(s);
                }
            }
            Expression::StaticMemberExpression(m) => self.static_member(m, sites)?,
            Expression::ComputedMemberExpression(m) => self.computed_member(m, sites)?,
            Expression::PrivateFieldExpression(m) => self.private_member(m, sites)?,
            Expression::TaggedTemplateExpression(t) => self.tagged_template(t)?,
            Expression::NewTarget(_) => self.load_special("%newtarget"),
            Expression::AwaitExpression(a) => {
                self.expr(&a.argument)?;
                self.emit(Op::Await);
            }
            Expression::YieldExpression(y) => {
                match &y.argument {
                    Some(a) => self.expr(a)?,
                    None => {
                        self.emit(Op::Undefined);
                    }
                }
                if y.delegate {
                    self.emit(Op::YieldDelegate);
                } else {
                    if self.f().kind == ClosureKind::AsyncGenerator {
                        self.emit(Op::Await);
                    }
                    self.emit(Op::Yield);
                }
            }
            Expression::ImportExpression(i) => {
                self.expr(&i.source)?;
                match &i.options {
                    Some(o) => self.expr(o)?,
                    None => {
                        self.emit(Op::Undefined);
                    }
                }
                let op = match i.phase {
                    Some(ImportPhase::Defer) => Op::DynamicImportDefer,
                    Some(ImportPhase::Source) => Op::DynamicImportSource,
                    None => Op::DynamicImport,
                };
                self.emit(op);
            }
            Expression::ImportMeta(_) => {
                self.emit(Op::ImportMeta);
            }
            Expression::TSAsExpression(x) => self.expr_chain(&x.expression, sites)?,
            Expression::TSSatisfiesExpression(x) => self.expr_chain(&x.expression, sites)?,
            Expression::TSTypeAssertion(x) => self.expr_chain(&x.expression, sites)?,
            Expression::TSNonNullExpression(x) => self.expr_chain(&x.expression, sites)?,
            Expression::TSInstantiationExpression(x) => self.expr_chain(&x.expression, sites)?,
            _ => return fail("SyntaxError: unsupported expression"),
        }
        Ok(())
    }

    pub fn load_this(&mut self) {
        match self.resolve(&JsStr::from("%this")) {
            Res::Local { hops, slot, .. } => {
                self.emit(Op::GetVar(hops, slot));
            }
            Res::Dynamic => {
                let i = self.name_idx("%this");
                self.emit(Op::GetName(i));
            }
            _ => {
                self.emit(Op::LoadThis);
            }
        }
    }

    pub fn load_special(&mut self, name: &str) {
        match self.resolve(&JsStr::from(name)) {
            Res::Local { hops, slot, .. } => {
                self.emit(Op::GetVar(hops, slot));
            }
            Res::Dynamic => {
                let i = self.name_idx(name);
                self.emit(Op::GetName(i));
            }
            _ => {
                self.emit(Op::Undefined);
            }
        }
    }

    fn template_literal(&mut self, t: &TemplateLiteral<'_>) -> CResult<()> {
        let first = cooked_or_empty(&t.quasis[0]);
        let mut pieces = 0u32;
        if !first.is_empty() || t.expressions.is_empty() {
            let i = self.str_idx(&first);
            self.emit(Op::Str(i));
            pieces += 1;
        }
        for (n, e) in t.expressions.iter().enumerate() {
            self.expr(e)?;
            self.emit(Op::ToStr);
            pieces += 1;
            let q = cooked_or_empty(&t.quasis[n + 1]);
            if !q.is_empty() {
                let i = self.str_idx(&q);
                self.emit(Op::Str(i));
                pieces += 1;
            }
        }
        if !t.expressions.is_empty() {
            self.emit(Op::Concat(pieces));
        }
        Ok(())
    }

    fn tagged_template(&mut self, t: &TaggedTemplateExpression<'_>) -> CResult<()> {
        self.callee_and_this(&t.tag, &mut Vec::new())?;
        let cooked = t.quasi.quasis.iter().map(|q| q.value.cooked.map(jsstr)).collect();
        let raw = t.quasi.quasis.iter().map(|q| JsStr::from(q.value.raw.as_str())).collect();
        let f = self.f();
        f.templates.push(Template { cooked, raw });
        let idx = (f.templates.len() - 1) as u32;
        self.emit(Op::TemplateObject(idx));
        for e in t.quasi.expressions.iter() {
            self.expr(e)?;
        }
        self.emit(Op::Call(1 + t.quasi.expressions.len() as u32));
        Ok(())
    }

    fn object_literal(&mut self, o: &ObjectExpression<'_>) -> CResult<()> {
        self.emit(Op::NewObject);
        for p in o.properties.iter() {
            match p {
                ObjectPropertyKind::ObjectProperty(op) => match static_key(&op.key) {
                    Some(k) => {
                        let literal_key = !matches!(op.key, PropertyKey::StaticNumericLiteral(_));
                        if !op.shorthand && literal_key && k.to_rust() == "__proto__" {
                            self.expr(&op.value)?;
                            self.emit(Op::InitProto);
                        } else {
                            self.named_expr(&op.value, Some(&k))?;
                            let i = self.str_idx(&k);
                            self.emit(Op::InitProp(i));
                        }
                    }
                    None => {
                        self.expr(op.key.to_expression())?;
                        self.emit(Op::ToPropertyKey);
                        self.expr(&op.value)?;
                        if is_anonymous_fn(&op.value) {
                            self.emit(Op::SetFunctionNameElem);
                        }
                        self.emit(Op::InitElem);
                    }
                },
                ObjectPropertyKind::MethodProperty(m) => self.object_method(m)?,
                ObjectPropertyKind::SpreadProperty(s) => {
                    self.expr(&s.argument)?;
                    self.emit(Op::ObjectSpread);
                }
            }
        }
        Ok(())
    }

    fn object_method(&mut self, m: &ObjectMethodProperty<'_>) -> CResult<()> {
        let key = static_key(&m.key);
        if key.is_none() {
            self.expr(m.key.to_expression())?;
            self.emit(Op::ToPropertyKey);
        }
        let prefix = match m.kind {
            ObjectMethodKind::Get => "get ",
            ObjectMethodKind::Set => "set ",
            ObjectMethodKind::Method => "",
        };
        let name = key.as_ref().map(|k| JsStr::from(format!("{prefix}{k}")));
        self.method_closure(&m.value, name, (m.span.start, m.span.end))?;
        match &key {
            Some(k) => {
                self.emit(Op::SetHome(1));
                let i = self.str_idx(k);
                self.emit(match m.kind {
                    ObjectMethodKind::Get => Op::InitGetter(i),
                    ObjectMethodKind::Set => Op::InitSetter(i),
                    ObjectMethodKind::Method => Op::InitProp(i),
                });
            }
            None => {
                self.emit(Op::SetHome(2));
                self.emit(Op::SetFunctionNameElem);
                self.emit(match m.kind {
                    ObjectMethodKind::Get => Op::InitGetterElem,
                    ObjectMethodKind::Set => Op::InitSetterElem,
                    ObjectMethodKind::Method => Op::InitElem,
                });
            }
        }
        Ok(())
    }

    fn unary(&mut self, u: &UnaryExpression<'_>) -> CResult<()> {
        match u.operator {
            UnaryOperator::Typeof => {
                match strip_parens(&u.argument) {
                    Expression::Identifier(id) => self.typeof_name(&name_of(id.name.as_str())),
                    other => self.expr(other)?,
                }
                self.emit(Op::Typeof);
            }
            UnaryOperator::Void => {
                self.expr(&u.argument)?;
                self.emit(Op::Pop);
                self.emit(Op::Undefined);
            }
            UnaryOperator::Delete => self.delete(&u.argument)?,
            UnaryOperator::LogicalNot => {
                self.expr(&u.argument)?;
                self.emit(Op::Not);
            }
            UnaryOperator::UnaryNegation => {
                self.expr(&u.argument)?;
                self.emit(Op::Neg);
            }
            UnaryOperator::UnaryPlus => {
                self.expr(&u.argument)?;
                self.emit(Op::Plus);
            }
            UnaryOperator::BitwiseNot => {
                self.expr(&u.argument)?;
                self.emit(Op::BitNot);
            }
        }
        Ok(())
    }

    fn delete(&mut self, arg: &Expression<'_>) -> CResult<()> {
        match strip_parens(arg) {
            Expression::StaticMemberExpression(m) => {
                if matches!(m.object, Expression::Super(_)) {
                    self.emit(Op::ThrowSuperReference);
                    return Ok(());
                }
                self.expr(&m.object)?;
                let i = self.str_idx(&name_of(m.property.name.as_str()));
                self.emit(Op::DeleteProp(i));
            }
            Expression::ComputedMemberExpression(m) => {
                if matches!(m.object, Expression::Super(_)) {
                    self.emit(Op::ThrowSuperReference);
                    return Ok(());
                }
                self.expr(&m.object)?;
                self.expr(&m.expression)?;
                self.emit(Op::DeleteElem);
            }
            Expression::Identifier(id) => {
                let name = name_of(id.name.as_str());
                match self.resolve(&name) {
                    Res::Local { .. } => {
                        self.emit(Op::False);
                    }
                    _ => {
                        let i = self.str_idx(&name);
                        self.emit(Op::DeleteName(i));
                    }
                }
            }
            Expression::ChainExpression(c) => {
                let mut sites = Vec::new();
                match &c.expression {
                    ChainElement::StaticMemberExpression(m) => {
                        self.expr_chain(&m.object, &mut sites)?;
                        if m.optional {
                            self.opt_jump(&mut sites);
                        }
                        let i = self.str_idx(&name_of(m.property.name.as_str()));
                        self.emit(Op::DeleteProp(i));
                    }
                    ChainElement::ComputedMemberExpression(m) => {
                        self.expr_chain(&m.object, &mut sites)?;
                        if m.optional {
                            self.opt_jump(&mut sites);
                        }
                        self.expr(&m.expression)?;
                        self.emit(Op::DeleteElem);
                    }
                    _ => {
                        self.expr(arg)?;
                        self.emit(Op::Pop);
                        self.emit(Op::True);
                    }
                }
                if !sites.is_empty() {
                    let j = self.emit(Op::Jump(0));
                    for s in sites {
                        self.patch(s);
                    }
                    self.emit(Op::Pop);
                    self.emit(Op::True);
                    self.patch(j);
                }
            }
            other => {
                self.expr(other)?;
                self.emit(Op::Pop);
                self.emit(Op::True);
            }
        }
        Ok(())
    }

    fn update(&mut self, u: &UpdateExpression<'_>) -> CResult<()> {
        let op = if u.operator == UpdateOperator::Increment { Op::Inc } else { Op::Dec };
        match &u.argument {
            SimpleAssignmentTarget::StaticMemberExpression(m) if matches!(m.object, Expression::Super(_)) => {
                let i = self.str_idx(&name_of(m.property.name.as_str()));
                self.load_this();
                self.load_super_base();
                self.emit(Op::Dup2);
                self.emit(Op::GetSuperProp(i));
                self.emit(Op::ToNumeric);
                if u.prefix {
                    self.emit(op);
                } else {
                    self.emit(Op::Dup);
                    self.emit(Op::Bury(3));
                    self.emit(op);
                }
                self.emit(Op::SetSuperProp(i));
                if !u.prefix {
                    self.emit(Op::Pop);
                }
            }
            SimpleAssignmentTarget::ComputedMemberExpression(m) if matches!(m.object, Expression::Super(_)) => {
                self.super_key(&m.expression)?;
                self.emit(Op::ToPropertyKeyOf);
                self.pick_super_ref();
                self.emit(Op::GetSuperElem);
                self.emit(Op::ToNumeric);
                if u.prefix {
                    self.emit(op);
                } else {
                    self.emit(Op::Dup);
                    self.emit(Op::Bury(4));
                    self.emit(op);
                }
                self.emit(Op::SetSuperElem);
                if !u.prefix {
                    self.emit(Op::Pop);
                }
            }
            SimpleAssignmentTarget::AssignmentTargetIdentifier(id) => {
                let name = name_of(id.name.as_str());
                if matches!(self.resolve(&name), Res::Dynamic) {
                    let i = self.str_idx(&name);
                    self.emit(Op::ResolveName(i));
                    self.emit(Op::Dup);
                    self.emit(Op::GetNameRef(i));
                    self.emit(Op::ToNumeric);
                    if u.prefix {
                        self.emit(op);
                        self.emit(Op::SetNameRef(i, false));
                    } else {
                        self.emit(Op::Dup);
                        self.emit(op);
                        self.emit(Op::SetNameRef(i, true));
                    }
                    return Ok(());
                }
                self.load_name(&name);
                self.emit(Op::ToNumeric);
                if u.prefix {
                    self.emit(op);
                    self.emit(Op::Dup);
                } else {
                    self.emit(Op::Dup);
                    self.emit(op);
                }
                self.store_name(&name, false);
            }
            SimpleAssignmentTarget::StaticMemberExpression(m) => {
                let i = self.str_idx(&name_of(m.property.name.as_str()));
                self.expr(&m.object)?;
                self.emit(Op::Dup);
                self.emit(Op::GetProp(i));
                self.emit(Op::ToNumeric);
                if u.prefix {
                    self.emit(op);
                } else {
                    self.emit(Op::Dup);
                    self.emit(Op::Rot3);
                    self.emit(op);
                }
                self.emit(Op::SetProp(i));
                if !u.prefix {
                    self.emit(Op::Pop);
                }
            }
            SimpleAssignmentTarget::ComputedMemberExpression(m) => {
                self.expr(&m.object)?;
                self.expr(&m.expression)?;
                self.emit(Op::ToPropertyKeyOf);
                self.emit(Op::Dup2);
                self.emit(Op::GetElem);
                self.emit(Op::ToNumeric);
                if u.prefix {
                    self.emit(op);
                } else {
                    self.emit(Op::Dup);
                    self.emit(Op::Rot4);
                    self.emit(op);
                }
                self.emit(Op::SetElem);
                if !u.prefix {
                    self.emit(Op::Pop);
                }
            }
            SimpleAssignmentTarget::PrivateFieldExpression(m) => {
                self.expr(&m.object)?;
                self.load_name(&private_name_ident(&m.field));
                self.emit(Op::Dup2);
                self.emit(Op::GetPrivate);
                self.emit(Op::ToNumeric);
                if u.prefix {
                    self.emit(op);
                } else {
                    self.emit(Op::Dup);
                    self.emit(Op::Rot4);
                    self.emit(op);
                }
                self.emit(Op::SetPrivate);
                if !u.prefix {
                    self.emit(Op::Pop);
                }
            }
            _ => return fail("SyntaxError: Invalid left-hand side expression in update operation"),
        }
        Ok(())
    }

    fn assignment(&mut self, a: &AssignmentExpression<'_>) -> CResult<()> {
        use AssignmentOperator as A;
        if a.operator == A::Assign {
            return self.plain_assign(a);
        }
        if matches!(a.operator, A::LogicalOr | A::LogicalAnd | A::LogicalNullish) {
            return self.logical_assign(a);
        }
        let op = compound_op(a.operator);
        match &a.left {
            AssignmentTarget::AssignmentTargetIdentifier(id) => {
                let name = name_of(id.name.as_str());
                if matches!(self.resolve(&name), Res::Dynamic) {
                    let i = self.str_idx(&name);
                    self.emit(Op::ResolveName(i));
                    self.emit(Op::Dup);
                    self.emit(Op::GetNameRef(i));
                    self.expr(&a.right)?;
                    self.emit(op);
                    self.emit(Op::SetNameRef(i, false));
                    return Ok(());
                }
                self.load_name(&name);
                self.expr(&a.right)?;
                self.emit(op);
                self.emit(Op::Dup);
                self.store_name(&name, false);
            }
            AssignmentTarget::StaticMemberExpression(m) => {
                let i = self.str_idx(&name_of(m.property.name.as_str()));
                if matches!(m.object, Expression::Super(_)) {
                    self.load_this();
                    self.load_super_base();
                    self.emit(Op::Dup2);
                    self.emit(Op::GetSuperProp(i));
                    self.expr(&a.right)?;
                    self.emit(op);
                    self.emit(Op::SetSuperProp(i));
                    return Ok(());
                }
                self.expr(&m.object)?;
                self.emit(Op::Dup);
                self.emit(Op::GetProp(i));
                self.expr(&a.right)?;
                self.emit(op);
                self.emit(Op::SetProp(i));
            }
            AssignmentTarget::ComputedMemberExpression(m) => {
                if matches!(m.object, Expression::Super(_)) {
                    self.super_key(&m.expression)?;
                    self.emit(Op::ToPropertyKeyOf);
                    self.pick_super_ref();
                    self.emit(Op::GetSuperElem);
                    self.expr(&a.right)?;
                    self.emit(op);
                    self.emit(Op::SetSuperElem);
                    return Ok(());
                }
                self.expr(&m.object)?;
                self.expr(&m.expression)?;
                self.emit(Op::ToPropertyKeyOf);
                self.emit(Op::Dup2);
                self.emit(Op::GetElem);
                self.expr(&a.right)?;
                self.emit(op);
                self.emit(Op::SetElem);
            }
            AssignmentTarget::PrivateFieldExpression(m) => {
                self.expr(&m.object)?;
                self.load_name(&private_name_ident(&m.field));
                self.emit(Op::Dup2);
                self.emit(Op::GetPrivate);
                self.expr(&a.right)?;
                self.emit(op);
                self.emit(Op::SetPrivate);
            }
            _ => return fail("SyntaxError: Invalid left-hand side in assignment"),
        }
        Ok(())
    }

    fn logical_assign(&mut self, a: &AssignmentExpression<'_>) -> CResult<()> {
        let kind = a.operator;
        let jump = |c: &mut Self| match kind {
            AssignmentOperator::LogicalOr => c.emit(Op::JumpIfTrueKeep(0)),
            AssignmentOperator::LogicalAnd => c.emit(Op::JumpIfFalseKeep(0)),
            _ => c.emit(Op::JumpIfNotNullishKeep(0)),
        };
        match &a.left {
            AssignmentTarget::AssignmentTargetIdentifier(id) => {
                let name = name_of(id.name.as_str());
                if matches!(self.resolve(&name), Res::Dynamic) {
                    let i = self.str_idx(&name);
                    self.emit(Op::ResolveName(i));
                    self.emit(Op::Dup);
                    self.emit(Op::GetNameRef(i));
                    let j = jump(self);
                    self.named_expr(&a.right, fn_hint(a, id, &name))?;
                    self.emit(Op::SetNameRef(i, false));
                    let end = self.emit(Op::Jump(0));
                    self.patch(j);
                    self.emit(Op::Swap);
                    self.emit(Op::Pop);
                    self.patch(end);
                    return Ok(());
                }
                self.load_name(&name);
                let j = jump(self);
                self.named_expr(&a.right, fn_hint(a, id, &name))?;
                self.emit(Op::Dup);
                self.store_name(&name, false);
                self.patch(j);
            }
            AssignmentTarget::StaticMemberExpression(m) => {
                let i = self.str_idx(&name_of(m.property.name.as_str()));
                if matches!(m.object, Expression::Super(_)) {
                    self.load_this();
                    self.load_super_base();
                    self.emit(Op::Dup2);
                    self.emit(Op::GetSuperProp(i));
                    let j = jump(self);
                    self.expr(&a.right)?;
                    self.emit(Op::SetSuperProp(i));
                    let end = self.emit(Op::Jump(0));
                    self.patch(j);
                    self.emit(Op::Rot3);
                    self.emit(Op::Pop);
                    self.emit(Op::Pop);
                    self.patch(end);
                    return Ok(());
                }
                self.expr(&m.object)?;
                self.emit(Op::Dup);
                self.emit(Op::GetProp(i));
                let j = jump(self);
                self.expr(&a.right)?;
                self.emit(Op::SetProp(i));
                let end = self.emit(Op::Jump(0));
                self.patch(j);
                self.emit(Op::Swap);
                self.emit(Op::Pop);
                self.patch(end);
            }
            AssignmentTarget::ComputedMemberExpression(m) => {
                if matches!(m.object, Expression::Super(_)) {
                    self.super_key(&m.expression)?;
                    self.emit(Op::ToPropertyKeyOf);
                    self.pick_super_ref();
                    self.emit(Op::GetSuperElem);
                    let j = jump(self);
                    self.expr(&a.right)?;
                    self.emit(Op::SetSuperElem);
                    let end = self.emit(Op::Jump(0));
                    self.patch(j);
                    self.emit(Op::Bury(3));
                    self.emit(Op::Pop);
                    self.emit(Op::Pop);
                    self.emit(Op::Pop);
                    self.patch(end);
                    return Ok(());
                }
                self.expr(&m.object)?;
                self.expr(&m.expression)?;
                self.emit(Op::ToPropertyKeyOf);
                self.emit(Op::Dup2);
                self.emit(Op::GetElem);
                let j = jump(self);
                self.expr(&a.right)?;
                self.emit(Op::SetElem);
                let end = self.emit(Op::Jump(0));
                self.patch(j);
                self.emit(Op::Rot3);
                self.emit(Op::Pop);
                self.emit(Op::Pop);
                self.patch(end);
            }
            AssignmentTarget::PrivateFieldExpression(m) => {
                self.expr(&m.object)?;
                self.load_name(&private_name_ident(&m.field));
                self.emit(Op::Dup2);
                self.emit(Op::GetPrivate);
                let j = jump(self);
                self.expr(&a.right)?;
                self.emit(Op::SetPrivate);
                let end = self.emit(Op::Jump(0));
                self.patch(j);
                self.emit(Op::Rot3);
                self.emit(Op::Pop);
                self.emit(Op::Pop);
                self.patch(end);
            }
            _ => return fail("SyntaxError: Invalid left-hand side in assignment"),
        }
        Ok(())
    }

    fn plain_assign(&mut self, a: &AssignmentExpression<'_>) -> CResult<()> {
        match &a.left {
            AssignmentTarget::AssignmentTargetIdentifier(id) => {
                let name = name_of(id.name.as_str());
                if matches!(self.resolve(&name), Res::Dynamic) {
                    let i = self.str_idx(&name);
                    self.emit(Op::ResolveName(i));
                    self.named_expr(&a.right, fn_hint(a, id, &name))?;
                    self.emit(Op::SetNameRef(i, false));
                    return Ok(());
                }
                let global_ref = self.f().strict
                    && matches!(self.resolve(&name), Res::Global)
                    && !matches!(
                        a.right,
                        Expression::NumericLiteral(_)
                            | Expression::StringLiteral(_)
                            | Expression::BooleanLiteral(_)
                            | Expression::NullLiteral(_)
                            | Expression::Identifier(_)
                    );
                if global_ref {
                    let i = self.str_idx(&name);
                    self.emit(Op::ResolveName(i));
                    self.named_expr(&a.right, fn_hint(a, id, &name))?;
                    self.emit(Op::SetNameRef(i, false));
                    return Ok(());
                }
                self.named_expr(&a.right, fn_hint(a, id, &name))?;
                self.emit(Op::Dup);
                self.store_name(&name, false);
            }
            AssignmentTarget::StaticMemberExpression(m) => {
                let i = self.str_idx(&name_of(m.property.name.as_str()));
                if matches!(m.object, Expression::Super(_)) {
                    self.load_this();
                    self.load_super_base();
                    self.expr(&a.right)?;
                    self.emit(Op::SetSuperProp(i));
                    return Ok(());
                }
                self.expr(&m.object)?;
                self.expr(&a.right)?;
                self.emit(Op::SetProp(i));
            }
            AssignmentTarget::ComputedMemberExpression(m) => {
                if matches!(m.object, Expression::Super(_)) {
                    self.super_key(&m.expression)?;
                    self.expr(&a.right)?;
                    self.emit(Op::SetSuperElem);
                    return Ok(());
                }
                self.expr(&m.object)?;
                self.expr(&m.expression)?;
                self.expr(&a.right)?;
                self.emit(Op::SetElem);
            }
            AssignmentTarget::PrivateFieldExpression(m) => {
                self.expr(&m.object)?;
                self.load_name(&private_name_ident(&m.field));
                self.expr(&a.right)?;
                self.emit(Op::SetPrivate);
            }
            AssignmentTarget::ArrayAssignmentTarget(_) | AssignmentTarget::ObjectAssignmentTarget(_) => {
                self.expr(&a.right)?;
                self.emit(Op::Dup);
                self.assign_pattern(&a.left)?;
            }
            _ => return fail("SyntaxError: Invalid left-hand side in assignment"),
        }
        Ok(())
    }

    fn static_member(&mut self, m: &StaticMemberExpression<'_>, sites: &mut Vec<usize>) -> CResult<()> {
        let i = self.str_idx(&name_of(m.property.name.as_str()));
        if matches!(m.object, Expression::Super(_)) {
            self.load_this();
            self.load_super_base();
            self.emit(Op::GetSuperProp(i));
            return Ok(());
        }
        self.expr_chain(&m.object, sites)?;
        if m.optional {
            self.opt_jump(sites);
        }
        self.mark(m.property.span.start);
        self.emit(Op::GetProp(i));
        Ok(())
    }

    fn computed_member(&mut self, m: &ComputedMemberExpression<'_>, sites: &mut Vec<usize>) -> CResult<()> {
        if matches!(m.object, Expression::Super(_)) {
            self.super_key(&m.expression)?;
            self.emit(Op::GetSuperElem);
            return Ok(());
        }
        self.expr_chain(&m.object, sites)?;
        if m.optional {
            self.opt_jump(sites);
        }
        self.expr(&m.expression)?;
        self.emit(Op::GetElem);
        Ok(())
    }

    fn private_member(&mut self, m: &PrivateFieldExpression<'_>, sites: &mut Vec<usize>) -> CResult<()> {
        self.expr_chain(&m.object, sites)?;
        if m.optional {
            self.opt_jump(sites);
        }
        self.load_name(&private_name_ident(&m.field));
        self.emit(Op::GetPrivate);
        Ok(())
    }

    pub fn member_get(&mut self, m: &MemberExpression<'_>, sites: &mut Vec<usize>) -> CResult<()> {
        match m {
            MemberExpression::StaticMemberExpression(x) => self.static_member(x, sites),
            MemberExpression::ComputedMemberExpression(x) => self.computed_member(x, sites),
            MemberExpression::PrivateFieldExpression(x) => self.private_member(x, sites),
        }
    }

    pub(super) fn load_super_base(&mut self) {
        self.load_special("%home");
        self.emit(Op::SuperBase);
    }

    pub(super) fn super_key(&mut self, key: &Expression<'_>) -> CResult<()> {
        self.load_this();
        self.expr(key)?;
        self.load_super_base();
        self.emit(Op::Swap);
        Ok(())
    }

    fn pick_super_ref(&mut self) {
        self.emit(Op::Pick(2));
        self.emit(Op::Pick(2));
        self.emit(Op::Pick(2));
    }

    fn callee_static(&mut self, m: &StaticMemberExpression<'_>, sites: &mut Vec<usize>) -> CResult<()> {
        let i = self.str_idx(&name_of(m.property.name.as_str()));
        if matches!(m.object, Expression::Super(_)) {
            self.load_this();
            self.emit(Op::Dup);
            self.load_super_base();
            self.emit(Op::GetSuperProp(i));
            self.emit(Op::Swap);
            return Ok(());
        }
        self.expr_chain(&m.object, sites)?;
        if m.optional {
            self.opt_jump(sites);
        }
        self.mark(m.property.span.start);
        self.emit(Op::Dup);
        self.emit(Op::GetProp(i));
        self.emit(Op::Swap);
        Ok(())
    }

    fn callee_computed(&mut self, m: &ComputedMemberExpression<'_>, sites: &mut Vec<usize>) -> CResult<()> {
        if matches!(m.object, Expression::Super(_)) {
            self.load_this();
            self.emit(Op::Dup);
            self.expr(&m.expression)?;
            self.load_super_base();
            self.emit(Op::Swap);
            self.emit(Op::GetSuperElem);
            self.emit(Op::Swap);
            return Ok(());
        }
        self.expr_chain(&m.object, sites)?;
        if m.optional {
            self.opt_jump(sites);
        }
        self.emit(Op::Dup);
        self.expr(&m.expression)?;
        self.emit(Op::GetElem);
        self.emit(Op::Swap);
        Ok(())
    }

    fn callee_private(&mut self, m: &PrivateFieldExpression<'_>, sites: &mut Vec<usize>) -> CResult<()> {
        self.expr_chain(&m.object, sites)?;
        if m.optional {
            self.opt_jump(sites);
        }
        self.emit(Op::Dup);
        self.load_name(&private_name_ident(&m.field));
        self.emit(Op::GetPrivate);
        self.emit(Op::Swap);
        Ok(())
    }

    fn callee_chain(&mut self, c: &ChainExpression<'_>) -> CResult<bool> {
        let mut inner = Vec::new();
        match &c.expression {
            ChainElement::StaticMemberExpression(m) => self.callee_static(m, &mut inner)?,
            ChainElement::ComputedMemberExpression(m) => self.callee_computed(m, &mut inner)?,
            ChainElement::PrivateFieldExpression(m) => self.callee_private(m, &mut inner)?,
            _ => return Ok(false),
        }
        let done = self.emit(Op::Jump(0));
        for s in inner {
            self.patch(s);
        }
        self.emit(Op::Undefined);
        self.patch(done);
        Ok(true)
    }

    pub fn callee_and_this(&mut self, callee: &Expression<'_>, sites: &mut Vec<usize>) -> CResult<()> {
        match strip_parens(callee) {
            Expression::StaticMemberExpression(m) => self.callee_static(m, sites)?,
            Expression::ComputedMemberExpression(m) => self.callee_computed(m, sites)?,
            Expression::PrivateFieldExpression(m) => self.callee_private(m, sites)?,
            Expression::ChainExpression(c) if matches!(callee, Expression::ParenthesizedExpression(_)) => {
                if !self.callee_chain(c)? {
                    self.expr_chain(strip_parens(callee), sites)?;
                    self.emit(Op::Undefined);
                }
            }
            Expression::Identifier(id) if matches!(self.resolve(&name_of(id.name.as_str())), Res::Dynamic) => {
                let i = self.str_idx(&name_of(id.name.as_str()));
                self.emit(Op::ResolveName(i));
                self.emit(Op::Dup);
                self.emit(Op::GetNameRef(i));
                self.emit(Op::Swap);
                self.emit(Op::HolderThis);
            }
            other => {
                self.expr_chain(other, sites)?;
                self.emit(Op::Undefined);
            }
        }
        Ok(())
    }

    pub fn spread_args(&mut self, args: &[Argument<'_>]) -> CResult<()> {
        self.emit(Op::NewArray);
        for a in args {
            match a {
                Argument::SpreadElement(s) => {
                    self.expr(&s.argument)?;
                    self.emit(Op::ArraySpread);
                }
                other => {
                    self.expr(other.to_expression())?;
                    self.emit(Op::ArrayPush);
                }
            }
        }
        Ok(())
    }

    fn opt_jump(&mut self, sites: &mut Vec<usize>) {
        let present = self.emit(Op::JumpIfNotNullishKeep(0));
        self.emit(Op::Undefined);
        sites.push(self.emit(Op::Jump(0)));
        self.patch(present);
    }

    fn opt_jump_call(&mut self, sites: &mut Vec<usize>) {
        self.emit(Op::Swap);
        let present = self.emit(Op::JumpIfNotNullishKeep(0));
        self.emit(Op::Pop);
        self.emit(Op::Undefined);
        sites.push(self.emit(Op::Jump(0)));
        self.patch(present);
        self.emit(Op::Swap);
    }

    fn call(&mut self, c: &CallExpression<'_>, sites: &mut Vec<usize>) -> CResult<()> {
        if matches!(c.callee, Expression::Super(_)) {
            return self.super_call(c);
        }
        if self.selfhost {
            if let Expression::Identifier(id) = &c.callee {
                if id.name.as_str().starts_with("__ov_") {
                    return self.privileged_call(id.name.as_str(), c);
                }
            }
        }
        self.callee_and_this(&c.callee, sites)?;
        if c.optional {
            self.opt_jump_call(sites);
        }
        let pos = call_position(&c.callee);
        if has_spread(&c.arguments) {
            self.spread_args(&c.arguments)?;
            self.mark(pos);
            if !c.optional && matches!(&c.callee, Expression::Identifier(id) if id.name.as_str() == "eval") {
                let flags = self.eval_flags();
                self.emit(Op::DirectEvalSpread(flags));
            } else {
                self.emit(Op::CallSpread);
            }
            return Ok(());
        }
        for a in c.arguments.iter() {
            self.expr(a.to_expression())?;
        }
        let direct_eval = !c.optional && matches!(&c.callee, Expression::Identifier(id) if id.name.as_str() == "eval");
        let argc = c.arguments.len() as u32;
        let op = if direct_eval { Op::DirectEval(argc, self.eval_flags()) } else { Op::Call(argc) };
        self.mark(pos);
        self.emit(op);
        Ok(())
    }

    fn privileged_call(&mut self, name: &str, c: &CallExpression<'_>) -> CResult<()> {
        if has_spread(&c.arguments) || c.optional {
            return fail(format!("SyntaxError: invalid privileged call {name}"));
        }
        let argc = c.arguments.len() as u32;
        match name {
            "__ov_argc" if argc == 0 => {
                self.emit(Op::ArgCount);
            }
            "__ov_call" if argc >= 2 => {
                for a in c.arguments.iter() {
                    self.expr(a.to_expression())?;
                }
                self.emit(Op::Call(argc - 2));
            }
            _ => {
                let Some(id) = crate::tni::private_id(name) else {
                    return fail(format!("SyntaxError: unknown privileged intrinsic {name}"));
                };
                if crate::tni::decl(id).arity() != argc as usize {
                    return fail(format!("SyntaxError: wrong argument count for {name}"));
                }
                for a in c.arguments.iter() {
                    self.expr(a.to_expression())?;
                }
                self.emit(Op::Tni(id, argc));
            }
        }
        Ok(())
    }

    fn super_call(&mut self, c: &CallExpression<'_>) -> CResult<()> {
        self.load_special("%func");
        self.load_special("%newtarget");
        if has_spread(&c.arguments) {
            self.spread_args(&c.arguments)?;
            self.emit(Op::SuperCallSpread);
        } else {
            for a in c.arguments.iter() {
                self.expr(a.to_expression())?;
            }
            self.emit(Op::SuperCall(c.arguments.len() as u32));
        }
        match self.resolve(&JsStr::from("%this")) {
            Res::Local { hops, slot, .. } => {
                self.emit(Op::BindThis(hops, slot));
            }
            _ => return fail("SyntaxError: 'super' keyword unexpected here"),
        }
        self.load_special("%func");
        self.emit(Op::InitFields);
        Ok(())
    }
}

fn fn_hint<'n>(a: &AssignmentExpression<'_>, id: &IdentifierReference<'_>, name: &'n JsStr) -> Option<&'n JsStr> {
    (id.span.start == a.span.start).then_some(name)
}

pub fn private_name_ident(id: &PrivateIdentifier<'_>) -> JsStr {
    private_name(id)
}
