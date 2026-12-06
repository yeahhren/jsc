use crate::object::Obj;
use crate::property::{PropKey, ALL};
use crate::value::Value;
use crate::vm::Vm;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PartKind {
    MinusSign,
    PlusSign,
    Integer,
    Group,
    Decimal,
    Fraction,
    Literal,
    Currency,
    PercentSign,
    Unit,
    Compact,
    ExponentSeparator,
    ExponentMinusSign,
    ExponentInteger,
    Nan,
    Infinity,
    ApproximatelySign,
}

impl PartKind {
    pub fn name(self) -> &'static str {
        match self {
            PartKind::MinusSign => "minusSign",
            PartKind::PlusSign => "plusSign",
            PartKind::Integer => "integer",
            PartKind::Group => "group",
            PartKind::Decimal => "decimal",
            PartKind::Fraction => "fraction",
            PartKind::Literal => "literal",
            PartKind::Currency => "currency",
            PartKind::PercentSign => "percentSign",
            PartKind::Unit => "unit",
            PartKind::Compact => "compact",
            PartKind::ExponentSeparator => "exponentSeparator",
            PartKind::ExponentMinusSign => "exponentMinusSign",
            PartKind::ExponentInteger => "exponentInteger",
            PartKind::Nan => "nan",
            PartKind::Infinity => "infinity",
            PartKind::ApproximatelySign => "approximatelySign",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Part {
    pub kind: PartKind,
    pub text: String,
}

impl Part {
    pub fn new(kind: PartKind, text: impl Into<String>) -> Part {
        Part { kind, text: text.into() }
    }
}

pub fn join(parts: &[Part]) -> String {
    parts.iter().map(|p| p.text.as_str()).collect()
}

pub fn part_object(vm: &mut Vm, kind: &str, text: &str, source: Option<&str>) -> Obj {
    let o = vm.new_object();
    o.set_raw(PropKey::name("type"), Value::str(kind), ALL);
    o.set_raw(PropKey::name("value"), Value::str(text), ALL);
    if let Some(s) = source {
        o.set_raw(PropKey::name("source"), Value::str(s), ALL);
    }
    o
}

pub fn parts_array(vm: &mut Vm, parts: &[Part]) -> Value {
    let items = parts.iter().map(|p| Value::Obj(part_object(vm, p.kind.name(), &p.text, None))).collect();
    Value::Obj(vm.new_array(items))
}
