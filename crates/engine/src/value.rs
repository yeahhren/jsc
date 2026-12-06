use crate::object::Obj;
use crate::string::JsStr;
use crate::symbol::Symbol;
use std::rc::Rc;

pub type JsResult<T> = Result<T, Value>;

#[derive(Clone)]
#[repr(u8)]
pub enum Value {
    Undefined,
    Null,
    Bool(bool),
    Num(f64),
    BigInt(Rc<num_bigint::BigInt>),
    Str(JsStr),
    Sym(Symbol),
    Obj(Obj),
    Empty,
}

impl Value {
    pub fn str(s: &str) -> Value {
        Value::Str(JsStr::from(s))
    }

    pub fn is_undefined(&self) -> bool {
        matches!(self, Value::Undefined)
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    pub fn is_nullish(&self) -> bool {
        matches!(self, Value::Undefined | Value::Null)
    }

    pub fn is_empty(&self) -> bool {
        matches!(self, Value::Empty)
    }

    pub fn is_object(&self) -> bool {
        matches!(self, Value::Obj(_))
    }

    pub fn as_object(&self) -> Option<&Obj> {
        match self {
            Value::Obj(o) => Some(o),
            _ => None,
        }
    }

    pub fn is_callable(&self) -> bool {
        matches!(self, Value::Obj(o) if o.is_callable())
    }

    pub fn to_boolean(&self) -> bool {
        match self {
            Value::Undefined | Value::Null | Value::Empty => false,
            Value::Bool(b) => *b,
            Value::Num(n) => !(*n == 0.0 || n.is_nan()),
            Value::BigInt(b) => !num_traits::Zero::is_zero(&**b),
            Value::Str(s) => !s.is_empty(),
            Value::Obj(o) => !o.is_html_dda(),
            Value::Sym(_) => true,
        }
    }
}

impl From<f64> for Value {
    fn from(n: f64) -> Self {
        Value::Num(n)
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}

impl From<JsStr> for Value {
    fn from(s: JsStr) -> Self {
        Value::Str(s)
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::Str(JsStr::from(s))
    }
}

impl From<Obj> for Value {
    fn from(o: Obj) -> Self {
        Value::Obj(o)
    }
}

impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::Undefined => f.write_str("undefined"),
            Value::Null => f.write_str("null"),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Num(n) => write!(f, "{n}"),
            Value::BigInt(b) => write!(f, "{b}n"),
            Value::Str(s) => write!(f, "{s:?}"),
            Value::Sym(_) => f.write_str("Symbol()"),
            Value::Obj(_) => f.write_str("[object]"),
            Value::Empty => f.write_str("<empty>"),
        }
    }
}
