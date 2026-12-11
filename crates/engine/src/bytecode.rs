use crate::object::ClosureKind;
use crate::string::JsStr;
use std::cell::Cell;
use std::rc::Rc;

pub type NativeFn = unsafe extern "C" fn(*mut crate::vm::Vm, *mut crate::interp::Frame, u32) -> u32;

pub const MF_STATIC: u8 = 1;
pub const MF_GETTER: u8 = 2;
pub const MF_SETTER: u8 = 4;
pub const MF_PRIVATE: u8 = 8;

pub fn loop_value_below(ops: &[Op], try_pc: usize) -> usize {
    let iter_close = matches!(ops.get(try_pc), Some(Op::TryStart(t)) if matches!(ops.get(*t as usize), Some(Op::IterCloseSilent)));
    let after_step = try_pc > 0 && matches!(ops.get(try_pc - 1), Some(Op::ForOfNext(_) | Op::ForAwaitResult(_)));
    usize::from(iter_close && after_step)
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum Op {
    Undefined,
    Null,
    True,
    False,
    Empty,
    Num(f64),
    BigInt(u32),
    Str(u32),
    Pop,
    Dup,
    Dup2,
    Swap,
    Rot3,
    Rot4,
    Bury(u32),
    SuperBase,
    GetVar(u32, u32),
    SetVar(u32, u32),
    InitVar(u32, u32),
    ThrowConstAssign(u32),
    GetGlobal(u32),
    TypeofGlobal(u32),
    SetGlobal(u32),
    DeclareGlobalLex(u32, bool),
    InitGlobalLex(u32),
    CheckGlobalLex(u32),
    CheckGlobalVar(u32),
    CheckGlobalFunc(u32),
    DeclareGlobalVar(u32),
    DeclareGlobalFunc(u32),
    CheckEvalVar(u32),
    CheckEvalFunc(u32),
    DeclareEvalVar(u32),
    DeclareEvalFunc(u32),
    DeclareEvalHoist(u32),
    SetEvalVar(u32),
    GetName(u32),
    SetName(u32),
    TypeofName(u32),
    ResolveName(u32),
    GetNameRef(u32),
    HolderThis,
    SetNameRef(u32, bool),
    DeleteName(u32),
    PushScope(u32),
    PopScope,
    CopyScope,
    PushWith,
    GetProp(u32),
    SetProp(u32),
    GetElem,
    SetElem,
    DeleteProp(u32),
    DeleteElem,
    GetSuperProp(u32),
    GetSuperElem,
    SetSuperProp(u32),
    SetSuperElem,
    GetPrivate,
    SetPrivate,
    HasPrivate,
    DefinePrivate,
    NewPrivateName(u32),
    BindThis(u32, u32),
    InitFields,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Exp,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    UShr,
    Eq,
    Ne,
    StrictEq,
    StrictNe,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    InstanceOf,
    Neg,
    Plus,
    Not,
    BitNot,
    Typeof,
    Inc,
    Dec,
    ToNumeric,
    ToPropertyKey,
    ToPropertyKeyOf,
    ToStr,
    Concat(u32),
    Jump(u32),
    JumpIfFalse(u32),
    JumpIfTrue(u32),
    JumpIfFalseKeep(u32),
    JumpIfTrueKeep(u32),
    JumpIfNotNullishKeep(u32),
    JumpIfNotUndefinedKeep(u32),
    GuardCall(u32, u32, u32),
    GuardFn(u32, u32),
    GuardProp(u32, u32),
    GuardAcc(u32, u32),
    GetVarEnv(u32, u32, u32),
    SetVarEnv(u32, u32, u32),
    OptJump(u32),
    OptJumpCall(u32),
    Call(u32),
    TailCall(u32),
    CallSpread,
    New(u32),
    NewSpread,
    SuperCall(u32),
    SuperCallSpread,
    DirectEval(u32, u32),
    TailDirectEval(u32, u32),
    DirectEvalSpread(u32),
    Return,
    StashRet,
    UnstashRet,
    Throw,
    ThrowSuperReference,
    RegExp(u32, u32),
    NewObject,
    NewArray,
    ArrayPush,
    ArrayHole,
    ArraySpread,
    InitProp(u32),
    InitElem,
    InitGetter(u32),
    InitSetter(u32),
    InitGetterElem,
    InitSetterElem,
    InitProto,
    ObjectSpread,
    CopyRest(u32),
    Closure(u32),
    SetHome(u8),
    Pick(u32),
    IterNextValue,
    IterRest,
    IterNextValueAt(u32),
    IterRestAt(u32),
    SetFunctionName(u32),
    SetFunctionNameElem,
    TemplateObject(u32),
    GetArg(u32),
    GetRestArgs(u32),
    CreateArguments,
    TryStart(u32),
    TryEnd,
    Gosub(u32),
    Ret,
    GetIterator,
    GetAsyncIterator,
    ForOfNext(u32),
    ForAwaitNext,
    ForAwaitResult(u32),
    IterClose,
    IterCloseSilent,
    ForInStart,
    ForInNext(u32),
    Yield,
    YieldDelegate,
    Await,
    GeneratorStart,
    LoadThis,
    CheckObjectCoercible,
    CheckThisInit,
    ClassCreate(u32),
    AddField(u8),
    DefineStaticField(u8),
    RunStaticBlock,
    DefineMethod(u32, u8),
    DefineMethodElem(u8),
    DefinePrivateMethod(u8),
    AddDisposable(bool),
    Dispose(bool, bool),
    GetImport(u32),
    ImportMeta,
    DynamicImport,
    DynamicImportDefer,
    DynamicImportSource,
    Debugger,
    Nop,
    HofGuard(u32, u32),
    HofElem(u32),
    VecLoop(u32, u32),
    NewArrayCap,
    Tni(u32, u32),
    ArgCount,
    ArrayPushPriv,
    HasProp(u32),
}

impl Op {
    #[inline]
    pub fn prop_site(&self) -> bool {
        matches!(self, Op::GetProp(_) | Op::SetProp(_) | Op::InitProp(_) | Op::HasProp(_) | Op::In)
    }
}

#[derive(Clone, Debug)]
pub struct Handler {
    pub target: u32,
}

#[derive(Debug)]
pub struct ScopeLayout {
    pub konst: Vec<u8>,
    pub names: Vec<JsStr>,
    pub tdz: Vec<bool>,
    pub var_scope: bool,
}

pub fn perm_strs(v: &[JsStr]) {
    for s in v {
        crate::gc::root::perm(s.word());
    }
}

impl ScopeLayout {
    pub fn new(names: Vec<JsStr>, tdz: Vec<bool>, konst: Vec<u8>) -> Rc<ScopeLayout> {
        perm_strs(&names);
        Rc::new(ScopeLayout { names, tdz, konst, var_scope: false })
    }

    pub fn konst_at(&self, i: usize) -> u8 {
        self.konst.get(i).copied().unwrap_or(0)
    }

    pub fn function(names: Vec<JsStr>, tdz: Vec<bool>, konst: Vec<u8>) -> Rc<ScopeLayout> {
        perm_strs(&names);
        Rc::new(ScopeLayout { names, tdz, konst, var_scope: true })
    }
}

impl ScopeLayout {
    pub fn empty() -> Rc<ScopeLayout> {
        Rc::new(ScopeLayout { names: Vec::new(), tdz: Vec::new(), konst: Vec::new(), var_scope: false })
    }
}

#[derive(Debug)]
pub struct FuncCode {
    pub name: JsStr,
    pub ops: Vec<Op>,
    pub strs: Vec<JsStr>,
    pub funcs: Vec<Rc<FuncCode>>,
    pub layouts: Vec<Rc<ScopeLayout>>,
    pub templates: Vec<Template>,
    pub kind: ClosureKind,
    pub strict: bool,
    pub param_count: u32,
    pub fn_layout: Rc<ScopeLayout>,
    pub source: Rc<str>,
    pub span: (u32, u32),
    pub is_class_constructor: bool,
    pub has_fields: bool,
    pub this_slot: Option<u32>,
    pub new_target_slot: Option<u32>,
    pub home_slot: Option<u32>,
    pub func_slot: Option<u32>,
    pub args_slot: Option<u32>,
    pub param_slots: Vec<u32>,
    pub simple_params: bool,
    pub self_slot: Option<u32>,
    pub positions: Vec<(u32, u32, u32)>,
    pub inl: Vec<InlRow>,
    pub origin: Rc<str>,
    pub native: Cell<Option<NativeFn>>,
    pub fast: Cell<Option<crate::fast::FastFn>>,
    pub resume: Cell<Option<crate::fast::FastFn>>,
    pub num: Cell<usize>,
    pub ctor_cap: Cell<u8>,
    pub hot: Cell<usize>,
    pub selfhost: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InlRow {
    pub pc: u32,
    pub fi: u32,
    pub line: u32,
    pub col: u32,
    pub site: u32,
}

impl FuncCode {
    pub fn perm_strs(&self) {
        crate::gc::root::perm(self.name.word());
        perm_strs(&self.strs);
        for t in &self.templates {
            perm_strs(&t.raw);
            for c in t.cooked.iter().flatten() {
                crate::gc::root::perm(c.word());
            }
        }
        for l in &self.layouts {
            perm_strs(&l.names);
        }
        perm_strs(&self.fn_layout.names);
    }

    pub fn inl_at(&self, pc: usize) -> Option<&InlRow> {
        let i = self.inl.binary_search_by_key(&(pc as u32), |r| r.pc).ok()?;
        self.inl.get(i)
    }

    pub fn pos_at(&self, pc: usize) -> (u32, u32) {
        let p = &self.positions;
        match p.partition_point(|e| e.0 as usize <= pc).checked_sub(1) {
            Some(i) => (p[i].1, p[i].2),
            None => (0, 0),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Template {
    pub cooked: Vec<Option<JsStr>>,
    pub raw: Vec<JsStr>,
}
