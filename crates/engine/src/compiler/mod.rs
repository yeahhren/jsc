mod class;
mod dispose;
mod eval;
mod expr;
mod func;
mod module;
mod pattern;
mod scope;
mod stmt;
mod tail;

use crate::bytecode::{FuncCode, Op, ScopeLayout, Template};
use crate::object::ClosureKind;
use crate::string::JsStr;
use oxc_allocator::Allocator;
use oxc_ast::ast::Program;
use oxc_parser::{ParseOptions, Parser};
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;
use rustc_hash::FxHashMap;
use std::rc::Rc;

pub use scope::Res;

pub use crate::features::CompileError;

pub type CResult<T> = Result<T, CompileError>;

pub fn jsstr(s: oxc_str::JSStr<'_>) -> JsStr {
    JsStr::new(s.encode_utf16().collect())
}

pub fn fail<T>(msg: impl Into<String>) -> CResult<T> {
    Err(CompileError(msg.into()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ScopeKind {
    Function,
    Block,
    With,
}

pub struct Scope {
    pub names: Vec<JsStr>,
    pub tdz: Vec<bool>,
    pub konst: Vec<bool>,
    pub fname: Option<usize>,
    pub kind: ScopeKind,
}

impl Scope {
    pub fn new(kind: ScopeKind) -> Scope {
        Scope { names: Vec::new(), tdz: Vec::new(), konst: Vec::new(), fname: None, kind }
    }

    pub fn find(&self, name: &JsStr) -> Option<usize> {
        self.names.iter().rposition(|n| n == name)
    }

    pub fn add(&mut self, name: JsStr, tdz: bool, konst: bool) -> usize {
        if let Some(i) = self.find(&name) {
            return i;
        }
        self.names.push(name);
        self.tdz.push(tdz);
        self.konst.push(konst);
        self.names.len() - 1
    }

    pub fn layout(&self) -> Rc<ScopeLayout> {
        let konst: Vec<u8> = self
            .konst
            .iter()
            .enumerate()
            .map(|(i, k)| if self.fname == Some(i) { 2 } else { u8::from(*k) })
            .collect();
        match self.kind {
            ScopeKind::Function => ScopeLayout::function(self.names.clone(), self.tdz.clone(), konst),
            _ => ScopeLayout::new(self.names.clone(), self.tdz.clone(), konst),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    Loop,
    Switch,
    Block,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Cleanup {
    None,
    IterClose,
    Pop,
}

pub enum Ctl {
    Scope,
    Handler,
    Finally { sites: Vec<usize> },
    FinallyBody { saved: bool },
    Target { labels: Vec<JsStr>, breaks: Vec<usize>, continues: Vec<usize>, kind: TargetKind, cleanup: Cleanup },
}

pub struct FnState {
    pub ops: Vec<Op>,
    pub strs: Vec<JsStr>,
    pub str_map: FxHashMap<JsStr, u32>,
    pub funcs: Vec<Rc<FuncCode>>,
    pub layouts: Vec<Rc<ScopeLayout>>,
    pub templates: Vec<Template>,
    pub scopes: Vec<Scope>,
    pub ctl: Vec<Ctl>,
    pub kind: ClosureKind,
    pub strict: bool,
    pub is_script: bool,
    pub pending_labels: Vec<JsStr>,
    pub name: JsStr,
    pub param_count: u32,
    pub span: (u32, u32),
    pub has_fields: bool,
    pub derived: bool,
    pub args_placeholder: Option<usize>,
    pub self_slot: Option<u32>,
    pub annexb: Vec<JsStr>,
    pub annexb_spans: Vec<u32>,
    pub is_module: bool,
    pub imports: FxHashMap<JsStr, u32>,
    pub is_eval: bool,
    pub sloppy_eval: bool,
    pub eval_flags: u32,
    pub in_params: bool,
    pub field_init: bool,
    pub param_slots: Vec<u32>,
    pub simple_params: bool,
    pub var_scope: usize,
    pub positions: Vec<(u32, u32, u32)>,
}

impl FnState {
    pub fn new(kind: ClosureKind, strict: bool, is_script: bool) -> FnState {
        FnState {
            ops: Vec::new(),
            strs: Vec::new(),
            str_map: FxHashMap::default(),
            funcs: Vec::new(),
            layouts: Vec::new(),
            templates: Vec::new(),
            scopes: Vec::new(),
            ctl: Vec::new(),
            kind,
            strict,
            is_script,
            pending_labels: Vec::new(),
            name: JsStr::empty(),
            param_count: 0,
            span: (0, 0),
            has_fields: false,
            derived: false,
            args_placeholder: None,
            self_slot: None,
            annexb: Vec::new(),
            annexb_spans: Vec::new(),
            is_module: false,
            imports: FxHashMap::default(),
            is_eval: false,
            sloppy_eval: false,
            eval_flags: 0,
            in_params: false,
            field_init: false,
            param_slots: Vec::new(),
            simple_params: true,
            var_scope: 0,
            positions: Vec::new(),
        }
    }

    pub fn is_arrow(&self) -> bool {
        matches!(self.kind, ClosureKind::Arrow | ClosureKind::AsyncArrow)
    }

    pub fn is_async(&self) -> bool {
        matches!(self.kind, ClosureKind::Async | ClosureKind::AsyncArrow | ClosureKind::AsyncGenerator)
    }

    pub fn is_generator(&self) -> bool {
        matches!(self.kind, ClosureKind::Generator | ClosureKind::AsyncGenerator)
    }
}

pub struct Compiler<'s> {
    pub src: &'s str,
    pub src_rc: Rc<str>,
    pub fns: Vec<FnState>,
    pub origin: Rc<str>,
    pub module: Option<module::Info>,
    pub lines: crate::srcpos::LineMap,
    pub selfhost: bool,
}

impl<'s> Compiler<'s> {
    pub fn f(&mut self) -> &mut FnState {
        self.fns.last_mut().expect("function state")
    }

    pub fn emit(&mut self, op: Op) -> usize {
        let f = self.f();
        f.ops.push(op);
        f.ops.len() - 1
    }

    pub fn mark(&mut self, offset: u32) {
        let (line, col) = self.lines.locate(self.src, offset);
        let f = self.f();
        let pc = f.ops.len() as u32;
        match f.positions.last_mut() {
            Some(last) if last.0 == pc => {
                last.1 = line;
                last.2 = col;
            }
            Some(last) if last.1 == line && last.2 == col => {}
            _ => f.positions.push((pc, line, col)),
        }
    }

    pub fn here(&mut self) -> usize {
        self.f().ops.len()
    }

    pub fn str_idx(&mut self, s: &JsStr) -> u32 {
        let f = self.f();
        if let Some(&i) = f.str_map.get(s) {
            return i;
        }
        let i = f.strs.len() as u32;
        f.strs.push(s.clone().atomize());
        f.str_map.insert(s.clone(), i);
        i
    }

    pub fn name_idx(&mut self, s: &str) -> u32 {
        self.str_idx(&JsStr::from(s))
    }

    pub fn patch_to(&mut self, at: usize, target: usize) {
        let t = target as u32;
        let op = &mut self.f().ops[at];
        match op {
            Op::Jump(x)
            | Op::JumpIfFalse(x)
            | Op::JumpIfTrue(x)
            | Op::JumpIfFalseKeep(x)
            | Op::JumpIfTrueKeep(x)
            | Op::JumpIfNotNullishKeep(x)
            | Op::JumpIfNotUndefinedKeep(x)
            | Op::OptJump(x)
            | Op::OptJumpCall(x)
            | Op::TryStart(x)
            | Op::Gosub(x)
            | Op::ForOfNext(x)
            | Op::ForAwaitResult(x)
            | Op::ForInNext(x) => *x = t,
            other => panic!("cannot patch {other:?}"),
        }
    }

    pub fn patch(&mut self, at: usize) {
        let here = self.here();
        self.patch_to(at, here);
    }

    pub fn add_layout(&mut self, l: Rc<ScopeLayout>) -> u32 {
        let f = self.f();
        f.layouts.push(l);
        (f.layouts.len() - 1) as u32
    }
}

pub fn compile_script(source: &str) -> CResult<Rc<FuncCode>> {
    compile_script_in(source, Rc::from(""))
}

pub use eval::compile_eval;
pub use module::compile_module;

pub fn compile_script_in(source: &str, origin: Rc<str>) -> CResult<Rc<FuncCode>> {
    compile_script_with(source, origin, false)
}

pub fn compile_selfhost() -> CResult<Rc<FuncCode>> {
    let source = crate::tni::selfhost_source();
    let allocator = Allocator::default();
    let ret = Parser::new(&allocator, source, SourceType::default().with_script(true)).parse();
    if ret.fatal_error || ret.diagnostics.has_errors() {
        let msg = ret.diagnostics.iter().next().map(|d| d.to_string()).unwrap_or_else(|| "parse error".into());
        return fail(format!("SyntaxError: selfhost: {msg}"));
    }
    let origin: Rc<str> = Rc::from(crate::tni::SELFHOST_ORIGIN);
    let mut c = Compiler { src: source, src_rc: Rc::from(source), fns: Vec::new(), origin, module: None, lines: crate::srcpos::LineMap::new(source), selfhost: true };
    let root = c.program(&ret.program, false)?;
    match root.funcs.first() {
        Some(f) => Ok(f.clone()),
        None => fail("SyntaxError: selfhost: no entry function"),
    }
}

pub fn compile_script_with(source: &str, origin: Rc<str>, selfhost: bool) -> CResult<Rc<FuncCode>> {
    let allocator = Allocator::default();
    let options = ParseOptions { parse_regular_expression: true, ..ParseOptions::default() };
    let ret = Parser::new(&allocator, source, SourceType::default().with_script(true)).with_options(options).parse();
    if ret.fatal_error || ret.diagnostics.has_errors() {
        let msg = ret.diagnostics.iter().next().map(|d| d.to_string()).unwrap_or_else(|| "parse error".into());
        return fail(format!("SyntaxError: {msg}"));
    }
    let semantic = SemanticBuilder::new().with_check_syntax_error(true).build(&ret.program);
    if let Some(d) = semantic.diagnostics.first() {
        return fail(format!("SyntaxError: {d}"));
    }
    let mut c = Compiler { src: source, src_rc: Rc::from(source), fns: Vec::new(), origin, module: None, lines: crate::srcpos::LineMap::new(source), selfhost: false };
    let code = c.program(&ret.program, selfhost)?;
    crate::aot::on_compiled(&code);
    Ok(code)
}

impl<'s> Compiler<'s> {
    fn program(&mut self, p: &Program<'_>, inject: bool) -> CResult<Rc<FuncCode>> {
        let strict = p.directives.iter().any(|d| d.directive.as_str() == "use strict");
        let mut st = FnState::new(ClosureKind::Normal, strict, true);
        st.name = JsStr::empty();
        st.span = (p.span.start, p.span.end);
        self.fns.push(st);
        if inject {
            let code = compile_selfhost()?;
            let f = self.f();
            f.funcs.push(code);
            let idx = (f.funcs.len() - 1) as u32;
            self.emit(Op::Closure(idx));
            self.emit(Op::Undefined);
            self.emit(Op::Call(0));
            self.emit(Op::Pop);
        }
        self.script_prologue(&p.body)?;
        for s in p.body.iter() {
            self.stmt(s)?;
        }
        self.emit(Op::Undefined);
        self.emit(Op::Return);
        Ok(self.finish_fn())
    }
}

static HOOKS: crate::features::CompileTable = crate::features::CompileTable {
    script: compile_script_in,
    module: compile_module,
    eval: compile_eval,
};

pub fn register() {
    crate::features::register_compile("compile", &HOOKS);
}

#[no_mangle]
pub extern "C" fn ov_feature_compile() {
    register();
}

