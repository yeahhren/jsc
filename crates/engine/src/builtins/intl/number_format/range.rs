use super::format::Formatter;
use super::part::{join, part_object, Part, PartKind};
use super::value::Num;
use crate::object::Obj;
use crate::value::Value;
use crate::vm::Vm;

pub struct RangePart {
    pub part: Part,
    pub source: &'static str,
}

fn is_body(kind: PartKind) -> bool {
    matches!(
        kind,
        PartKind::Integer
            | PartKind::Group
            | PartKind::Decimal
            | PartKind::Fraction
            | PartKind::ExponentSeparator
            | PartKind::ExponentMinusSign
            | PartKind::ExponentInteger
            | PartKind::Compact
            | PartKind::Nan
            | PartKind::Infinity
    )
}

fn tag<'a>(parts: &'a [Part], source: &'static str) -> impl Iterator<Item = RangePart> + 'a {
    parts.iter().cloned().map(move |part| RangePart { part, source })
}

fn split(parts: &[Part]) -> (&[Part], &[Part], &[Part]) {
    let first = parts.iter().position(|p| is_body(p.kind)).unwrap_or(0);
    let last = parts.iter().rposition(|p| is_body(p.kind)).map_or(first, |i| i + 1);
    (&parts[..first], &parts[first..last], &parts[last..])
}

fn same(a: &[Part], b: &[Part]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.kind == y.kind && x.text == y.text)
}

fn separator(f: &Formatter) -> &'static str {
    match f.settings.data_locale.id.language.as_str() {
        "pt" => " - ",
        _ => "\u{2013}",
    }
}

fn spaced(sep: &str) -> String {
    if sep.starts_with(' ') {
        sep.to_string()
    } else {
        format!(" {sep} ")
    }
}

fn shared(text: &str) -> RangePart {
    RangePart { part: Part::new(PartKind::Literal, text), source: "shared" }
}

pub fn range_parts(f: &Formatter, x: &Num, y: &Num) -> Vec<RangePart> {
    let start = f.format_parts(x);
    let end = f.format_parts(y);
    if join(&start) == join(&end) {
        let mut out = vec![RangePart { part: Part::new(PartKind::ApproximatelySign, "~"), source: "shared" }];
        out.extend(tag(&start, "shared"));
        return out;
    }
    let (p1, b1, s1) = split(&start);
    let (p2, b2, s2) = split(&end);
    let affix_len: usize = p1.iter().chain(s1).map(|p| p.text.chars().count()).sum();
    let has_affix = affix_len > 0 || !p2.is_empty() || !s2.is_empty();
    let collapse = has_affix && same(p1, p2) && same(s1, s2) && affix_len > 1;
    let sep = separator(f);
    let mut out: Vec<RangePart> = Vec::new();
    if collapse {
        out.extend(tag(p1, "shared"));
        out.extend(tag(b1, "startRange"));
        out.push(shared(sep));
        out.extend(tag(b2, "endRange"));
        out.extend(tag(s1, "shared"));
        return out;
    }
    let text = if has_affix { spaced(sep) } else { sep.to_string() };
    out.extend(tag(&start, "startRange"));
    out.push(shared(&text));
    out.extend(tag(&end, "endRange"));
    out
}

pub fn range_array(vm: &mut Vm, parts: &[RangePart]) -> Value {
    let items: Vec<Value> =
        parts.iter().map(|p| Value::Obj(part_object(vm, p.part.kind.name(), &p.part.text, Some(p.source)))).collect();
    let arr: Obj = vm.new_array(items);
    Value::Obj(arr)
}

pub fn range_string(parts: &[RangePart]) -> String {
    parts.iter().map(|p| p.part.text.as_str()).collect()
}
