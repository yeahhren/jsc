use super::expr::static_key;
use super::func::{FnBody, FnSpec};
use super::scope::name_of;
use super::{CResult, Compiler, FnState, Scope, ScopeKind};
use crate::bytecode::{Op, MF_GETTER as GETTER, MF_PRIVATE as PRIVATE, MF_SETTER as SETTER, MF_STATIC as STATIC};
use crate::object::ClosureKind;
use crate::string::JsStr;
use oxc_ast::ast::*;

fn private_ident(id: &PrivateIdentifier<'_>) -> JsStr {
    JsStr::from(format!("#{}", id.name.as_str()))
}

fn method_flags(m: &MethodDefinition<'_>) -> u8 {
    let mut f = 0;
    if m.r#static {
        f |= STATIC;
    }
    match m.kind {
        MethodDefinitionKind::Get => f |= GETTER,
        MethodDefinitionKind::Set => f |= SETTER,
        _ => {}
    }
    f
}

fn is_ctor(m: &MethodDefinition<'_>) -> bool {
    m.kind == MethodDefinitionKind::Constructor
}

struct StaticSlots {
    next: usize,
    names: Vec<JsStr>,
}

impl<'s> Compiler<'s> {
    pub fn class_expr(&mut self, c: &Class<'_>, hint: Option<JsStr>) -> CResult<()> {
        let outer_strict = std::mem::replace(&mut self.f().strict, true);
        let result = self.class_body_expr(c, hint);
        self.f().strict = outer_strict;
        result
    }

    fn class_body_expr(&mut self, c: &Class<'_>, hint: Option<JsStr>) -> CResult<()> {
        let class_name = c.id.as_ref().map(|i| name_of(i.name.as_str()));
        let display = class_name.clone().or(hint).unwrap_or_else(JsStr::empty);

        let mut lex: Vec<(JsStr, bool)> = Vec::new();
        if let Some(n) = &class_name {
            lex.push((n.clone(), true));
        }
        let mut privates: Vec<JsStr> = Vec::new();
        let mut static_count = 0usize;
        for el in c.body.body.iter() {
            match el {
                ClassElement::MethodDefinition(m) => {
                    if let PropertyKey::PrivateIdentifier(p) = &m.key {
                        let n = private_ident(p);
                        if !privates.contains(&n) {
                            privates.push(n);
                        }
                    }
                }
                ClassElement::PropertyDefinition(p) => {
                    if let PropertyKey::PrivateIdentifier(id) = &p.key {
                        let n = private_ident(id);
                        if !privates.contains(&n) {
                            privates.push(n);
                        }
                    }
                    if p.r#static && !p.declare {
                        static_count += 2;
                    }
                }
                ClassElement::StaticBlock(_) => static_count += 1,
                _ => {}
            }
        }
        for n in privates.iter() {
            lex.push((n.clone(), false));
        }
        let mut slots = StaticSlots { next: 0, names: Vec::new() };
        for i in 0..static_count {
            let n = JsStr::from(format!("%s{i}"));
            lex.push((n.clone(), false));
            slots.names.push(n);
        }
        let pushed = self.open_scope(&lex, &[]);
        for n in privates.iter() {
            let i = self.str_idx(n);
            self.emit(Op::NewPrivateName(i));
            self.store_name(n, true);
        }

        let has_heritage = c.heritage.is_some();
        if let Some(h) = &c.heritage {
            self.expr(&h.expression)?;
        }

        let ctor_idx = self.class_constructor(c, &display, has_heritage)?;
        self.emit(Op::ClassCreate(ctor_idx * 2 + has_heritage as u32));

        let mut statics: Vec<(u8, usize)> = Vec::new();
        for el in c.body.body.iter() {
            match el {
                ClassElement::MethodDefinition(m) => {
                    if is_ctor(m) || m.value.body.is_none() {
                        continue;
                    }
                    self.class_method(m)?;
                }
                ClassElement::PropertyDefinition(p) => {
                    if p.declare {
                        continue;
                    }
                    if p.r#static {
                        let first = slots.next;
                        slots.next += 2;
                        self.class_field_key(&p.key)?;
                        self.store_name(&slots.names[first], true);
                        self.class_field_init(p)?;
                        self.store_name(&slots.names[first + 1], true);
                        let flags = if matches!(p.key, PropertyKey::PrivateIdentifier(_)) { PRIVATE } else { 0 };
                        statics.push((flags, first));
                    } else {
                        self.class_field_key(&p.key)?;
                        self.class_field_init(p)?;
                        let flags = if matches!(p.key, PropertyKey::PrivateIdentifier(_)) { PRIVATE } else { 0 };
                        self.emit(Op::AddField(flags));
                    }
                }
                ClassElement::StaticBlock(b) => {
                    let first = slots.next;
                    slots.next += 1;
                    let spec = FnSpec {
                        params: None,
                        body: FnBody::Stmts(&b.body),
                        kind: ClosureKind::Method,
                        name: JsStr::empty(),
                        span: (b.span.start, b.span.end),
                        self_name: None,
                        derived: false,
                        strict: true,
                        param_props: Vec::new(),
                        has_fields: false,
                        expr_name: None,
                    };
                    let idx = self.compile_function(spec)?;
                    self.emit(Op::Closure(idx));
                    self.emit(Op::SetHome(2));
                    self.store_name(&slots.names[first], true);
                    statics.push((255, first));
                }
                _ => {}
            }
        }
        if let Some(n) = &class_name {
            self.emit(Op::Pick(1));
            self.store_name(n, true);
        }
        for (flags, first) in statics {
            if flags == 255 {
                self.load_name(&slots.names[first]);
                self.emit(Op::RunStaticBlock);
            } else {
                self.load_name(&slots.names[first]);
                self.load_name(&slots.names[first + 1]);
                self.emit(Op::DefineStaticField(flags));
            }
        }
        self.emit(Op::Pop);
        self.close_scope(pushed);
        Ok(())
    }

    fn class_field_key(&mut self, key: &PropertyKey<'_>) -> CResult<()> {
        match key {
            PropertyKey::PrivateIdentifier(p) => self.load_name(&private_ident(p)),
            other => match static_key(other) {
                Some(k) => {
                    let i = self.str_idx(&k);
                    self.emit(Op::Str(i));
                }
                None => {
                    self.expr(other.to_expression())?;
                    self.emit(Op::ToPropertyKey);
                }
            },
        }
        Ok(())
    }

    fn class_field_init(&mut self, p: &PropertyDefinition<'_>) -> CResult<()> {
        match &p.value {
            Some(v) => {
                let name = match &p.key {
                    PropertyKey::PrivateIdentifier(id) => Some(private_ident(id)),
                    other => static_key(other),
                };
                let spec = FnSpec {
                    params: None,
                    body: FnBody::Expr(v),
                    kind: ClosureKind::Method,
                    name: JsStr::empty(),
                    span: (p.span.start, p.span.end),
                    self_name: None,
                    derived: false,
                    strict: true,
                    param_props: Vec::new(),
                    has_fields: false,
                    expr_name: name,
                };
                let idx = self.compile_function(spec)?;
                self.emit(Op::Closure(idx));
                self.emit(Op::SetHome(2));
            }
            None => {
                self.emit(Op::Undefined);
            }
        }
        Ok(())
    }

    fn method_span(&self, m: &MethodDefinition<'_>) -> (u32, u32) {
        let mut start = m.span.start as usize;
        if m.r#static {
            if let Some(after) = self.src[start..].strip_prefix("static") {
                start += "static".len() + trivia_len(after);
            }
        }
        (start as u32, m.span.end)
    }

    fn class_method(&mut self, m: &MethodDefinition<'_>) -> CResult<()> {
        let flags = method_flags(m);
        let span = self.method_span(m);
        let prefix = if flags & GETTER != 0 {
            "get "
        } else if flags & SETTER != 0 {
            "set "
        } else {
            ""
        };
        match &m.key {
            PropertyKey::PrivateIdentifier(p) => {
                let n = private_ident(p);
                self.load_name(&n);
                self.method_closure(&m.value, Some(JsStr::from(format!("{prefix}{n}"))), span)?;
                self.emit(Op::DefinePrivateMethod(flags | PRIVATE));
            }
            key => match static_key(key) {
                Some(k) => {
                    self.method_closure(&m.value, Some(JsStr::from(format!("{prefix}{k}"))), span)?;
                    let i = self.str_idx(&k);
                    self.emit(Op::DefineMethod(i, flags));
                }
                None => {
                    self.expr(key.to_expression())?;
                    self.emit(Op::ToPropertyKey);
                    self.method_closure(&m.value, None, span)?;
                    self.emit(Op::DefineMethodElem(flags));
                }
            },
        }
        Ok(())
    }

    fn class_constructor(&mut self, c: &Class<'_>, name: &JsStr, derived: bool) -> CResult<u32> {
        let explicit = c.body.body.iter().find_map(|el| match el {
            ClassElement::MethodDefinition(m) if is_ctor(m) && m.value.body.is_some() => Some(m),
            _ => None,
        });
        let has_fields = c.body.body.iter().any(|el| match el {
            ClassElement::PropertyDefinition(p) => !p.r#static && !p.declare,
            ClassElement::MethodDefinition(m) => !m.r#static && matches!(m.key, PropertyKey::PrivateIdentifier(_)),
            ClassElement::AccessorProperty(a) => !a.r#static,
            _ => false,
        });
        let kind = if derived { ClosureKind::DerivedConstructor } else { ClosureKind::ClassConstructor };
        let span = (c.span.start, c.span.end);
        match explicit {
            Some(m) => {
                let mut param_props = Vec::new();
                for p in m.value.params.items.iter() {
                    if p.accessibility.is_some() || p.readonly {
                        if let BindingPattern::BindingIdentifier(b) = &p.pattern {
                            param_props.push(name_of(b.name.as_str()));
                        }
                    }
                }
                let spec = FnSpec {
                    params: Some(&m.value.params),
                    body: match &m.value.body {
                        Some(b) => FnBody::Block(b),
                        None => FnBody::Empty,
                    },
                    kind,
                    name: name.clone(),
                    span,
                    self_name: None,
                    derived,
                    strict: true,
                    param_props,
                    has_fields,
                    expr_name: None,
                };
                self.compile_function(spec)
            }
            None => self.default_constructor(name, kind, derived, span, has_fields),
        }
    }

    fn default_constructor(
        &mut self,
        name: &JsStr,
        kind: ClosureKind,
        derived: bool,
        span: (u32, u32),
        has_fields: bool,
    ) -> CResult<u32> {
        let mut st = FnState::new(kind, true, false);
        st.name = name.clone();
        st.span = span;
        st.derived = derived;
        st.has_fields = has_fields;
        self.fns.push(st);
        self.f().scopes.push(Scope::new(ScopeKind::Function));
        if derived {
            self.load_special("%func");
            self.load_special("%newtarget");
            self.emit(Op::GetRestArgs(0));
            self.emit(Op::SuperCallSpread);
            let this = self.resolve(&JsStr::from("%this"));
            if let super::Res::Local { hops, slot, .. } = this {
                self.emit(Op::BindThis(hops, slot));
            }
            self.load_special("%func");
            self.emit(Op::InitFields);
            self.emit(Op::Pop);
        } else {
            self.resolve(&JsStr::from("%this"));
        }
        self.emit(Op::Undefined);
        self.emit(Op::Return);
        let code = self.finish_fn();
        let f = self.f();
        f.funcs.push(code);
        Ok((f.funcs.len() - 1) as u32)
    }
}

fn trivia_len(text: &str) -> usize {
    let mut rest = text;
    loop {
        let trimmed = rest.trim_start();
        if let Some(body) = trimmed.strip_prefix("/*") {
            match body.find("*/") {
                Some(end) => rest = &body[end + 2..],
                None => break,
            }
        } else if let Some(body) = trimmed.strip_prefix("//") {
            match body.find(['\n', '\r', '\u{2028}', '\u{2029}']) {
                Some(end) => rest = &body[end..],
                None => break,
            }
        } else {
            rest = trimmed;
            break;
        }
    }
    text.len() - rest.len()
}
