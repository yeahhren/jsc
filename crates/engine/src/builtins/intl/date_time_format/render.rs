use crate::builtins::intl::wparts::Collector;

#[derive(Clone, Debug)]
pub struct Piece {
    pub kind: &'static str,
    pub text: String,
    pub source: &'static str,
}

const FIELDS: &[&str] = &[
    "era",
    "year",
    "relatedYear",
    "yearName",
    "month",
    "day",
    "weekday",
    "dayPeriod",
    "hour",
    "minute",
    "second",
    "timeZoneName",
];

struct Span {
    start: usize,
    end: usize,
    kind: &'static str,
}

fn field_kind(value: &str) -> Option<&'static str> {
    FIELDS.iter().copied().find(|f| *f == value)
}

fn field_spans(c: &Collector) -> Vec<Span> {
    let mut spans: Vec<Span> = c
        .spans
        .iter()
        .filter(|(_, _, p)| p.category == "datetime")
        .filter_map(|(s, e, p)| field_kind(p.value).map(|kind| Span { start: *s, end: *e, kind }))
        .collect();
    spans.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));
    let mut top: Vec<Span> = Vec::new();
    for span in spans {
        match top.last() {
            Some(last) if span.start < last.end => {}
            _ => top.push(span),
        }
    }
    top
}

fn marker_spans(c: &Collector, value: &str) -> Vec<(usize, usize)> {
    c.spans.iter().filter(|(_, _, p)| p.value == value).map(|(s, e, _)| (*s, *e)).collect()
}

fn inner(c: &Collector, value: &str, within: &Span) -> Option<(usize, usize)> {
    c.spans
        .iter()
        .find(|(s, e, p)| p.category == "decimal" && p.value == value && *s >= within.start && *e <= within.end)
        .map(|(s, e, _)| (*s, *e))
}

fn source_of(c: &Collector, start: usize) -> &'static str {
    if marker_spans(c, "startRange").iter().any(|(s, e)| start >= *s && start < *e) {
        "startRange"
    } else if marker_spans(c, "endRange").iter().any(|(s, e)| start >= *s && start < *e) {
        "endRange"
    } else {
        "shared"
    }
}

fn push(out: &mut Vec<Piece>, c: &Collector, kind: &'static str, start: usize, end: usize) {
    if start == end {
        return;
    }
    let text = c.text[start..end].to_string();
    let source = source_of(c, start);
    if kind == "literal" {
        if let Some(last) = out.last_mut() {
            if last.kind == "literal" && last.source == source {
                last.text.push_str(&text);
                return;
            }
        }
    }
    out.push(Piece { kind, text, source });
}

pub fn flatten(c: &Collector) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut pos = 0;
    for span in field_spans(c) {
        push(&mut out, c, "literal", pos, span.start);
        if span.kind == "second" {
            if let (Some((ds, de)), Some((_, fe))) = (inner(c, "decimal", &span), inner(c, "fraction", &span)) {
                push(&mut out, c, "second", span.start, ds);
                push(&mut out, c, "literal", ds, de);
                push(&mut out, c, "fractionalSecond", de, fe);
                pos = span.end;
                continue;
            }
        }
        push(&mut out, c, span.kind, span.start, span.end);
        pos = span.end;
    }
    push(&mut out, c, "literal", pos, c.text.len());
    out
}
