use super::expr::static_key;
use super::scope::name_of;
use super::stmt::BindKind;
use super::{fail, CResult, Compiler, Ctl};
use crate::bytecode::Op;
use crate::string::JsStr;
use oxc_ast::ast::*;

enum Target<'p, 'a> {
    Binding(&'p BindingPattern<'a>, BindKind),
}

impl<'s> Compiler<'s> {
    pub fn bind_pattern(&mut self, p: &BindingPattern<'_>, kind: BindKind) -> CResult<()> {
        match p {
            BindingPattern::BindingIdentifier(b) => {
                self.store_name(&name_of(b.name.as_str()), kind == BindKind::Init);
                Ok(())
            }
            BindingPattern::AssignmentPattern(a) => {
                self.default_value(&a.right, binding_name(&a.left).as_ref())?;
                self.bind_pattern(&a.left, kind)
            }
            BindingPattern::ObjectPattern(o) => {
                let props: Vec<(&PropertyKey<'_>, Target<'_, '_>)> =
                    o.properties.iter().map(|p| (&p.key, Target::Binding(&p.value, kind))).collect();
                let rest = o.rest.as_ref().map(|r| Target::Binding(&r.argument, kind));
                self.object_destructure(props, rest)
            }
            BindingPattern::ArrayPattern(a) => {
                let elems: Vec<Option<Target<'_, '_>>> =
                    a.elements.iter().map(|e| e.as_ref().map(|p| Target::Binding(p, kind))).collect();
                let rest = a.rest.as_ref().map(|r| Target::Binding(&r.argument, kind));
                self.array_destructure(elems, rest)
            }
        }
    }

    pub fn assign_pattern(&mut self, t: &AssignmentTarget<'_>) -> CResult<()> {
        match t {
            AssignmentTarget::ObjectAssignmentTarget(o) => {
                return self.object_assign(o);
            }
            AssignmentTarget::ArrayAssignmentTarget(a) => {
                let mut elems: Vec<Option<(&AssignmentTarget<'_>, Option<&Expression<'_>>)>> = Vec::new();
                for e in a.elements.iter() {
                    elems.push(e.as_ref().map(|m| split_default(m)));
                }
                let rest = a.rest.as_ref().map(|r| &r.target);
                self.array_assign(elems, rest)
            }
            other => self.assign_target(other),
        }
    }

    pub fn assign_target(&mut self, t: &AssignmentTarget<'_>) -> CResult<()> {
        match t {
            AssignmentTarget::AssignmentTargetIdentifier(id) => {
                self.store_name(&name_of(id.name.as_str()), false);
            }
            AssignmentTarget::StaticMemberExpression(m) if matches!(m.object, Expression::Super(_)) => {
                let i = self.str_idx(&name_of(m.property.name.as_str()));
                self.load_this();
                self.load_super_base();
                self.emit(Op::Rot3);
                self.emit(Op::Rot3);
                self.emit(Op::SetSuperProp(i));
                self.emit(Op::Pop);
            }
            AssignmentTarget::ComputedMemberExpression(m) if matches!(m.object, Expression::Super(_)) => {
                self.super_key(&m.expression)?;
                self.emit(Op::Rot4);
                self.emit(Op::Rot4);
                self.emit(Op::Rot4);
                self.emit(Op::SetSuperElem);
                self.emit(Op::Pop);
            }
            AssignmentTarget::StaticMemberExpression(m) => {
                let i = self.str_idx(&name_of(m.property.name.as_str()));
                self.expr(&m.object)?;
                self.emit(Op::Swap);
                self.emit(Op::SetProp(i));
                self.emit(Op::Pop);
            }
            AssignmentTarget::ComputedMemberExpression(m) => {
                self.expr(&m.object)?;
                self.expr(&m.expression)?;
                self.emit(Op::Rot3);
                self.emit(Op::Rot3);
                self.emit(Op::SetElem);
                self.emit(Op::Pop);
            }
            AssignmentTarget::PrivateFieldExpression(m) => {
                self.expr(&m.object)?;
                self.load_name(&JsStr::from(format!("#{}", m.field.name.as_str())));
                self.emit(Op::Rot3);
                self.emit(Op::Rot3);
                self.emit(Op::SetPrivate);
                self.emit(Op::Pop);
            }
            AssignmentTarget::ArrayAssignmentTarget(_) | AssignmentTarget::ObjectAssignmentTarget(_) => {
                self.assign_pattern(t)?;
            }
            _ => return fail("SyntaxError: Invalid destructuring assignment target"),
        }
        Ok(())
    }

    fn prepare_target(&mut self, t: &AssignmentTarget<'_>) -> CResult<u32> {
        let before = self.f().ops.len();
        match t {
            AssignmentTarget::StaticMemberExpression(m) if !matches!(m.object, Expression::Super(_)) => {
                self.expr(&m.object)?;
            }
            AssignmentTarget::ComputedMemberExpression(m) if !matches!(m.object, Expression::Super(_)) => {
                self.expr(&m.object)?;
                self.expr(&m.expression)?;
            }
            AssignmentTarget::PrivateFieldExpression(m) => {
                self.expr(&m.object)?;
                self.load_name(&JsStr::from(format!("#{}", m.field.name.as_str())));
            }
            _ => {}
        }
        let _ = before;
        Ok(match t {
            AssignmentTarget::StaticMemberExpression(m) if !matches!(m.object, Expression::Super(_)) => 1,
            AssignmentTarget::ComputedMemberExpression(m) if !matches!(m.object, Expression::Super(_)) => 2,
            AssignmentTarget::PrivateFieldExpression(_) => 2,
            _ => 0,
        })
    }

    fn finish_target(&mut self, t: &AssignmentTarget<'_>) -> CResult<()> {
        match t {
            AssignmentTarget::StaticMemberExpression(m) if !matches!(m.object, Expression::Super(_)) => {
                let i = self.str_idx(&name_of(m.property.name.as_str()));
                self.emit(Op::SetProp(i));
                self.emit(Op::Pop);
                Ok(())
            }
            AssignmentTarget::ComputedMemberExpression(m) if !matches!(m.object, Expression::Super(_)) => {
                self.emit(Op::SetElem);
                self.emit(Op::Pop);
                Ok(())
            }
            AssignmentTarget::PrivateFieldExpression(_) => {
                self.emit(Op::SetPrivate);
                self.emit(Op::Pop);
                Ok(())
            }
            other => self.assign_pattern(other),
        }
    }

    pub fn default_value(&mut self, init: &Expression<'_>, name: Option<&JsStr>) -> CResult<()> {
        let j = self.emit(Op::JumpIfNotUndefinedKeep(0));
        self.named_expr(init, name)?;
        self.patch(j);
        Ok(())
    }

    fn dynamic_var_target<'p, 'a>(&mut self, t: &Target<'p, 'a>) -> Option<(JsStr, Option<&'p Expression<'a>>)> {
        let Target::Binding(p, kind) = t;
        if *kind != BindKind::Assign {
            return None;
        }
        let (id, init) = match p {
            BindingPattern::BindingIdentifier(b) => (b, None),
            BindingPattern::AssignmentPattern(a) => match &a.left {
                BindingPattern::BindingIdentifier(b) => (b, Some(&a.right)),
                _ => return None,
            },
            _ => return None,
        };
        let name = name_of(id.name.as_str());
        matches!(self.resolve(&name), super::Res::Dynamic).then_some((name, init))
    }

    fn store_target(&mut self, t: &Target<'_, '_>) -> CResult<()> {
        match t {
            Target::Binding(p, kind) => self.bind_pattern(p, *kind),
        }
    }

    fn object_destructure(
        &mut self,
        props: Vec<(&PropertyKey<'_>, Target<'_, '_>)>,
        rest: Option<Target<'_, '_>>,
    ) -> CResult<()> {
        self.emit(Op::CheckObjectCoercible);
        if rest.is_none() {
            for (key, target) in props.iter() {
                if let Some((name, init)) = self.dynamic_var_target(target) {
                    let computed = static_key(key).is_none();
                    if computed {
                        self.expr(key.to_expression())?;
                        self.emit(Op::ToPropertyKey);
                    }
                    let i = self.str_idx(&name);
                    self.emit(Op::ResolveName(i));
                    self.emit(Op::Pick(1 + u32::from(computed)));
                    match static_key(key) {
                        Some(k) => {
                            let ki = self.str_idx(&k);
                            self.emit(Op::GetProp(ki));
                        }
                        None => {
                            self.emit(Op::Pick(2));
                            self.emit(Op::GetElem);
                        }
                    }
                    if let Some(init) = init {
                        self.default_value(init, Some(&name))?;
                    }
                    self.emit(Op::SetNameRef(i, false));
                    self.emit(Op::Pop);
                    if computed {
                        self.emit(Op::Pop);
                    }
                    continue;
                }
                self.emit(Op::Dup);
                match static_key(key) {
                    Some(k) => {
                        let i = self.str_idx(&k);
                        self.emit(Op::GetProp(i));
                    }
                    None => {
                        self.expr(key.to_expression())?;
                        self.emit(Op::GetElem);
                    }
                }
                self.store_target(target)?;
            }
            self.emit(Op::Pop);
            return Ok(());
        }
        let mut count = 0u32;
        for (key, target) in props.iter() {
            match static_key(key) {
                Some(k) => {
                    let i = self.str_idx(&k);
                    self.emit(Op::Str(i));
                }
                None => {
                    self.expr(key.to_expression())?;
                    self.emit(Op::ToPropertyKey);
                }
            }
            count += 1;
            self.emit(Op::Dup);
            self.emit(Op::Pick(count + 1));
            self.emit(Op::Swap);
            self.emit(Op::GetElem);
            self.store_target(target)?;
        }
        self.emit(Op::CopyRest(count));
        if let Some(r) = rest {
            self.store_target(&r)?;
        }
        Ok(())
    }

    fn object_assign(&mut self, o: &ObjectAssignmentTarget<'_>) -> CResult<()> {
        self.emit(Op::CheckObjectCoercible);
        let has_rest = o.rest.is_some();
        let mut count = 0u32;
        for prop in o.properties.iter() {
            match prop {
                AssignmentTargetProperty::AssignmentTargetPropertyIdentifier(p) => {
                    let name = name_of(p.binding.name.as_str());
                    let i = self.str_idx(&name);
                    if has_rest {
                        self.emit(Op::Str(i));
                        count += 1;
                        self.emit(Op::Dup);
                        self.emit(Op::Pick(count + 1));
                        self.emit(Op::Swap);
                        self.emit(Op::GetElem);
                    } else {
                        self.emit(Op::Dup);
                        self.emit(Op::GetProp(i));
                    }
                    if let Some(init) = &p.init {
                        self.default_value(init, Some(&name))?;
                    }
                    self.store_name(&name, false);
                }
                AssignmentTargetProperty::AssignmentTargetPropertyProperty(p)
                    if !has_rest && is_reference_target(split_default(&p.binding).0) =>
                {
                    let (target, init) = split_default(&p.binding);
                    let computed = static_key(&p.name).is_none();
                    if computed {
                        self.expr(p.name.to_expression())?;
                        self.emit(Op::ToPropertyKey);
                    }
                    let k = self.prepare_target(target)?;
                    self.emit(Op::Pick(k + u32::from(computed)));
                    match static_key(&p.name) {
                        Some(key) => {
                            let ki = self.str_idx(&key);
                            self.emit(Op::GetProp(ki));
                        }
                        None => {
                            self.emit(Op::Pick(k + 1));
                            self.emit(Op::GetElem);
                        }
                    }
                    if let Some(init) = init {
                        self.default_value(init, None)?;
                    }
                    self.finish_target(target)?;
                    if computed {
                        self.emit(Op::Pop);
                    }
                }
                AssignmentTargetProperty::AssignmentTargetPropertyProperty(p) => {
                    match static_key(&p.name) {
                        Some(k) => {
                            let i = self.str_idx(&k);
                            if has_rest {
                                self.emit(Op::Str(i));
                                count += 1;
                                self.emit(Op::Dup);
                                self.emit(Op::Pick(count + 1));
                                self.emit(Op::Swap);
                                self.emit(Op::GetElem);
                            } else {
                                self.emit(Op::Dup);
                                self.emit(Op::GetProp(i));
                            }
                        }
                        None => {
                            self.expr(p.name.to_expression())?;
                            self.emit(Op::ToPropertyKey);
                            if has_rest {
                                count += 1;
                                self.emit(Op::Dup);
                                self.emit(Op::Pick(count + 1));
                                self.emit(Op::Swap);
                                self.emit(Op::GetElem);
                            } else {
                                self.emit(Op::Pick(1));
                                self.emit(Op::Swap);
                                self.emit(Op::GetElem);
                            }
                        }
                    }
                    let (target, init) = split_default(&p.binding);
                    if let Some(init) = init {
                        let hint = match target {
                            AssignmentTarget::AssignmentTargetIdentifier(id) => Some(name_of(id.name.as_str())),
                            _ => None,
                        };
                        self.default_value(init, hint.as_ref())?;
                    }
                    self.assign_pattern(target)?;
                }
            }
        }
        if has_rest {
            self.emit(Op::CopyRest(count));
            if let Some(r) = &o.rest {
                self.assign_pattern(&r.target)?;
            }
        } else {
            self.emit(Op::Pop);
        }
        Ok(())
    }

    fn iterate_with_handler<F>(&mut self, body: F) -> CResult<()>
    where
        F: FnOnce(&mut Self) -> CResult<()>,
    {
        self.emit(Op::GetIterator);
        let start = self.emit(Op::TryStart(0));
        self.f().ctl.push(Ctl::Handler);
        body(self)?;
        self.f().ctl.pop();
        self.emit(Op::TryEnd);
        self.emit(Op::IterClose);
        let end = self.emit(Op::Jump(0));
        self.patch(start);
        self.emit(Op::IterCloseSilent);
        self.emit(Op::Throw);
        self.patch(end);
        Ok(())
    }

    fn array_destructure(&mut self, elems: Vec<Option<Target<'_, '_>>>, rest: Option<Target<'_, '_>>) -> CResult<()> {
        self.iterate_with_handler(|c| {
            for e in elems.iter() {
                c.emit(Op::IterNextValue);
                match e {
                    Some(t) => c.store_target(t)?,
                    None => {
                        c.emit(Op::Pop);
                    }
                }
            }
            if let Some(r) = &rest {
                c.emit(Op::IterRest);
                c.store_target(r)?;
            }
            Ok(())
        })
    }

    fn array_assign(
        &mut self,
        elems: Vec<Option<(&AssignmentTarget<'_>, Option<&Expression<'_>>)>>,
        rest: Option<&AssignmentTarget<'_>>,
    ) -> CResult<()> {
        self.iterate_with_handler(|c| {
            for e in elems.iter() {
                match e {
                    Some((t, init)) => {
                        let k = c.prepare_target(t)?;
                        c.emit(Op::IterNextValueAt(k));
                        if let Some(init) = init {
                            let hint = match t {
                                AssignmentTarget::AssignmentTargetIdentifier(id) => Some(name_of(id.name.as_str())),
                                _ => None,
                            };
                            c.default_value(init, hint.as_ref())?;
                        }
                        c.finish_target(t)?;
                    }
                    None => {
                        c.emit(Op::IterNextValue);
                        c.emit(Op::Pop);
                    }
                }
            }
            if let Some(r) = rest {
                let k = c.prepare_target(r)?;
                c.emit(Op::IterRestAt(k));
                c.finish_target(r)?;
            }
            Ok(())
        })
    }
}

fn is_reference_target(t: &AssignmentTarget<'_>) -> bool {
    match t {
        AssignmentTarget::StaticMemberExpression(m) => !matches!(m.object, Expression::Super(_)),
        AssignmentTarget::ComputedMemberExpression(m) => !matches!(m.object, Expression::Super(_)),
        AssignmentTarget::PrivateFieldExpression(_) => true,
        _ => false,
    }
}

fn binding_name(p: &BindingPattern<'_>) -> Option<JsStr> {
    match p {
        BindingPattern::BindingIdentifier(b) => Some(name_of(b.name.as_str())),
        _ => None,
    }
}

fn split_default<'p, 'a>(
    m: &'p AssignmentTargetMaybeDefault<'a>,
) -> (&'p AssignmentTarget<'a>, Option<&'p Expression<'a>>) {
    match m {
        AssignmentTargetMaybeDefault::AssignmentTargetWithDefault(d) => (&d.binding, Some(&d.init)),
        other => (other.to_assignment_target(), None),
    }
}
