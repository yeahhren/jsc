use super::format::{prepend, Formatter};
use super::notation::Numeric;
use super::part::{Part, PartKind};
use super::plural::is_one;
use super::spans::Affixes;
use super::units;
use fixed_decimal::Decimal;

const NBSP: &str = "\u{a0}";

fn is_filler(c: char) -> bool {
    c.is_whitespace() || c == '(' || c == ')'
}

fn classify(text: &str, kind: PartKind) -> Vec<Part> {
    if text.is_empty() {
        return Vec::new();
    }
    let body_start = text.find(|c| !is_filler(c)).unwrap_or(text.len());
    let body_end =
        text.rfind(|c| !is_filler(c)).map_or(body_start, |i| i + text[i..].chars().next().map_or(1, char::len_utf8));
    let mut out = Vec::new();
    if body_start > 0 {
        out.push(Part::new(PartKind::Literal, &text[..body_start]));
    }
    if body_end > body_start {
        out.push(Part::new(kind, &text[body_start..body_end]));
    }
    if body_end < text.len() {
        out.push(Part::new(PartKind::Literal, &text[body_end..]));
    }
    out
}

fn wrap(sign: Option<Part>, affixes: Affixes, kind: PartKind, number: Vec<Part>) -> Vec<Part> {
    let mut parts: Vec<Part> = sign.into_iter().collect();
    parts.extend(classify(&affixes.prefix, kind));
    parts.extend(number);
    parts.extend(classify(&affixes.suffix, kind));
    parts
}

impl Formatter {
    pub fn percent_parts(&self, sign: Option<Part>, number: Vec<Part>) -> Vec<Part> {
        match self.localized.percent_affixes() {
            Some(a) => wrap(sign, a, PartKind::PercentSign, number),
            None => {
                let mut parts = prepend(sign, number);
                parts.push(Part::new(PartKind::PercentSign, "%"));
                parts
            }
        }
    }

    pub fn currency_parts(&self, sign: Option<Part>, numeric: Numeric, negative: bool) -> Vec<Part> {
        let s = &self.settings;
        let accounting = s.currency_sign == "accounting" && negative && s.currency_display != "name";
        let value = numeric.rounded.clone().unwrap_or_default();
        let affixes = self.localized.currency_affixes(&value, accounting).unwrap_or_else(|| Affixes {
            prefix: format!("{}{NBSP}", s.currency.clone().unwrap_or_default()),
            suffix: String::new(),
        });
        let parenthesized = accounting && (affixes.prefix.contains('(') || affixes.suffix.contains(')'));
        wrap(if parenthesized { None } else { sign }, affixes, PartKind::Currency, numeric.parts)
    }

    pub fn unit_parts(&self, sign: Option<Part>, numeric: Numeric) -> Vec<Part> {
        let s = &self.settings;
        let plural = numeric.rounded.as_ref().is_none_or(|d: &Decimal| !is_one(&s.data_locale, d));
        let name = s.unit.as_deref().unwrap_or("");
        let suffix = units::suffix(name, &s.unit_display, plural);
        let mut parts = prepend(sign, numeric.parts);
        let trimmed = suffix.trim_start();
        if trimmed.len() != suffix.len() {
            parts.push(Part::new(PartKind::Literal, " "));
        }
        parts.push(Part::new(PartKind::Unit, trimmed));
        parts
    }
}
