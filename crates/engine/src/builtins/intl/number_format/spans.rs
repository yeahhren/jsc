use super::part::{Part, PartKind};
use std::fmt;
use writeable::{Part as WPart, PartsWrite, Writeable};

#[derive(Default)]
struct Collector {
    text: String,
    spans: Vec<(usize, usize, WPart)>,
}

impl fmt::Write for Collector {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.text.push_str(s);
        Ok(())
    }
}

impl PartsWrite for Collector {
    type SubPartsWrite = Collector;

    fn with_part(&mut self, part: WPart, mut f: impl FnMut(&mut Self::SubPartsWrite) -> fmt::Result) -> fmt::Result {
        let start = self.text.len();
        f(self)?;
        self.spans.push((start, self.text.len(), part));
        Ok(())
    }
}

fn kind_of(part: &WPart) -> Option<PartKind> {
    if part.category != "decimal" {
        return None;
    }
    Some(match part.value {
        "minusSign" => PartKind::MinusSign,
        "plusSign" => PartKind::PlusSign,
        "integer" => PartKind::Integer,
        "group" => PartKind::Group,
        "decimal" => PartKind::Decimal,
        "fraction" => PartKind::Fraction,
        _ => return None,
    })
}

pub struct Labelled {
    pub text: String,
    pub labels: Vec<Option<PartKind>>,
}

pub fn label(w: &impl Writeable) -> Labelled {
    let mut c = Collector::default();
    let _ = w.write_to_parts(&mut c);
    let mut spans = c.spans.clone();
    spans.sort_by_key(|(s, e, _)| std::cmp::Reverse(e - s));
    let mut labels: Vec<Option<PartKind>> = vec![None; c.text.len()];
    for (s, e, p) in &spans {
        if let Some(k) = kind_of(p) {
            labels[*s..*e].iter_mut().for_each(|l| *l = Some(k));
        }
    }
    Labelled { text: c.text, labels }
}

pub fn collect(w: &impl Writeable, fallback: PartKind) -> Vec<Part> {
    let l = label(w);
    let mut out: Vec<Part> = Vec::new();
    for (i, ch) in l.text.char_indices() {
        let kind = l.labels[i].unwrap_or(fallback);
        match out.last_mut() {
            Some(last) if last.kind == kind && kind != PartKind::Group => last.text.push(ch),
            _ => out.push(Part::new(kind, ch.to_string())),
        }
    }
    out
}

pub struct Affixes {
    pub prefix: String,
    pub suffix: String,
}

fn is_number(kind: Option<PartKind>) -> bool {
    matches!(kind, Some(PartKind::Integer | PartKind::Group | PartKind::Decimal | PartKind::Fraction))
}

fn without_signs(l: &Labelled, range: std::ops::Range<usize>) -> String {
    l.text[range.clone()]
        .char_indices()
        .filter(|(i, _)| !matches!(l.labels[range.start + i], Some(PartKind::MinusSign | PartKind::PlusSign)))
        .map(|(_, c)| c)
        .collect()
}

pub fn affixes(w: &impl Writeable) -> Option<Affixes> {
    let l = label(w);
    let first = l.labels.iter().position(|k| is_number(*k))?;
    let last = l.labels.iter().rposition(|k| is_number(*k))?;
    let end = last + 1;
    Some(Affixes { prefix: without_signs(&l, 0..first), suffix: without_signs(&l, end..l.text.len()) })
}
