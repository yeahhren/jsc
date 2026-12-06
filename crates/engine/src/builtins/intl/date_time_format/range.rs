use super::build::Built;
use super::format::built_for;
use super::input::{read_value, resolve, FormatInput};
use super::render::Piece;
use super::DateTimeFormatData;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

const TIME_KINDS: &[&str] = &["hour", "minute", "second", "fractionalSecond", "dayPeriod", "timeZoneName"];

fn has_time(pieces: &[Piece]) -> bool {
    pieces.iter().any(|p| TIME_KINDS.contains(&p.kind))
}

fn tagged(pieces: Vec<Piece>, source: &'static str) -> Vec<Piece> {
    pieces.into_iter().map(|p| Piece { source, ..p }).collect()
}

fn same_pieces(a: &[Piece], b: &[Piece]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.kind == y.kind && x.text == y.text)
}

fn date_prefix(a: &[Piece], b: &[Piece]) -> usize {
    let limit = a.iter().position(|p| TIME_KINDS.contains(&p.kind)).unwrap_or(a.len());
    let mut n = 0;
    while n < limit && n < b.len() && a[n].kind == b[n].kind && a[n].text == b[n].text {
        n += 1;
    }
    if n == limit {
        n
    } else {
        0
    }
}

fn join_with_time(start: Vec<Piece>, end: Vec<Piece>, glue: String) -> Vec<Piece> {
    let shared = date_prefix(&start, &end);
    let mut out: Vec<Piece> = Vec::new();
    for p in &start[..shared] {
        out.push(Piece { source: "shared", ..p.clone() });
    }
    out.extend(tagged(start[shared..].to_vec(), "startRange"));
    out.push(Piece { kind: "literal", text: glue, source: "shared" });
    out.extend(tagged(end[shared..].to_vec(), "endRange"));
    out
}

const GLUE: &str = "\u{2009}\u{2013}\u{2009}";

fn equal_run(a: &[Piece], b: &[Piece]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| x.kind == y.kind && x.text == y.text).count()
}

fn collapse_dates(start: &[Piece], end: &[Piece]) -> (usize, usize) {
    let shortest = start.len().min(end.len());
    let prefix = equal_run(start, end).min(shortest.saturating_sub(1));
    let rev_a: Vec<Piece> = start.iter().rev().cloned().collect();
    let rev_b: Vec<Piece> = end.iter().rev().cloned().collect();
    let suffix = equal_run(&rev_a, &rev_b).min(shortest.saturating_sub(prefix + 1));
    (prefix, suffix)
}

fn differs(start: &[Piece], end: &[Piece], kinds: &[&str]) -> bool {
    start.iter().zip(end).any(|(a, b)| kinds.contains(&a.kind) && a.text != b.text)
}

fn join_dates(start: Vec<Piece>, end: Vec<Piece>) -> Vec<Piece> {
    if start.len() != end.len() || differs(&start, &end, &["era", "year", "relatedYear", "yearName"]) {
        return join_full(start, end);
    }
    let (mut prefix, suffix) = collapse_dates(&start, &end);
    if differs(&start, &end, &["month"]) {
        prefix = 0;
    }
    let mut out: Vec<Piece> = start[..prefix].iter().map(|p| Piece { source: "shared", ..p.clone() }).collect();
    out.extend(tagged(start[prefix..start.len() - suffix].to_vec(), "startRange"));
    out.push(Piece { kind: "literal", text: GLUE.to_string(), source: "shared" });
    out.extend(tagged(end[prefix..end.len() - suffix].to_vec(), "endRange"));
    out.extend(tagged(start[start.len() - suffix..].to_vec(), "shared"));
    out
}

fn join_full(start: Vec<Piece>, end: Vec<Piece>) -> Vec<Piece> {
    let mut out = tagged(start, "startRange");
    out.push(Piece { kind: "literal", text: GLUE.to_string(), source: "shared" });
    out.extend(tagged(end, "endRange"));
    out
}

impl Built {
    fn textual_month(&self) -> bool {
        let c = &self.spec.comps;
        matches!(c.month, Some("short" | "long" | "narrow"))
            || matches!(self.spec.date_style, Some("full" | "long" | "medium"))
    }

    pub fn range_pieces(&self, data: &DateTimeFormatData, a: &FormatInput, b: &FormatInput) -> Vec<Piece> {
        let start = self.pieces(data, a);
        let end = self.pieces(data, b);
        if same_pieces(&start, &end) {
            return tagged(start, "shared");
        }
        if has_time(&start) {
            return join_with_time(start, end, GLUE.to_string());
        }
        if self.textual_month() {
            return join_dates(start, end);
        }
        join_full(start, end)
    }
}

pub fn range_pieces(vm: &mut Vm, data: &Rc<DateTimeFormatData>, start: &Value, end: &Value) -> JsResult<Vec<Piece>> {
    if start.is_undefined() || end.is_undefined() {
        return vm.type_error("startDate and endDate are required");
    }
    let x = read_value(vm, start)?;
    let y = read_value(vm, end)?;
    match (x.family(), y.family()) {
        (Some(a), Some(b)) if a == b => {}
        _ => return vm.type_error("startDate and endDate must be of the same supported type"),
    }
    let a = resolve(vm, data, x)?;
    let b = resolve(vm, data, y)?;
    let built = built_for(vm, data, a.kind)?;
    Ok(built.range_pieces(data, &a, &b))
}
