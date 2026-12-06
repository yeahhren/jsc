use std::fmt::Write;

pub type V = u32;
pub type Bb = u32;
pub type Fid = u32;
pub type GlobalId = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MTy {
    F64,
    I8,
    I32,
    I64,

    Ptr,

    Rc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElemKind {
    Num,
    Ptr,
    Byte,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,

    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    UShr,

    And,
    Or,
    Xor,
    Min,
    Max,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,

    Not,
    BitNot,
    Sqrt,
    Floor,
    Ceil,
    Trunc,
    Abs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Debug)]
pub enum Inst {
    F64(V, f64),

    Int(V, i64),
    Bool(V, bool),
    Null(V),

    Str(V, u32),
    FuncAddr(V, Fid),
    Mov(V, V),
    Bin(V, BinOp, V, V),
    Un(V, UnOp, V),

    Cmp(V, CmpOp, V, V),
    Call(Option<V>, Fid, Vec<V>),
    CallInd(Option<V>, V, Vec<V>, Vec<MTy>, Option<MTy>),
    CallRt(Option<V>, &'static str, Vec<V>),

    Alloc(V, u32, u64),

    Load(V, V, i32),

    Store(V, i32, V),
    ArrNew(V, ElemKind, u32),

    ArrPush(V, V),
    ArrLen(V, V),

    ArrPop(V, V),

    ArrGet(V, V, V),

    ArrSet(V, V, V),
    Retain(V, bool),
    Release(V, bool),
    GlobalLoad(V, GlobalId),
    GlobalStore(GlobalId, V),

    NullCheck(V, u32),
}

#[derive(Clone, Debug)]
pub enum Term {
    Jump(Bb),
    Br(V, Bb, Bb),
    Ret(Option<V>),
    Unreachable,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub insts: Vec<Inst>,
    pub term: Term,
}

#[derive(Clone, Debug)]
pub struct Func {
    pub name: String,
    pub params: Vec<V>,
    pub ret: Option<MTy>,
    pub vtys: Vec<MTy>,

    pub is_var: Vec<bool>,
    pub blocks: Vec<Block>,
    pub exported: bool,
    pub inline_hint: bool,

    pub hash: u64,
}

#[derive(Clone, Debug)]
pub struct Global {
    pub name: String,
    pub mty: MTy,
}

#[derive(Clone, Debug, Default)]
pub struct Module {
    pub funcs: Vec<Func>,
    pub strings: Vec<String>,
    pub globals: Vec<Global>,
    pub main: Fid,

    pub layout_sig: String,
}

impl Func {
    pub fn new(name: &str) -> Func {
        Func {
            name: name.to_string(),
            params: vec![],
            ret: None,
            vtys: vec![],
            is_var: vec![],
            blocks: vec![Block { insts: vec![], term: Term::Unreachable }],
            exported: false,
            inline_hint: false,
            hash: 0,
        }
    }
    pub fn new_v(&mut self, t: MTy) -> V {
        self.vtys.push(t);
        self.is_var.push(false);
        (self.vtys.len() - 1) as V
    }
    pub fn new_block(&mut self) -> Bb {
        self.blocks.push(Block { insts: vec![], term: Term::Unreachable });
        (self.blocks.len() - 1) as Bb
    }
}

impl Inst {
    pub fn def(&self) -> Option<V> {
        use Inst::*;
        match self {
            F64(d, _)
            | Int(d, _)
            | Bool(d, _)
            | Null(d)
            | Str(d, _)
            | FuncAddr(d, _)
            | Mov(d, _)
            | Bin(d, ..)
            | Un(d, ..)
            | Cmp(d, ..)
            | Alloc(d, ..)
            | Load(d, ..)
            | ArrNew(d, ..)
            | ArrLen(d, _)
            | ArrPop(d, _)
            | ArrGet(d, ..)
            | GlobalLoad(d, _) => Some(*d),
            Call(d, ..) | CallInd(d, ..) | CallRt(d, ..) => *d,
            _ => None,
        }
    }
    pub fn uses(&self, mut f: impl FnMut(V)) {
        use Inst::*;
        match self {
            F64(..) | Int(..) | Bool(..) | Null(_) | Str(..) | FuncAddr(..) | Alloc(..) | ArrNew(..)
            | GlobalLoad(..) => {}
            Mov(_, a)
            | Un(_, _, a)
            | ArrLen(_, a)
            | ArrPop(_, a)
            | Load(_, a, _)
            | Retain(a, _)
            | Release(a, _)
            | GlobalStore(_, a)
            | NullCheck(a, _) => f(*a),
            Bin(_, _, a, b) | Cmp(_, _, a, b) | ArrPush(a, b) | ArrGet(_, a, b) | Store(a, _, b) => {
                f(*a);
                f(*b)
            }
            ArrSet(a, b, c) => {
                f(*a);
                f(*b);
                f(*c)
            }
            Call(_, _, args) | CallRt(_, _, args) => args.iter().for_each(|a| f(*a)),
            CallInd(_, fp, args, ..) => {
                f(*fp);
                args.iter().for_each(|a| f(*a))
            }
        }
    }
    pub fn uses_mut(&mut self, mut f: impl FnMut(&mut V)) {
        use Inst::*;
        match self {
            F64(..) | Int(..) | Bool(..) | Null(_) | Str(..) | FuncAddr(..) | Alloc(..) | ArrNew(..)
            | GlobalLoad(..) => {}
            Mov(_, a)
            | Un(_, _, a)
            | ArrLen(_, a)
            | ArrPop(_, a)
            | Load(_, a, _)
            | Retain(a, _)
            | Release(a, _)
            | GlobalStore(_, a)
            | NullCheck(a, _) => f(a),
            Bin(_, _, a, b) | Cmp(_, _, a, b) | ArrPush(a, b) | ArrGet(_, a, b) | Store(a, _, b) => {
                f(a);
                f(b)
            }
            ArrSet(a, b, c) => {
                f(a);
                f(b);
                f(c)
            }
            Call(_, _, args) | CallRt(_, _, args) => args.iter_mut().for_each(f),
            CallInd(_, fp, args, ..) => {
                f(fp);
                args.iter_mut().for_each(f)
            }
        }
    }
    pub fn def_mut(&mut self) -> Option<&mut V> {
        use Inst::*;
        match self {
            F64(d, _)
            | Int(d, _)
            | Bool(d, _)
            | Null(d)
            | Str(d, _)
            | FuncAddr(d, _)
            | Mov(d, _)
            | Bin(d, ..)
            | Un(d, ..)
            | Cmp(d, ..)
            | Alloc(d, ..)
            | Load(d, ..)
            | ArrNew(d, ..)
            | ArrLen(d, _)
            | ArrPop(d, _)
            | ArrGet(d, ..)
            | GlobalLoad(d, _) => Some(d),
            Call(d, ..) | CallInd(d, ..) | CallRt(d, ..) => d.as_mut(),
            _ => None,
        }
    }

    pub fn is_pure(&self) -> bool {
        use Inst::*;
        matches!(
            self,
            F64(..)
                | Int(..)
                | Bool(..)
                | Null(_)
                | Str(..)
                | FuncAddr(..)
                | Mov(..)
                | Un(..)
                | Cmp(..)
                | ArrLen(..)
                | Load(..)
                | GlobalLoad(..)
        ) || matches!(self, Bin(_, op, ..) if !matches!(op, BinOp::Pow))
    }
}

impl Term {
    pub fn succs(&self) -> Vec<Bb> {
        match self {
            Term::Jump(b) => vec![*b],
            Term::Br(_, a, b) => vec![*a, *b],
            _ => vec![],
        }
    }
    pub fn uses(&self, mut f: impl FnMut(V)) {
        match self {
            Term::Br(v, ..) => f(*v),
            Term::Ret(Some(v)) => f(*v),
            _ => {}
        }
    }
}

pub fn print_module(m: &Module) -> String {
    let mut s = String::new();
    for (i, f) in m.funcs.iter().enumerate() {
        print_func(&mut s, i as Fid, f, m);
        s.push('\n');
    }
    s
}

fn print_func(s: &mut String, id: Fid, f: &Func, m: &Module) {
    let ps: Vec<String> = f.params.iter().map(|p| format!("v{}:{:?}", p, f.vtys[*p as usize])).collect();
    let _ = writeln!(s, "fn #{} {}({}) -> {:?} {{", id, f.name, ps.join(", "), f.ret);
    for (bi, b) in f.blocks.iter().enumerate() {
        let _ = writeln!(s, "  bb{}:", bi);
        for i in &b.insts {
            let _ = writeln!(s, "    {}", fmt_inst(i, m));
        }
        let _ = writeln!(s, "    {:?}", b.term);
    }
    let _ = writeln!(s, "}}");
}

fn fmt_inst(i: &Inst, m: &Module) -> String {
    match i {
        Inst::Str(d, id) => format!("v{} = str {:?}", d, m.strings[*id as usize]),
        Inst::Call(d, f, a) => format!("{}call {}({:?})", dst(d), m.funcs[*f as usize].name, a),
        other => format!("{:?}", other),
    }
}
fn dst(d: &Option<V>) -> String {
    d.map(|d| format!("v{} = ", d)).unwrap_or_default()
}
