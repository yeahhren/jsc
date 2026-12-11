use super::types::SpecType;

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct NodeId(pub u32);

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct BlockId(pub u32);

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub struct FsId(pub u32);

impl NodeId {
    pub fn idx(self) -> usize {
        self.0 as usize
    }
}

impl BlockId {
    pub fn idx(self) -> usize {
        self.0 as usize
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum UseKind {
    Untyped = 0,
    Number = 1,
    Int32 = 2,
    Bool = 3,
    Object = 4,
    String = 5,
    Other = 6,
    NotEmpty = 7,
    KnownNumber = 8,
    KnownBool = 9,
}

impl UseKind {
    fn from_u8(v: u8) -> UseKind {
        match v {
            1 => UseKind::Number,
            2 => UseKind::Int32,
            3 => UseKind::Bool,
            4 => UseKind::Object,
            5 => UseKind::String,
            6 => UseKind::Other,
            7 => UseKind::NotEmpty,
            8 => UseKind::KnownNumber,
            9 => UseKind::KnownBool,
            _ => UseKind::Untyped,
        }
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Hash)]
pub struct Edge(u32);

impl Edge {
    pub fn new(n: NodeId, k: UseKind) -> Edge {
        Edge((n.0 << 8) | k as u32)
    }

    pub fn of(n: NodeId) -> Edge {
        Edge::new(n, UseKind::Untyped)
    }

    pub fn node(self) -> NodeId {
        NodeId(self.0 >> 8)
    }

    pub fn kind(self) -> UseKind {
        UseKind::from_u8((self.0 & 0xff) as u8)
    }

    pub fn with_node(self, n: NodeId) -> Edge {
        Edge::new(n, self.kind())
    }
}

impl std::fmt::Debug for Edge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.kind() {
            UseKind::Untyped => write!(f, "v{}", self.node().0),
            k => write!(f, "v{}:{:?}", self.node().0, k),
        }
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Repr {
    None,
    Boxed,
    Bool,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Const(u64),
    Param,
    Arg(u32),
    OsrLoad(u32),
    Special(u8),
    LoadThis,
    Str(u32),
    Closure(u32),
    NewObject(u32),
    NewArray,
    Binop(u8),
    NumBinop(u8),
    Cmp(u8),
    NumCmp(u8),
    Unop(u8),
    Not,
    Truthy,
    IsNullish,
    IsUndef,
    GuardCode(u64, u64),
    GuardProp(u32),
    GetGlobal { idx: u32, site: u64 },
    SetGlobal(u32),
    GetProp { idx: u32, site: u64 },
    HasProp { idx: u32, site: u64 },
    InOp { site: u64 },
    InstOf,
    SetProp { idx: u32, site: u64 },
    InitProp { idx: u32, site: u64 },
    GetElem,
    SetElem,
    ArrayPush,
    Call { argc: u32, site: u64 },
    New(u32),
    GetOuter(u32, u32),
    SetOuter(u32, u32),
    EnvCell(u64),
    EnvSlot(u32, u32),
    CheckGuard(u64, u64),
    GetEnvVar(u32, u32, bool),
    SetEnvVar(u32, u32, bool),
    Generic { pc: u32, pops: u8, pushes: u8 },
    Proj(u8),
    VecLoop(u32),
    HofGuard(u32),
    HofElem,
    PushNum,
    CharCodeAt,
    FromCharCode,
    CheckNum,
    CheckInt,
    CheckShape { shape: u64, named: bool },
    GetByOffset { idx: u32, holder: u64, hshape: u64, num: bool },
    PutByOffset { idx: u32, boxed: bool, old_num: bool },
    GetLength,
    LoadElem,
    LoadElemObj,
    LoadGlobal { idx: u32, site: u64 },
    CheckCallee(u64),
    Intrinsic(u8),
    Tni(u32),
    CheckNotEmpty,
    ForcePoint,
    Reprofile,
    Retain,
    Release,
    Tick,
    ExcValue,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Own {
    Borrow,
    Consume,
    Structural,
}

impl Kind {
    pub fn repr(&self) -> Repr {
        match self {
            Kind::Truthy | Kind::IsNullish | Kind::IsUndef | Kind::GuardCode(..) | Kind::GuardProp(_) | Kind::VecLoop(_) | Kind::HofGuard(_) | Kind::HofElem => Repr::Bool,
            Kind::SetGlobal(_)
            | Kind::InitProp { .. }
            | Kind::ArrayPush
            | Kind::SetOuter(..)
            | Kind::EnvCell(_)
            | Kind::EnvSlot(..)
            | Kind::CheckGuard(..)
            | Kind::SetEnvVar(..)
            | Kind::CheckNotEmpty
            | Kind::PutByOffset { .. }
            | Kind::CheckCallee(_)
            | Kind::ForcePoint
            | Kind::Reprofile
            | Kind::Retain
            | Kind::Release
            | Kind::Tick => Repr::None,
            Kind::Generic { pushes, .. } if *pushes != 1 => Repr::None,
            _ => Repr::Boxed,
        }
    }

    pub fn tni_eff(&self) -> Option<overture_engine::tni::Eff> {
        match self {
            Kind::Tni(id) => Some(overture_engine::tni::decl(*id).eff),
            _ => None,
        }
    }

    pub fn tni_reads_only(&self) -> bool {
        self.tni_eff().is_some_and(|e| e.0 == overture_engine::tni::Eff::READS.0)
    }

    pub fn may_throw(&self) -> bool {
        if let Some(e) = self.tni_eff() {
            return e.throws();
        }
        matches!(
            self,
            Kind::Binop(_)
                | Kind::Cmp(_)
                | Kind::Unop(_)
                | Kind::Special(_)
                | Kind::GetGlobal { .. }
                | Kind::SetGlobal(_)
                | Kind::GetProp { .. }
                | Kind::HasProp { .. }
                | Kind::InOp { .. }
                | Kind::InstOf
                | Kind::SetProp { .. }
                | Kind::InitProp { .. }
                | Kind::GetElem
                | Kind::SetElem
                | Kind::Call { .. }
                | Kind::New(_)
                | Kind::GetOuter(..)
                | Kind::SetOuter(..)
                | Kind::Generic { .. }
                | Kind::Tick
        )
    }

    pub fn exits(&self) -> bool {
        matches!(
            self,
            Kind::CheckNum
                | Kind::CheckInt
                | Kind::CheckNotEmpty
                | Kind::ForcePoint
                | Kind::CheckShape { .. }
                | Kind::GetByOffset { .. }
                | Kind::PutByOffset { .. }
                | Kind::GetLength
                | Kind::LoadElem
                | Kind::LoadElemObj
                | Kind::LoadGlobal { .. }
                | Kind::CheckCallee(_)
                | Kind::PushNum
                | Kind::CharCodeAt
                | Kind::FromCharCode
                | Kind::GetEnvVar(..)
                | Kind::SetEnvVar(..)
                | Kind::CheckGuard(..)
        )
    }

    pub fn writes_heap(&self) -> bool {
        if let Some(e) = self.tni_eff() {
            return e.writes() || e.calls_js() || e.side() || e.allocs();
        }
        self.may_throw() && !matches!(self, Kind::Binop(_) | Kind::Cmp(_) | Kind::Unop(_))
            || matches!(self, Kind::ArrayPush | Kind::NewObject(_) | Kind::NewArray | Kind::Closure(_) | Kind::VecLoop(_) | Kind::HofElem | Kind::PushNum | Kind::SetEnvVar(..))
    }

    pub fn pure(&self) -> bool {
        if let Some(e) = self.tni_eff() {
            return e.is_pure();
        }
        matches!(
            self,
            Kind::Const(_)
                | Kind::NumBinop(_)
                | Kind::NumCmp(_)
                | Kind::Not
                | Kind::Truthy
                | Kind::IsNullish
                | Kind::IsUndef
                | Kind::Arg(_)
        )
    }

    pub fn own(&self, i: usize) -> Own {
        match self {
            Kind::Binop(_)
            | Kind::Cmp(_)
            | Kind::Unop(_)
            | Kind::SetGlobal(_)
            | Kind::GetProp { .. }
            | Kind::HasProp { .. }
            | Kind::InOp { .. }
            | Kind::InstOf
            | Kind::SetProp { .. }
            | Kind::GetElem
            | Kind::HofElem
            | Kind::SetElem => Own::Consume,
            Kind::Call { .. } | Kind::New(_) | Kind::SetOuter(..) | Kind::Generic { .. } | Kind::VecLoop(_) => Own::Consume,
            Kind::SetEnvVar(..) => {
                if i == 2 {
                    Own::Consume
                } else {
                    Own::Borrow
                }
            }
            Kind::InitProp { .. } | Kind::ArrayPush | Kind::PutByOffset { .. } => {
                if i == 0 {
                    Own::Borrow
                } else {
                    Own::Consume
                }
            }
            Kind::Proj(_) => Own::Structural,
            Kind::Retain | Kind::Release => Own::Structural,
            _ => Own::Borrow,
        }
    }

    pub fn owned_result(&self) -> bool {
        !matches!(self, Kind::Arg(_) | Kind::Const(_) | Kind::ExcValue) && self.repr() == Repr::Boxed
    }

    pub fn result_type(&self) -> SpecType {
        match self {
            Kind::Const(b) => SpecType::of_bits(*b),
            Kind::GetLength | Kind::CheckInt => SpecType::INTEGRAL,
            Kind::NumBinop(_) | Kind::CheckNum | Kind::Intrinsic(_) => SpecType::NUMBER,
            Kind::GetByOffset { num: true, .. } | Kind::GetEnvVar(_, _, true) | Kind::PushNum | Kind::CharCodeAt => SpecType::NUMBER,
            Kind::FromCharCode => SpecType::STRING,
            Kind::Tni(id) => match overture_engine::tni::decl(*id).ret {
                overture_engine::tni::Ty::F64 | overture_engine::tni::Ty::I32 => SpecType::NUMBER,
                overture_engine::tni::Ty::Bool => SpecType::BOOL,
                overture_engine::tni::Ty::Str => SpecType::STRING,
                _ => SpecType::TOP,
            },
            Kind::NumCmp(_) | Kind::Cmp(_) | Kind::Not | Kind::HasProp { .. } | Kind::InOp { .. } | Kind::InstOf => SpecType::BOOL,
            Kind::NewObject(_) => SpecType::OBJ_ORDINARY,
            Kind::NewArray => SpecType::ARRAY,
            Kind::Closure(_) => SpecType::FUNCTION,
            Kind::LoadThis | Kind::CheckShape { .. } | Kind::LoadElemObj => SpecType::OBJECT,
            Kind::Str(_) => SpecType::STRING,
            Kind::Unop(4) => SpecType::STRING,
            Kind::Unop(1) => SpecType::NUMBER,
            _ => SpecType::TOP,
        }
    }

    pub fn name(&self) -> String {
        match self {
            Kind::Const(b) => {
                use overture_engine::value::*;
                if *b < NUM_LIMIT {
                    format!("Const({})", f64::from_bits(*b))
                } else if *b == UNDEFINED_BITS {
                    "Const(undefined)".into()
                } else if *b == NULL_BITS {
                    "Const(null)".into()
                } else if *b == EMPTY_BITS {
                    "Const(empty)".into()
                } else {
                    format!("Const({b:#x})")
                }
            }
            k => format!("{k:?}"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: Kind,
    pub kids: Vec<Edge>,
    pub block: BlockId,
    pub pc: u32,
    pub fs: Option<FsId>,
    pub cfs: Option<FsId>,
    pub ty: SpecType,
    pub fail: Vec<NodeId>,
    pub dead: bool,
}
