use super::*;
use std::rc::Rc;

enum Item<'r, 'a> {
    Class(&'r Class<'a>, bool),
    Interface(&'r TSInterfaceDeclaration<'a>),
    Alias(&'r TSTypeAliasDeclaration<'a>),
    Func(&'r Function<'a>, bool),
    Stmt(&'r Statement<'a>),
}

fn classify<'r, 'a>(s: &'r Statement<'a>) -> Item<'r, 'a> {
    match s {
        Statement::ClassDeclaration(c) => Item::Class(c, false),
        Statement::FunctionDeclaration(f) => Item::Func(f, false),
        Statement::TSInterfaceDeclaration(i) => Item::Interface(i),
        Statement::TSTypeAliasDeclaration(t) => Item::Alias(t),
        Statement::ExportDeclaration(e) => match &e.declaration {
            Declaration::ClassDeclaration(c) => Item::Class(c, true),
            Declaration::FunctionDeclaration(f) => Item::Func(f, true),
            Declaration::TSInterfaceDeclaration(i) => Item::Interface(i),
            Declaration::TSTypeAliasDeclaration(t) => Item::Alias(t),
            _ => Item::Stmt(s),
        },
        _ => Item::Stmt(s),
    }
}

pub fn prop_key_name<'a>(k: &'a PropertyKey<'a>) -> Option<&'a str> {
    match k {
        PropertyKey::StaticIdentifier(i) => Some(i.name.as_str()),
        PropertyKey::StaticStringLiteral(s) => s.value.as_str(),
        _ => None,
    }
}

impl<'r, 'a> Lowerer<'r, 'a> {
    pub fn lower_program(mut self, program: &'r Program<'a>) -> R<Module> {
        let items: Vec<Item<'r, 'a>> = program.body.iter().map(classify).collect();
        {
            use oxc_ast_visit::Visit;
            let mut refs = super::stmt::FnRefs::default();
            refs.visit_program(program);
            self.fn_referenced = refs.names;
        }

        for it in &items {
            match it {
                Item::Class(c, _) => {
                    let name = c.id.as_ref().map(|i| i.name.as_str().to_string()).unwrap_or_default();
                    self.declare_class(&name, false, Some(*c));
                }
                Item::Interface(i) => {
                    self.declare_class(i.id.name.as_str(), true, None);
                }
                Item::Alias(t) => {
                    if matches!(t.type_annotation, TSType::TSTypeLiteral(_)) {
                        self.declare_class(t.id.name.as_str(), true, None);
                    } else {
                        self.type_names.insert(t.id.name.as_str().to_string(), TypeDef::Alias(&t.type_annotation));
                    }
                }
                _ => {}
            }
        }

        for it in &items {
            match it {
                Item::Interface(i) => {
                    let id = self.class_id(i.id.name.as_str());
                    let mut fields = vec![];
                    for m in &i.body.body {
                        self.signature_field(m, &mut fields)?;
                    }
                    self.classes[id].fields = fields;
                }
                Item::Alias(t) => {
                    if let TSType::TSTypeLiteral(lit) = &t.type_annotation {
                        let id = self.class_id(t.id.name.as_str());
                        let mut fields = vec![];
                        for m in &lit.members {
                            self.signature_field(m, &mut fields)?;
                        }
                        self.classes[id].fields = fields;
                    }
                }
                Item::Class(c, _) => self.declare_class_members(c)?,
                _ => {}
            }
        }

        for it in &items {
            if let Item::Func(f, exported) = it {
                let name = f.id.as_ref().map(|i| i.name.as_str().to_string()).unwrap_or_default();
                if f.r#async || f.generator {
                    return err(f.span.start, "async / generator functions are not supported yet");
                }
                if f.type_parameters.is_some() {
                    return err(
                        f.span.start,
                        "generic functions are not supported yet (monomorphization is on the roadmap)",
                    );
                }
                let params = self.fn_params(&f.params)?;
                let ret = match &f.return_type {
                    Some(r) => Some(self.ty_from(&r.type_annotation)?),
                    None => None,
                };
                let fid = self.add_slot(FnSlot {
                    name: name.clone(),
                    src: FnSrc::Decl(f),
                    this_class: None,
                    params,
                    ret,
                    state: FnState::Declared,
                    is_ctor: false,
                    exported: *exported,
                });
                self.func_names.insert(name, fid);
            }
        }

        let main_ctx = FnCtx { is_main: true, ..FnCtx::new("__main") };
        self.f = main_ctx;
        for it in &items {
            match it {
                Item::Stmt(s) => self.stmt(s)?,
                _ => {}
            }
        }

        self.release_scopes_from(0);
        let rcg = self.rc_globals.clone();
        for g in rcg.iter().rev() {
            let t = self.vreg(MTy::Rc);
            self.emit(Inst::GlobalLoad(t, *g));
            self.emit(Inst::Release(t, true));
        }
        self.terminate(Term::Ret(None));
        let main_fn = {
            let mut m = std::mem::replace(&mut self.f, FnCtx::new("_")).f;
            m.name = "__main".into();
            m
        };

        let n = self.funcs.len();
        for fid in 0..n {
            self.ensure_lowered(fid as Fid)?;
        }

        let mut i = n;
        while i < self.funcs.len() {
            self.ensure_lowered(i as Fid)?;
            i += 1;
        }
        Ok(self.finish(main_fn))
    }

    fn declare_class(&mut self, name: &str, is_record: bool, decl: Option<&'r Class<'a>>) -> ClassId {
        let id = self.classes.len();
        self.classes.push(ClassInfo {
            name: name.to_string(),
            is_record,
            fields: vec![],
            methods: vec![],
            static_methods: vec![],
            ctor: None,
        });
        self.class_srcs.push(ClassSrc { id, decl });
        self.type_names.insert(name.to_string(), TypeDef::Class(id));
        id
    }

    fn class_id(&self, name: &str) -> ClassId {
        match self.type_names.get(name) {
            Some(TypeDef::Class(id)) => *id,
            _ => unreachable!("class {name} not declared"),
        }
    }

    pub fn record_for(&mut self, mut fields: Vec<(String, Ty)>) -> ClassId {
        fields.sort_by(|a, b| a.0.cmp(&b.0));
        let key = fields.iter().map(|(n, t)| format!("{}:{}", n, self.ty_name(t))).collect::<Vec<_>>().join(";");
        if let Some(id) = self.anon_records.get(&key) {
            return *id;
        }
        let id = self.classes.len();
        self.classes.push(ClassInfo {
            name: String::new(),
            is_record: true,
            fields,
            methods: vec![],
            static_methods: vec![],
            ctor: None,
        });
        self.class_srcs.push(ClassSrc { id, decl: None });
        self.anon_records.insert(key, id);
        id
    }

    fn signature_field(&mut self, m: &'r TSSignature<'a>, out: &mut Vec<(String, Ty)>) -> R<()> {
        match m {
            TSSignature::TSPropertySignature(p) => {
                let name = match prop_key_name(&p.key) {
                    Some(n) => n.to_string(),
                    None => return err(p.span.start, "computed property names are not supported"),
                };
                let ann = match &p.type_annotation {
                    Some(a) => a,
                    None => return err(p.span.start, "property needs a type annotation"),
                };
                let mut ty = self.ty_from(&ann.type_annotation)?;
                if p.optional {
                    ty = self.make_nullable(ty, p.span.start)?;
                }
                out.push((name, ty));
                Ok(())
            }
            other => err(sig_pos(other), "only property signatures are supported in object types"),
        }
    }

    pub fn make_nullable(&self, t: Ty, pos: u32) -> R<Ty> {
        if matches!(t, Ty::Num | Ty::Bool) {
            return err(pos, "`number | null` / `boolean | null` need boxing, which is not supported yet; use a sentinel or wrap in an object");
        }
        Ok(t.nullable())
    }

    pub fn ty_from(&mut self, t: &'r TSType<'a>) -> R<Ty> {
        Ok(match t {
            TSType::TSNumberKeyword(_) => Ty::Num,
            TSType::TSBooleanKeyword(_) => Ty::Bool,
            TSType::TSStringKeyword(_) => Ty::Str,
            TSType::TSVoidKeyword(_) => Ty::Void,
            TSType::TSNullKeyword(_) | TSType::TSUndefinedKeyword(_) => Ty::Null,
            TSType::TSParenthesizedType(p) => self.ty_from(&p.type_annotation)?,
            TSType::TSArrayType(a) => Ty::Array(Box::new(self.ty_from(&a.element_type)?)),
            TSType::TSTypeReference(r) => {
                let name = match &r.type_name {
                    TSTypeName::IdentifierReference(i) => i.name.as_str(),
                    _ => return err(r.span.start, "qualified type names are not supported"),
                };
                if name == "Array" {
                    if let Some(ta) = &r.type_arguments {
                        if ta.params.len() == 1 {
                            return Ok(Ty::Array(Box::new(self.ty_from(&ta.params[0])?)));
                        }
                    }
                    return err(r.span.start, "Array needs one type argument");
                }
                match self.type_names.get(name) {
                    Some(TypeDef::Class(id)) => Ty::Class(*id),
                    Some(TypeDef::Alias(t)) => {
                        let t = *t;
                        self.ty_from(t)?
                    }
                    None => return err(r.span.start, format!("unknown type `{name}`")),
                }
            }
            TSType::TSUnionType(u) => {
                let mut non_null: Vec<Ty> = vec![];
                let mut has_null = false;
                for m in &u.types {
                    let t = self.ty_from(m)?;
                    if t == Ty::Null {
                        has_null = true;
                    } else {
                        non_null.push(t);
                    }
                }
                if non_null.len() != 1 {
                    return err(
                        u.span.start,
                        "only `T | null` unions are supported (tagged unions are on the roadmap)",
                    );
                }
                let t = non_null.pop().unwrap();
                if has_null {
                    self.make_nullable(t, u.span.start)?
                } else {
                    t
                }
            }
            TSType::TSTypeLiteral(l) => {
                let mut fields = vec![];
                for m in &l.members {
                    self.signature_field(m, &mut fields)?;
                }
                Ty::Class(self.record_for(fields))
            }
            TSType::TSFunctionType(f) => {
                let mut params = vec![];
                for p in &f.params.items {
                    let ann = match &p.type_annotation {
                        Some(a) => a,
                        None => return err(p.span.start, "function type parameter needs a type"),
                    };
                    params.push(self.ty_from(&ann.type_annotation)?);
                }
                let ret = self.ty_from(&f.return_type.type_annotation)?;
                Ty::Func(Rc::new(FnTy { params, ret }))
            }
            TSType::TSAnyKeyword(s) => {
                return err(s.span.start, "`any` is not allowed: the AOT compiler needs static types")
            }
            TSType::TSUnknownKeyword(s) => {
                return err(s.span.start, "`unknown` is not allowed: the AOT compiler needs static types")
            }
            _ => return err(0, "unsupported type syntax"),
        })
    }

    pub fn fn_params(&mut self, ps: &'r FormalParameters<'a>) -> R<Vec<(String, Ty)>> {
        if ps.rest.is_some() {
            return err(ps.span.start, "rest parameters are not supported yet");
        }
        let mut out = vec![];
        for p in &ps.items {
            let name = match &p.pattern {
                BindingPattern::BindingIdentifier(b) => b.name.as_str().to_string(),
                _ => return err(p.span.start, "destructuring parameters are not supported yet"),
            };
            if p.initializer.is_some() {
                return err(p.span.start, "default parameter values are not supported yet");
            }
            let ann = match &p.type_annotation {
                Some(a) => a,
                None => return err(p.span.start, format!("parameter `{name}` needs a type annotation")),
            };
            let mut ty = self.ty_from(&ann.type_annotation)?;
            if p.optional {
                ty = self.make_nullable(ty, p.span.start)?;
            }
            out.push((name, ty));
        }
        Ok(out)
    }

    pub fn add_slot(&mut self, s: FnSlot<'r, 'a>) -> Fid {
        self.funcs.push(s);
        self.out_funcs.push(None);
        (self.funcs.len() - 1) as Fid
    }

    fn declare_class_members(&mut self, c: &'r Class<'a>) -> R<()> {
        let name = c.id.as_ref().map(|i| i.name.as_str().to_string()).unwrap_or_default();
        let id = self.class_id(&name);
        if c.heritage.is_some() {
            return err(c.span.start, "`extends` is not supported yet (vtables / inheritance are on the roadmap)");
        }
        if c.type_parameters.is_some() {
            return err(c.span.start, "generic classes are not supported yet");
        }
        let mut fields: Vec<(String, Ty)> = vec![];
        let mut ctor_params: Option<Vec<(String, Ty)>> = None;
        let mut ctor_fn: Option<&'r Function<'a>> = None;
        let mut methods: Vec<(&'r MethodDefinition<'a>, Vec<(String, Ty)>, Option<Ty>)> = vec![];

        for el in &c.body.body {
            match el {
                ClassElement::PropertyDefinition(p) => {
                    if p.r#static {
                        return err(p.span.start, "static fields are not supported yet");
                    }
                    let fname = match prop_key_name(&p.key) {
                        Some(n) => n.to_string(),
                        None => return err(p.span.start, "computed / private field names are not supported"),
                    };
                    let ty = match (&p.type_annotation, &p.value) {
                        (Some(a), _) => {
                            let mut t = self.ty_from(&a.type_annotation)?;
                            if p.optional {
                                t = self.make_nullable(t, p.span.start)?;
                            }
                            t
                        }
                        (None, Some(v)) => self.infer_literal_ty(v)?,
                        (None, None) => return err(p.span.start, format!("field `{fname}` needs a type annotation")),
                    };
                    fields.push((fname, ty));
                }
                ClassElement::MethodDefinition(m) => {
                    let f: &'r Function<'a> = &m.value;
                    match m.kind {
                        MethodDefinitionKind::Constructor => {
                            let ps = self.fn_params(&f.params)?;

                            for (p, (pn, pt)) in f.params.items.iter().zip(ps.iter()) {
                                if p.accessibility.is_some() || p.readonly {
                                    fields.push((pn.clone(), pt.clone()));
                                }
                            }
                            ctor_params = Some(ps);
                            ctor_fn = Some(f);
                        }
                        MethodDefinitionKind::Method => {
                            if f.r#async || f.generator {
                                return err(m.span.start, "async / generator methods are not supported yet");
                            }
                            let mname = match prop_key_name(&m.key) {
                                Some(n) => n.to_string(),
                                None => return err(m.span.start, "computed method names are not supported"),
                            };
                            let _ = mname;
                            let ps = self.fn_params(&f.params)?;
                            let ret = match &f.return_type {
                                Some(r) => Some(self.ty_from(&r.type_annotation)?),
                                None => None,
                            };
                            methods.push((m, ps, ret));
                        }
                        _ => return err(m.span.start, "getters / setters are not supported yet"),
                    }
                }
                ClassElement::StaticBlock(s) => return err(s.span.start, "static blocks are not supported"),
                _ => return err(c.span.start, "unsupported class member"),
            }
        }
        if fields.len() > 64 {
            return err(c.span.start, "classes are limited to 64 fields");
        }
        self.classes[id].fields = fields;

        let (cparams, csrc) = match (ctor_params, ctor_fn) {
            (Some(p), Some(f)) => (p, FnSrc::Decl(f)),
            _ => (vec![], FnSrc::Synth),
        };
        let cfid = self.add_slot(FnSlot {
            name: format!("{name}::constructor"),
            src: csrc,
            this_class: Some(id),
            params: cparams,
            ret: Some(Ty::Void),
            state: FnState::Declared,
            is_ctor: true,
            exported: false,
        });
        self.classes[id].ctor = Some(cfid);

        for (m, ps, ret) in methods {
            let mname = prop_key_name(&m.key).unwrap().to_string();
            let f: &'r Function<'a> = &m.value;
            let fid = self.add_slot(FnSlot {
                name: format!("{name}.{mname}"),
                src: FnSrc::Decl(f),
                this_class: if m.r#static { None } else { Some(id) },
                params: ps,
                ret,
                state: FnState::Declared,
                is_ctor: false,
                exported: false,
            });
            if m.r#static {
                self.classes[id].static_methods.push((mname, fid));
            } else {
                self.classes[id].methods.push((mname, fid));
            }
        }
        Ok(())
    }

    pub fn infer_literal_ty(&mut self, e: &'r Expression<'a>) -> R<Ty> {
        Ok(match e {
            Expression::NumericLiteral(_) => Ty::Num,
            Expression::StringLiteral(_) => Ty::Str,
            Expression::BooleanLiteral(_) => Ty::Bool,
            Expression::ParenthesizedExpression(p) => self.infer_literal_ty(&p.expression)?,
            Expression::UnaryExpression(u) if matches!(u.operator, UnaryOperator::UnaryNegation) => Ty::Num,
            Expression::NewExpression(n) => match &n.callee {
                Expression::Identifier(i) => match self.type_names.get(i.name.as_str()) {
                    Some(TypeDef::Class(id)) => Ty::Class(*id),
                    _ => return err(n.span.start, "annotate this field's type"),
                },
                _ => return err(n.span.start, "annotate this field's type"),
            },
            _ => return err(0, "cannot infer the type of this field; add a type annotation"),
        })
    }

    pub(super) fn lower_function_body(&mut self, fid: Fid) -> R<()> {
        let (src, this_class, params, ret, is_ctor) = {
            let s = &self.funcs[fid as usize];
            (s.src, s.this_class, s.params.clone(), s.ret.clone(), s.is_ctor)
        };

        if let Some(cid) = this_class {
            let v = self.vreg(MTy::Rc);
            self.f.f.params.push(v);
            self.f.f.is_var[v as usize] = true;
            let var = Var { loc: Loc::Reg(v), ty: Ty::Class(cid), id: self.fresh_var_id(), mutable: false };
            self.f.this = Some((var, cid));
        }

        for (name, ty) in &params {
            let v = self.vreg_for(ty);
            self.f.f.params.push(v);
            if ty.is_rc() {
                self.emit(Inst::Retain(v, ty.is_nullable()));
            }
            self.declare_local(name, ty.clone(), v, true);
        }
        self.f.ret_ty = ret.clone();

        match src {
            FnSrc::Decl(f) => {
                if is_ctor {
                    self.ctor_prologue(this_class.unwrap(), f)?;
                }
                if let Some(body) = &f.body {
                    self.stmts(&body.statements)?;
                }
            }
            FnSrc::Arrow(a) => match &a.body {
                ArrowFunctionBody::FunctionBody(b) => self.stmts(&b.statements)?,
                other => {
                    let e = other.as_expression().expect("arrow expression body");
                    let hint = self.f.ret_ty.clone();
                    let val = self.expr(e, hint.as_ref())?;
                    self.do_return(Some(val), e_span(e))?;
                }
            },
            FnSrc::Synth => {
                if is_ctor {
                    self.synth_ctor_body(this_class.unwrap())?;
                }
            }
        }

        let final_ret = match (&self.funcs[fid as usize].ret, &self.f.ret_ty) {
            (Some(r), _) => r.clone(),
            (None, Some(r)) => r.clone(),
            (None, None) => Ty::Void,
        };
        self.release_scopes_from(0);
        let mark = 0;
        self.release_temps(mark);
        if final_ret == Ty::Void {
            self.terminate(Term::Ret(None));
        } else {
            self.terminate(Term::Unreachable);
        }
        self.funcs[fid as usize].ret = Some(final_ret.clone());
        self.f.f.ret = mty_of(&final_ret);
        Ok(())
    }

    fn ctor_prologue(&mut self, cid: ClassId, f: &'r Function<'a>) -> R<()> {
        self.field_initializers(cid)?;
        let this = self.f.this.clone().unwrap().0;
        for p in f.params.items.iter() {
            if p.accessibility.is_some() || p.readonly {
                if let BindingPattern::BindingIdentifier(b) = &p.pattern {
                    let name = b.name.as_str();
                    let (idx, fty) = {
                        let (i, t) = self.classes[cid].field(name).unwrap();
                        (i, t.clone())
                    };
                    let var = self.lookup_var(name).unwrap();
                    let Loc::Reg(pv) = var.loc else { unreachable!() };
                    let val = Val { v: pv, ty: fty, own: false };
                    let c = self.consume(&val);
                    let Loc::Reg(tv) = this.loc else { unreachable!() };
                    self.emit(Inst::Store(tv, 16 + 8 * idx as i32, c));
                }
            }
        }

        self.check_definite_assignment(cid, f)
    }

    fn synth_ctor_body(&mut self, cid: ClassId) -> R<()> {
        self.field_initializers(cid)?;
        let missing: Vec<String> = self.classes[cid]
            .fields
            .iter()
            .filter(|(n, t)| t.is_rc() && !t.is_nullable() && !self.field_has_initializer(cid, n))
            .map(|(n, _)| n.clone())
            .collect();
        if let Some(m) = missing.first() {
            let pos = self.class_srcs[cid].decl.map(|c| c.span.start).unwrap_or(0);
            return err(pos, format!("field `{m}` has no initializer and is never assigned in a constructor"));
        }
        Ok(())
    }

    fn field_has_initializer(&self, cid: ClassId, name: &str) -> bool {
        let Some(c) = self.class_srcs[cid].decl else { return false };
        c.body.body.iter().any(|el| match el {
            ClassElement::PropertyDefinition(p) => prop_key_name(&p.key) == Some(name) && p.value.is_some(),
            _ => false,
        })
    }

    fn check_definite_assignment(&mut self, cid: ClassId, f: &'r Function<'a>) -> R<()> {
        let mut assigned: HashSet<String> = HashSet::new();
        if let Some(b) = &f.body {
            for s in &b.statements {
                if let Statement::ExpressionStatement(es) = s {
                    if let Expression::AssignmentExpression(a) = &es.expression {
                        if let AssignmentTarget::StaticMemberExpression(m) = &a.left {
                            if matches!(m.object, Expression::ThisExpression(_)) {
                                assigned.insert(m.property.name.as_str().to_string());
                            }
                        }
                    }
                }
            }
        }
        for p in f.params.items.iter() {
            if p.accessibility.is_some() || p.readonly {
                if let BindingPattern::BindingIdentifier(b) = &p.pattern {
                    assigned.insert(b.name.as_str().to_string());
                }
            }
        }
        let fields = self.classes[cid].fields.clone();
        for (n, t) in fields {
            if t.is_rc() && !t.is_nullable() && !assigned.contains(&n) && !self.field_has_initializer(cid, &n) {
                return err(
                    f.span.start,
                    format!("field `{n}` is not definitely assigned in the constructor (needed for memory safety: non-null references can never be null)"),
                );
            }
        }
        Ok(())
    }

    fn field_initializers(&mut self, cid: ClassId) -> R<()> {
        let Some(c) = self.class_srcs[cid].decl else { return Ok(()) };
        let this = self.f.this.clone().unwrap().0;
        let Loc::Reg(tv) = this.loc else { unreachable!() };
        for el in &c.body.body {
            if let ClassElement::PropertyDefinition(p) = el {
                if let Some(init) = &p.value {
                    let name = prop_key_name(&p.key).unwrap();
                    let (idx, fty) = {
                        let (i, t) = self.classes[cid].field(name).unwrap();
                        (i, t.clone())
                    };
                    let mark = self.f.temps.len();
                    let val = self.expr(init, Some(&fty))?;
                    self.check_assign(&val.ty, &fty, e_span(init))?;
                    let c = self.consume(&val);
                    self.emit(Inst::Store(tv, 16 + 8 * idx as i32, c));
                    self.release_temps(mark);
                }
            }
        }
        Ok(())
    }
}

pub fn e_span(e: &Expression) -> u32 {
    use oxc_span::GetSpan;
    e.span().start
}

fn sig_pos(s: &TSSignature) -> u32 {
    use oxc_span::GetSpan;
    s.span().start
}
