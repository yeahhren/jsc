mod builtins;
mod decls;
mod expr;
mod inspect;
mod stmt;

use crate::mir::*;
use crate::types::*;
use oxc_ast::ast::*;
use overture_fast::fxmap::{HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct Diag {
    pub msg: String,
    pub pos: u32,
}
pub type R<T> = Result<T, Diag>;

pub(crate) fn err<T>(pos: u32, msg: impl Into<String>) -> R<T> {
    Err(Diag { msg: msg.into(), pos })
}

pub fn mty_of(t: &Ty) -> Option<MTy> {
    match t {
        Ty::Num => Some(MTy::F64),
        Ty::Bool => Some(MTy::I8),
        Ty::Str | Ty::Array(_) | Ty::Class(_) | Ty::Nullable(_) | Ty::Null => Some(MTy::Rc),
        Ty::Func(_) => Some(MTy::Ptr),
        Ty::Void => None,
    }
}

#[derive(Clone, Debug)]
pub struct Val {
    pub v: V,
    pub ty: Ty,

    pub own: bool,
}

#[derive(Clone, Debug)]
pub enum Loc {
    Reg(V),
    Global(GlobalId),
    ConstNum(f64),
    ConstBool(bool),
}

#[derive(Clone, Debug)]
pub struct Var {
    pub loc: Loc,
    pub ty: Ty,
    pub id: usize,
    pub mutable: bool,
}

#[derive(Default)]
pub struct Scope {
    pub vars: HashMap<String, Var>,

    pub owned: Vec<(V, bool)>,
    pub narrow_snapshot: HashSet<usize>,
}

pub struct LoopCtx {
    pub brk: Bb,

    pub cont: Option<Bb>,
    pub depth: usize,
}

pub struct FnCtx {
    pub f: Func,
    pub cur: Bb,
    pub scopes: Vec<Scope>,
    pub temps: Vec<(V, bool)>,
    pub loops: Vec<LoopCtx>,
    pub ret_ty: Option<Ty>,
    pub ret_null_pending: bool,
    pub narrowed: HashSet<usize>,
    pub this: Option<(Var, ClassId)>,
    pub is_main: bool,
}

impl FnCtx {
    pub fn new(name: &str) -> FnCtx {
        FnCtx {
            f: Func::new(name),
            cur: 0,
            scopes: vec![Scope::default()],
            temps: vec![],
            loops: vec![],
            ret_ty: None,
            ret_null_pending: false,
            narrowed: HashSet::default(),
            this: None,
            is_main: false,
        }
    }
}

#[derive(Clone, Copy)]
pub enum FnSrc<'r, 'a> {
    Decl(&'r Function<'a>),
    Arrow(&'r ArrowFunctionExpression<'a>),

    Synth,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FnState {
    Declared,
    InProgress,
    Done,
}

pub struct FnSlot<'r, 'a> {
    pub name: String,
    pub src: FnSrc<'r, 'a>,
    pub this_class: Option<ClassId>,
    pub params: Vec<(String, Ty)>,
    pub ret: Option<Ty>,
    pub state: FnState,
    pub is_ctor: bool,
    pub exported: bool,
}

pub struct ClassSrc<'r, 'a> {
    pub id: ClassId,
    pub decl: Option<&'r Class<'a>>,
}

pub enum TypeDef<'r, 'a> {
    Class(ClassId),
    Alias(&'r TSType<'a>),
}

pub struct Lowerer<'r, 'a> {
    pub src: &'r str,
    pub classes: Vec<ClassInfo>,
    pub class_srcs: Vec<ClassSrc<'r, 'a>>,
    pub type_names: HashMap<String, TypeDef<'r, 'a>>,
    pub funcs: Vec<FnSlot<'r, 'a>>,
    pub func_names: HashMap<String, Fid>,
    pub out_funcs: Vec<Option<Func>>,
    pub globals: Vec<Global>,
    pub global_scope: HashMap<String, Var>,
    pub strings: Vec<String>,
    pub string_ids: HashMap<String, u32>,
    pub f: FnCtx,
    pub next_var_id: usize,
    pub inspect_fns: HashMap<String, Fid>,
    pub anon_records: HashMap<String, ClassId>,
    pub arrow_count: usize,

    pub rc_globals: Vec<GlobalId>,

    pub fn_referenced: HashSet<String>,
}

impl<'r, 'a> Lowerer<'r, 'a> {
    pub fn new(src: &'r str) -> Self {
        Lowerer {
            src,
            classes: vec![],
            class_srcs: vec![],
            type_names: HashMap::default(),
            funcs: vec![],
            func_names: HashMap::default(),
            out_funcs: vec![],
            globals: vec![],
            global_scope: HashMap::default(),
            strings: vec![],
            string_ids: HashMap::default(),
            f: FnCtx::new("__main"),
            next_var_id: 0,
            inspect_fns: HashMap::default(),
            anon_records: HashMap::default(),
            arrow_count: 0,
            rc_globals: vec![],
            fn_referenced: HashSet::default(),
        }
    }

    pub fn emit(&mut self, i: Inst) {
        let b = self.f.cur as usize;
        self.f.f.blocks[b].insts.push(i);
    }
    pub fn terminate(&mut self, t: Term) {
        let b = self.f.cur as usize;
        self.f.f.blocks[b].term = t;
    }
    pub fn new_block(&mut self) -> Bb {
        self.f.f.new_block()
    }
    pub fn switch_to(&mut self, b: Bb) {
        self.f.cur = b;
    }

    pub fn terminate_and_continue_dead(&mut self, t: Term) {
        self.terminate(t);
        let b = self.new_block();
        self.switch_to(b);
    }
    pub fn vreg(&mut self, m: MTy) -> V {
        self.f.f.new_v(m)
    }
    pub fn vreg_for(&mut self, t: &Ty) -> V {
        self.vreg(mty_of(t).expect("void has no vreg"))
    }

    pub fn num(&mut self, x: f64) -> Val {
        let v = self.vreg(MTy::F64);
        self.emit(Inst::F64(v, x));
        Val { v, ty: Ty::Num, own: false }
    }
    pub fn boolean(&mut self, x: bool) -> Val {
        let v = self.vreg(MTy::I8);
        self.emit(Inst::Bool(v, x));
        Val { v, ty: Ty::Bool, own: false }
    }
    pub fn int(&mut self, m: MTy, x: i64) -> V {
        let v = self.vreg(m);
        self.emit(Inst::Int(v, x));
        v
    }
    pub fn null(&mut self) -> Val {
        let v = self.vreg(MTy::Rc);
        self.emit(Inst::Null(v));
        Val { v, ty: Ty::Null, own: false }
    }
    pub fn intern(&mut self, s: &str) -> u32 {
        if let Some(&i) = self.string_ids.get(s) {
            return i;
        }
        let i = self.strings.len() as u32;
        self.strings.push(s.to_string());
        self.string_ids.insert(s.to_string(), i);
        i
    }
    pub fn str_const(&mut self, s: &str) -> Val {
        let id = self.intern(s);
        let v = self.vreg(MTy::Rc);
        self.emit(Inst::Str(v, id));
        Val { v, ty: Ty::Str, own: false }
    }

    pub fn rt(&mut self, name: &'static str, args: &[V]) -> Option<V> {
        let sig = crate::rtabi::lookup(name);
        let d = sig.ret.map(|m| self.vreg(m));
        self.emit(Inst::CallRt(d, name, args.to_vec()));
        d
    }
    pub fn rt_val(&mut self, name: &'static str, args: &[V], ty: Ty) -> Val {
        let v = self.rt(name, args).expect("rt fn returns value");
        self.owned_result(v, ty)
    }

    pub fn owned_result(&mut self, v: V, ty: Ty) -> Val {
        if ty.is_rc() {
            self.f.temps.push((v, ty.is_nullable()));
            Val { v, ty, own: true }
        } else {
            Val { v, ty, own: false }
        }
    }

    pub fn consume(&mut self, val: &Val) -> V {
        if !val.ty.is_rc() {
            return val.v;
        }
        let nullable = val.ty.is_nullable() || val.ty == Ty::Null;
        if val.own {
            if let Some(i) = self.f.temps.iter().rposition(|(v, _)| *v == val.v) {
                self.f.temps.remove(i);
            }
        } else if val.ty != Ty::Null {
            self.emit(Inst::Retain(val.v, nullable));
        }
        val.v
    }

    pub fn release_temps(&mut self, mark: usize) {
        while self.f.temps.len() > mark {
            let (v, n) = self.f.temps.pop().unwrap();
            self.emit(Inst::Release(v, n));
        }
    }

    pub fn push_scope(&mut self) {
        let snap = self.f.narrowed.clone();
        self.f.scopes.push(Scope { narrow_snapshot: snap, ..Default::default() });
    }
    pub fn pop_scope(&mut self) {
        let sc = self.f.scopes.pop().unwrap();
        for (v, n) in sc.owned.iter().rev() {
            self.emit(Inst::Release(*v, *n));
        }
        self.f.narrowed = sc.narrow_snapshot;
    }

    pub fn release_scopes_from(&mut self, depth: usize) {
        let owned: Vec<(V, bool)> = self.f.scopes[depth..]
            .iter()
            .rev()
            .flat_map(|s| s.owned.iter().rev().cloned().collect::<Vec<_>>())
            .collect();
        for (v, n) in owned {
            self.emit(Inst::Release(v, n));
        }
    }

    pub fn fresh_var_id(&mut self) -> usize {
        self.next_var_id += 1;
        self.next_var_id
    }

    pub fn declare_local(&mut self, name: &str, ty: Ty, v: V, mutable: bool) -> Var {
        self.f.f.is_var[v as usize] = true;
        if ty.is_rc() {
            self.f.scopes.last_mut().unwrap().owned.push((v, ty.is_nullable()));
        }
        let var = Var { loc: Loc::Reg(v), ty, id: self.fresh_var_id(), mutable };
        self.f.scopes.last_mut().unwrap().vars.insert(name.to_string(), var.clone());
        var
    }

    pub fn lookup_var(&self, name: &str) -> Option<Var> {
        for s in self.f.scopes.iter().rev() {
            if let Some(v) = s.vars.get(name) {
                return Some(v.clone());
            }
        }
        self.global_scope.get(name).cloned()
    }

    pub fn line_col(&self, pos: u32) -> (usize, usize) {
        let pos = (pos as usize).min(self.src.len());
        let before = &self.src[..pos];
        let line = before.bytes().filter(|b| *b == b'\n').count() + 1;
        let col = before.rfind('\n').map(|i| pos - i).unwrap_or(pos + 1);
        (line, col)
    }

    pub fn ty_name(&self, t: &Ty) -> String {
        t.display(&self.classes)
    }

    pub fn type_mismatch<T>(&self, pos: u32, want: &Ty, got: &Ty) -> R<T> {
        err(pos, format!("type `{}` is not assignable to type `{}`", self.ty_name(got), self.ty_name(want)))
    }

    pub fn ensure_lowered(&mut self, fid: Fid) -> R<()> {
        match self.funcs[fid as usize].state {
            FnState::Done => return Ok(()),
            FnState::InProgress => {
                if self.funcs[fid as usize].ret.is_none() {
                    return err(
                        0,
                        format!(
                            "recursive function `{}` needs an explicit return type annotation",
                            self.funcs[fid as usize].name
                        ),
                    );
                }
                return Ok(());
            }
            FnState::Declared => {}
        }
        self.funcs[fid as usize].state = FnState::InProgress;
        let name = self.funcs[fid as usize].name.clone();
        let saved = std::mem::replace(&mut self.f, FnCtx::new(&name));
        let res = self.lower_function_body(fid);
        let done = std::mem::replace(&mut self.f, saved);
        res?;
        let mut func = done.f;
        let slot = &mut self.funcs[fid as usize];
        func.exported = slot.exported;
        slot.state = FnState::Done;
        self.out_funcs[fid as usize] = Some(func);
        Ok(())
    }

    pub fn fn_ret(&self, fid: Fid) -> Ty {
        self.funcs[fid as usize].ret.clone().unwrap_or(Ty::Void)
    }

    pub fn finish(mut self, main: Func) -> Module {
        let mut funcs: Vec<Func> = vec![];
        for f in self.out_funcs.drain(..) {
            funcs.push(f.expect("function was never lowered"));
        }
        let main_id = funcs.len() as Fid;
        funcs.push(main);
        let layout_sig = self.classes.iter().map(|c| format!("{}:{:?};", c.name, c.fields)).collect::<String>();
        Module { funcs, strings: self.strings, globals: self.globals, main: main_id, layout_sig }
    }
}
