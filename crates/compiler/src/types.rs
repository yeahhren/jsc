use std::rc::Rc;

pub type ClassId = usize;

#[derive(Clone, Debug, PartialEq)]
pub enum Ty {
    Num,
    Bool,
    Str,
    Void,

    Null,
    Array(Box<Ty>),

    Class(ClassId),

    Func(Rc<FnTy>),

    Nullable(Box<Ty>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct FnTy {
    pub params: Vec<Ty>,
    pub ret: Ty,
}

impl Ty {
    pub fn is_rc(&self) -> bool {
        match self {
            Ty::Str | Ty::Array(_) | Ty::Class(_) => true,
            Ty::Nullable(_) => true,
            _ => false,
        }
    }
    pub fn is_nullable(&self) -> bool {
        matches!(self, Ty::Nullable(_))
    }

    pub fn non_null(&self) -> Ty {
        match self {
            Ty::Nullable(t) => (**t).clone(),
            t => t.clone(),
        }
    }
    pub fn nullable(self) -> Ty {
        match self {
            Ty::Nullable(_) | Ty::Null => self,
            t => Ty::Nullable(Box::new(t)),
        }
    }
    pub fn is_ref_type(&self) -> bool {
        matches!(self, Ty::Str | Ty::Array(_) | Ty::Class(_))
    }

    pub fn assignable_to(&self, to: &Ty) -> bool {
        if self == to {
            return true;
        }
        match (self, to) {
            (Ty::Null, Ty::Nullable(_)) => true,
            (Ty::Nullable(a), Ty::Nullable(b)) => a == b,
            (t, Ty::Nullable(inner)) => t == &**inner,
            _ => false,
        }
    }

    pub fn display(&self, classes: &[ClassInfo]) -> String {
        match self {
            Ty::Num => "number".into(),
            Ty::Bool => "boolean".into(),
            Ty::Str => "string".into(),
            Ty::Void => "void".into(),
            Ty::Null => "null".into(),
            Ty::Array(t) => format!("{}[]", t.display_paren(classes)),
            Ty::Class(c) => classes[*c].name.clone(),
            Ty::Func(f) => format!(
                "({}) => {}",
                f.params.iter().map(|p| p.display(classes)).collect::<Vec<_>>().join(", "),
                f.ret.display(classes)
            ),
            Ty::Nullable(t) => format!("{} | null", t.display(classes)),
        }
    }
    fn display_paren(&self, classes: &[ClassInfo]) -> String {
        match self {
            Ty::Nullable(_) | Ty::Func(_) => format!("({})", self.display(classes)),
            _ => self.display(classes),
        }
    }
}

pub type FuncId = u32;

#[derive(Clone, Debug)]
pub struct ClassInfo {
    pub name: String,

    pub is_record: bool,
    pub fields: Vec<(String, Ty)>,
    pub methods: Vec<(String, FuncId)>,
    pub static_methods: Vec<(String, FuncId)>,
    pub ctor: Option<FuncId>,
}

impl ClassInfo {
    pub fn field(&self, name: &str) -> Option<(usize, &Ty)> {
        self.fields.iter().position(|(n, _)| n == name).map(|i| (i, &self.fields[i].1))
    }
    pub fn method(&self, name: &str) -> Option<FuncId> {
        self.methods.iter().find(|(n, _)| n == name).map(|(_, f)| *f)
    }
    pub fn static_method(&self, name: &str) -> Option<FuncId> {
        self.static_methods.iter().find(|(n, _)| n == name).map(|(_, f)| *f)
    }
    pub fn ptr_mask(&self) -> u64 {
        let mut m = 0u64;
        for (i, (_, t)) in self.fields.iter().enumerate() {
            if t.is_rc() {
                m |= 1 << i;
            }
        }
        m
    }
}
