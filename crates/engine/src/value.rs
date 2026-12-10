use crate::object::Obj;
use crate::string::JsStr;
use crate::symbol::Symbol;
use num_bigint::BigInt as Big;
use std::mem::ManuallyDrop;
use std::rc::Rc;

pub type JsResult<T> = Result<T, Value>;

pub const TAG_SHIFT: u32 = 48;
pub const PTR_MASK: u64 = (1 << TAG_SHIFT) - 1;
pub const T_SPECIAL: u64 = 0xFFF9;
pub const T_BOOL: u64 = 0xFFFA;
pub const T_STR: u64 = 0xFFFB;
pub const T_BIG: u64 = 0xFFFC;
pub const T_SYM: u64 = 0xFFFD;
pub const T_OBJ: u64 = 0xFFFE;
pub const NUM_LIMIT: u64 = T_SPECIAL << TAG_SHIFT;
pub const CANON_NAN: u64 = 0x7FF8_0000_0000_0000;
pub const UNDEFINED_BITS: u64 = NUM_LIMIT;
pub const NULL_BITS: u64 = NUM_LIMIT | 1;
pub const EMPTY_BITS: u64 = NUM_LIMIT | 2;
pub const BIG_OFF: u64 = 16;
pub const INT_HI: u64 = 0xFFF8_0001;
pub const INT_BASE: u64 = INT_HI << 32;

#[repr(transparent)]
pub struct Value(u64);

pub enum View<'a> {
    Undefined,
    Null,
    Empty,
    Bool(&'a bool),
    Num(f64),
    BigInt(&'a Big),
    Str(&'a JsStr),
    Sym(&'a Symbol),
    Obj(&'a Obj),
}

#[allow(non_snake_case, non_upper_case_globals)]
impl Value {
    pub const Undefined: Value = Value(UNDEFINED_BITS);
    pub const Null: Value = Value(NULL_BITS);
    pub const Empty: Value = Value(EMPTY_BITS);

    #[inline(always)]
    pub fn Num(n: f64) -> Value {
        let b = n.to_bits();
        Value(if b >= INT_BASE { CANON_NAN } else { b })
    }

    #[inline(always)]
    pub fn int(i: i32) -> Value {
        Value(INT_BASE | i as u32 as u64)
    }

    #[inline(always)]
    pub fn Bool(b: bool) -> Value {
        Value((T_BOOL << TAG_SHIFT) | b as u64)
    }

    #[inline(always)]
    pub fn Str(s: JsStr) -> Value {
        let w = s.word();
        std::mem::forget(s);
        Value(w)
    }

    #[inline(always)]
    pub fn Sym(s: Symbol) -> Value {
        let w = s.word();
        std::mem::forget(s);
        Value(w)
    }

    #[inline(always)]
    pub fn Obj(o: Obj) -> Value {
        Value(o.0.word())
    }

    #[inline]
    pub fn BigInt(b: Rc<Big>) -> Value {
        let p = Rc::into_raw(b) as u64 - BIG_OFF;
        Value(p | (T_BIG << TAG_SHIFT))
    }
}

impl Value {
    #[inline(always)]
    pub fn to_bits(&self) -> u64 {
        self.0
    }

    #[inline(always)]
    pub unsafe fn from_bits(b: u64) -> Value {
        Value(b)
    }

    #[inline(always)]
    fn big_ptr(&self) -> *const Big {
        ((self.0 & PTR_MASK) + BIG_OFF) as *const Big
    }

    #[inline(always)]
    pub fn tag(&self) -> u64 {
        self.0 >> TAG_SHIFT
    }

    #[inline(always)]
    pub fn is_num(&self) -> bool {
        self.0 < NUM_LIMIT
    }

    #[inline(always)]
    pub fn is_int(&self) -> bool {
        self.0 >> 32 == INT_HI
    }

    #[inline(always)]
    pub fn as_i32(&self) -> Option<i32> {
        if self.is_int() {
            Some(self.0 as u32 as i32)
        } else {
            None
        }
    }

    #[inline(always)]
    pub fn num_unchecked(&self) -> f64 {
        if self.0 >= INT_BASE {
            (self.0 as u32 as i32) as f64
        } else {
            f64::from_bits(self.0)
        }
    }

    #[inline(always)]
    pub fn is_bool(&self) -> bool {
        self.tag() == T_BOOL
    }

    #[inline(always)]
    pub fn is_str(&self) -> bool {
        self.tag() == T_STR
    }

    #[inline(always)]
    pub fn is_bigint(&self) -> bool {
        self.tag() == T_BIG
    }

    #[inline(always)]
    pub fn is_sym(&self) -> bool {
        self.tag() == T_SYM
    }

    #[inline(always)]
    pub fn is_undefined(&self) -> bool {
        self.0 == UNDEFINED_BITS
    }

    #[inline(always)]
    pub fn is_null(&self) -> bool {
        self.0 == NULL_BITS
    }

    #[inline(always)]
    pub fn is_nullish(&self) -> bool {
        self.0 == UNDEFINED_BITS || self.0 == NULL_BITS
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.0 == EMPTY_BITS
    }

    #[inline(always)]
    pub fn is_object(&self) -> bool {
        self.tag() == T_OBJ
    }

    #[inline(always)]
    pub fn is_refcounted(&self) -> bool {
        self.tag().wrapping_sub(T_STR) < 3
    }

    #[inline(always)]
    pub fn as_num(&self) -> Option<f64> {
        if self.is_num() {
            Some(self.num_unchecked())
        } else {
            None
        }
    }

    #[inline(always)]
    pub fn as_bool(&self) -> Option<bool> {
        if self.is_bool() {
            Some(self.0 & 1 != 0)
        } else {
            None
        }
    }

    #[inline(always)]
    pub fn as_str(&self) -> Option<&JsStr> {
        if self.is_str() {
            Some(unsafe { &*(self as *const Value as *const JsStr) })
        } else {
            None
        }
    }

    #[inline(always)]
    pub fn as_sym(&self) -> Option<&Symbol> {
        if self.is_sym() {
            Some(unsafe { &*(self as *const Value as *const Symbol) })
        } else {
            None
        }
    }

    #[inline(always)]
    pub fn as_object(&self) -> Option<&Obj> {
        if self.is_object() {
            Some(unsafe { &*(self as *const Value as *const Obj) })
        } else {
            None
        }
    }

    #[inline]
    pub fn as_bigint(&self) -> Option<&Big> {
        if self.is_bigint() {
            Some(unsafe { &*(self.big_ptr()) })
        } else {
            None
        }
    }

    pub fn bigint_rc(&self) -> Option<Rc<Big>> {
        if self.is_bigint() {
            unsafe {
                let p = self.big_ptr();
                Rc::increment_strong_count(p);
                Some(Rc::from_raw(p))
            }
        } else {
            None
        }
    }

    #[inline(always)]
    pub fn view(&self) -> View<'_> {
        let w = self.0;
        unsafe {
            if w < NUM_LIMIT {
                return View::Num(self.num_unchecked());
            }
            match w >> TAG_SHIFT {
                T_SPECIAL => match w & 3 {
                    0 => View::Undefined,
                    1 => View::Null,
                    _ => View::Empty,
                },
                T_BOOL => View::Bool(&*(self as *const Value as *const bool)),
                T_STR => View::Str(&*(self as *const Value as *const JsStr)),
                T_BIG => View::BigInt(&*self.big_ptr()),
                T_SYM => View::Sym(&*(self as *const Value as *const Symbol)),
                _ => View::Obj(&*(self as *const Value as *const Obj)),
            }
        }
    }

    pub fn str(s: &str) -> Value {
        Value::Str(JsStr::from(s))
    }

    pub fn is_callable(&self) -> bool {
        matches!(self.as_object(), Some(o) if o.is_callable())
    }

    pub fn to_boolean(&self) -> bool {
        match self.view() {
            View::Undefined | View::Null | View::Empty => false,
            View::Bool(b) => *b,
            View::Num(n) => !(n == 0.0 || n.is_nan()),
            View::BigInt(b) => !num_traits::Zero::is_zero(b),
            View::Str(s) => !s.is_empty(),
            View::Obj(o) => !o.is_html_dda(),
            View::Sym(_) => true,
        }
    }
}

impl Clone for Value {
    #[inline(always)]
    fn clone(&self) -> Value {
        if self.is_refcounted() {
            unsafe {
                match self.tag() {
                    T_STR => {
                        let _ = ManuallyDrop::new((*(self as *const Value as *const JsStr)).clone());
                    }
                    T_BIG => Rc::increment_strong_count(self.big_ptr()),
                    _ => {
                        let _ = ManuallyDrop::new((*(self as *const Value as *const Symbol)).clone());
                    }
                }
            }
        }
        Value(self.0)
    }
}

impl Drop for Value {
    #[inline(always)]
    fn drop(&mut self) {
        if self.is_refcounted() {
            self.drop_slow();
        }
    }
}

impl Value {
    #[inline(never)]
    fn drop_slow(&mut self) {
        unsafe {
            match self.tag() {
                T_STR => std::ptr::drop_in_place(self as *mut Value as *mut JsStr),
                T_BIG => drop(Rc::from_raw(self.big_ptr())),
                _ => std::ptr::drop_in_place(self as *mut Value as *mut Symbol),
            }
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
        match self.view() {
            View::Undefined => f.write_str("undefined"),
            View::Null => f.write_str("null"),
            View::Bool(b) => write!(f, "{b}"),
            View::Num(n) => write!(f, "{n}"),
            View::BigInt(b) => write!(f, "{b}n"),
            View::Str(s) => write!(f, "{s:?}"),
            View::Sym(_) => f.write_str("Symbol()"),
            View::Obj(_) => f.write_str("[object]"),
            View::Empty => f.write_str("<empty>"),
        }
    }
}

impl View<'_> {
    pub fn to_value(&self) -> Value {
        match self {
            View::Undefined => Value::Undefined,
            View::Null => Value::Null,
            View::Empty => Value::Empty,
            View::Bool(b) => Value::Bool(**b),
            View::Num(n) => Value::Num(*n),
            View::BigInt(b) => Value::BigInt(Rc::new((*b).clone())),
            View::Str(s) => Value::Str((*s).clone()),
            View::Sym(s) => Value::Sym((*s).clone()),
            View::Obj(o) => Value::Obj(**o),
        }
    }
}
