use super::func::has_use_strict;
use super::scope::{collect_annexb, AnnexB, collect_lexicals, collect_vars, function_decls, name_of};
use super::{fail, CResult, Compiler, FnState};
use crate::bytecode::{FuncCode, Op};
use crate::object::ClosureKind;
use crate::string::JsStr;
use oxc_allocator::Allocator;
use oxc_ast::ast::*;
use oxc_parser::{ParseOptions, Parser};
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;
use std::rc::Rc;

pub const NEW_TARGET: u32 = 1;
pub const SUPER_PROPERTY: u32 = 2;
pub const SUPER_CALL: u32 = 4;
pub const STRICT: u32 = 8;
pub const PARAMETERS: u32 = 16;
pub const FIELD_INIT: u32 = 32;

impl<'s> Compiler<'s> {
    pub fn eval_flags(&self) -> u32 {
        let mut flags = if self.fns.last().is_some_and(|f| f.strict) { STRICT } else { 0 };
        if self.fns.last().is_some_and(|f| f.in_params && !f.is_arrow()) {
            flags |= PARAMETERS;
        }
        for f in self.fns.iter().rev() {
            if f.is_arrow() {
                continue;
            }
            if f.is_eval {
                flags |= f.eval_flags & !(STRICT | PARAMETERS);
                break;
            }
            if f.is_script || f.is_module {
                break;
            }
            flags |= NEW_TARGET;
            if f.field_init {
                flags |= FIELD_INIT | SUPER_PROPERTY;
            }
            match f.kind {
                ClosureKind::DerivedConstructor => flags |= SUPER_PROPERTY | SUPER_CALL,
                ClosureKind::Normal | ClosureKind::Arrow | ClosureKind::AsyncArrow => {}
                _ => flags |= SUPER_PROPERTY,
            }
            break;
        }
        flags
    }
}

fn wrapper(flags: u32, privates: &[String]) -> Option<(String, &'static str)> {
    let decl: String = privates.iter().map(|p| format!("{p};")).collect();
    let classed = !privates.is_empty();
    if flags & SUPER_CALL != 0 {
        Some((format!("(class extends Object{{{decl}constructor(){{"), "\n}})"))
    } else if flags & FIELD_INIT != 0 {
        Some((format!("(class{{{decl}m=()=>{{"), "\n}})"))
    } else if flags & SUPER_PROPERTY != 0 {
        if classed {
            Some((format!("(class{{{decl}m(){{"), "\n}})"))
        } else {
            Some(("({m(){".to_string(), "\n}})"))
        }
    } else if flags & NEW_TARGET != 0 {
        if classed {
            Some((format!("(class{{{decl}m(){{"), "\n}})"))
        } else {
            Some(("(function(){".to_string(), "\n})"))
        }
    } else if classed {
        Some((format!("(class{{{decl}static{{"), "\n}})"))
    } else {
        None
    }
}

fn body_of<'a, 'b>(program: &'b Program<'a>) -> Option<(&'b [Directive<'a>], &'b [Statement<'a>])> {
    let Some(Statement::ExpressionStatement(e)) = program.body.first() else {
        return None;
    };
    let Expression::ParenthesizedExpression(p) = &e.expression else {
        return None;
    };
    let of_body = |b: Option<&'b FunctionBody<'a>>| b.map(|b| (&b.directives[..], &b.statements[..]));
    match &p.expression {
        Expression::FunctionExpression(f) => of_body(f.body.as_deref()),
        Expression::ObjectExpression(o) => match o.properties.first() {
            Some(ObjectPropertyKind::MethodProperty(m)) => of_body(m.value.body.as_deref()),
            _ => None,
        },
        Expression::ClassExpression(c) => c.body.body.iter().find_map(|el| match el {
            ClassElement::MethodDefinition(m) => Some(of_body(m.value.body.as_deref())),
            ClassElement::StaticBlock(b) => Some(Some((&[][..], &b.body[..]))),
            ClassElement::PropertyDefinition(d) => match &d.value {
                Some(Expression::ArrowFunctionExpression(a)) => match &a.body {
                    ArrowFunctionBody::FunctionBody(b) => Some(of_body(Some(&**b))),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        })?,
        _ => None,
    }
}

fn has_return(stmts: &[Statement<'_>]) -> bool {
    stmts.iter().any(stmt_returns)
}

fn stmt_returns(s: &Statement<'_>) -> bool {
    match s {
        Statement::ReturnStatement(_) => true,
        Statement::BlockStatement(b) => has_return(&b.body),
        Statement::IfStatement(i) => stmt_returns(&i.consequent) || i.alternate.as_ref().is_some_and(stmt_returns),
        Statement::ForStatement(f) => stmt_returns(&f.body),
        Statement::ForInStatement(f) => stmt_returns(&f.body),
        Statement::ForOfStatement(f) => stmt_returns(&f.body),
        Statement::WhileStatement(w) => stmt_returns(&w.body),
        Statement::DoWhileStatement(w) => stmt_returns(&w.body),
        Statement::LabeledStatement(l) => stmt_returns(&l.body),
        Statement::WithStatement(w) => stmt_returns(&w.body),
        Statement::TryStatement(t) => {
            has_return(&t.block.body)
                || t.handler.as_ref().is_some_and(|h| has_return(&h.body.body))
                || t.finalizer.as_ref().is_some_and(|f| has_return(&f.body))
        }
        Statement::SwitchStatement(sw) => sw.cases.iter().any(|c| has_return(&c.consequent)),
        _ => false,
    }
}

pub fn compile_eval(source: &str, origin: Rc<str>, flags: u32, privates: &[String]) -> CResult<Rc<FuncCode>> {
    let masked;
    let source = if source.starts_with("#!") {
        masked = format!("//{}", &source[2..]);
        masked.as_str()
    } else {
        source
    };
    let strict_context = flags & STRICT != 0;
    let wrap = wrapper(flags, privates);
    let class_wrapped = !privates.is_empty() && wrap.is_some();
    let text = match &wrap {
        Some((open, close)) => {
            let directive = if strict_context && !class_wrapped { "\"use strict\";" } else { "" };
            format!("{open}{directive}{source}{close}")
        }
        None if strict_context => format!("\"use strict\";{source}"),
        None => source.to_string(),
    };
    let injected = strict_context && !class_wrapped;
    let allocator = Allocator::default();
    let options = ParseOptions { parse_regular_expression: true, ..ParseOptions::default() };
    let ret = Parser::new(&allocator, &text, SourceType::default().with_script(true)).with_options(options).parse();
    if ret.fatal_error || ret.diagnostics.has_errors() {
        let msg = ret.diagnostics.iter().next().map(|d| d.to_string()).unwrap_or_else(|| "parse error".into());
        return fail(format!("SyntaxError: {msg}"));
    }
    let semantic = SemanticBuilder::new().with_check_syntax_error(true).build(&ret.program);
    if let Some(d) = semantic.diagnostics.first() {
        return fail(format!("SyntaxError: {d}"));
    }
    let (directives, statements): (&[Directive<'_>], &[Statement<'_>]) = if wrap.is_some() {
        match body_of(&ret.program) {
            Some(b) => b,
            None => return fail("SyntaxError: invalid eval wrapper"),
        }
    } else {
        (&ret.program.directives, &ret.program.body)
    };
    if wrap.is_some() && has_return(statements) {
        return fail("SyntaxError: Illegal return statement");
    }
    let mut c = Compiler { src: &text, src_rc: Rc::from(text.as_str()), fns: Vec::new(), origin, module: None, lines: crate::srcpos::LineMap::new(&text), selfhost: false };
    c.eval_program(directives, usize::from(injected), statements, flags)
}

impl<'s> Compiler<'s> {
    fn eval_program(
        &mut self,
        directives: &[Directive<'_>],
        skip: usize,
        body: &[Statement<'_>],
        flags: u32,
    ) -> CResult<Rc<FuncCode>> {
        let strict = flags & STRICT != 0 || has_use_strict(directives);
        let mut st = FnState::new(ClosureKind::Normal, strict, true);
        st.is_eval = true;
        st.eval_flags = flags;
        st.span = (0, self.src.len() as u32);
        self.fns.push(st);

        let mut vars = Vec::new();
        for s in body {
            collect_vars(s, &mut vars);
        }
        let mut seen = rustc_hash::FxHashSet::default();
        vars.retain(|v| seen.insert(v.clone()));
        let mut hoisted = Vec::new();
        if !strict {
            let mut annexb = AnnexB::default();
            collect_annexb(body, &[], &mut annexb);
            hoisted = annexb.names.iter().filter(|n| !vars.contains(*n)).cloned().collect();
            self.f().annexb = annexb.names;
            self.f().annexb_spans = annexb.spans;
        }
        let funcs = function_decls(body);
        let func_names: Vec<JsStr> = funcs.iter().filter_map(|f| f.id.as_ref().map(|i| name_of(i.name.as_str()))).collect();
        let mut lex = Vec::new();
        collect_lexicals(body, false, &mut lex);
        if flags & PARAMETERS != 0 && !strict && vars.iter().chain(func_names.iter()).any(|v| v.to_rust() == "arguments") {
            return fail("SyntaxError: Identifier 'arguments' has already been declared");
        }

        if strict {
            let mut inner = vars.clone();
            inner.extend(func_names.iter().cloned());
            self.push_block_scope(&lex, &inner);
            for f in funcs {
                if let Some(id) = &f.id {
                    self.function_closure(f, None)?;
                    self.store_name(&name_of(id.name.as_str()), true);
                }
            }
        } else {
            for v in func_names.iter() {
                let i = self.str_idx(v);
                self.emit(Op::CheckEvalFunc(i));
            }
            for v in vars.iter().filter(|v| !func_names.contains(*v)) {
                let i = self.str_idx(v);
                self.emit(Op::CheckEvalVar(i));
            }
            for v in vars.iter().chain(func_names.iter()) {
                let i = self.str_idx(v);
                self.emit(Op::DeclareEvalVar(i));
            }
            for v in hoisted.iter().filter(|n| !func_names.contains(*n)) {
                let i = self.str_idx(v);
                self.emit(Op::DeclareEvalHoist(i));
            }
            self.push_block_scope(&lex, &[]);
            for f in funcs {
                if let Some(id) = &f.id {
                    self.function_closure(f, None)?;
                    let i = self.str_idx(&name_of(id.name.as_str()));
                    self.emit(Op::DeclareEvalFunc(i));
                }
            }
        }
        for d in directives.iter().skip(skip) {
            let i = self.str_idx(&super::jsstr(d.expression.value));
            self.emit(Op::Str(i));
            self.emit(Op::StashRet);
        }
        for s in body {
            self.stmt(s)?;
        }
        self.emit(Op::Undefined);
        self.emit(Op::Return);
        Ok(self.finish_fn())
    }
}
