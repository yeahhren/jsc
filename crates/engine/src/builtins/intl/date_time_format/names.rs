use super::build::Built;
use super::components::Components;
use super::input::FormatInput;
use super::render::{flatten, Piece};
use super::DateTimeFormatData;
use crate::builtins::intl::wparts::Collector;
use icu_datetime::fieldsets::builder::{DateFields, FieldSetBuilder};
use icu_datetime::options::Length;
use icu_datetime::DateTimeFormatter;
use writeable::TryWriteable;

fn icu_is_long(c: &Components) -> bool {
    c.month == Some("long") || c.weekday == Some("long")
}

fn icu_width(c: &Components) -> &'static str {
    if icu_is_long(c) {
        "long"
    } else {
        "short"
    }
}

fn first_letter(text: &str) -> String {
    text.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default()
}

impl Built {
    fn named(&self, data: &DateTimeFormatData, input: &FormatInput, kind: &str, width: &str) -> Option<String> {
        let mut b = FieldSetBuilder::new();
        b.date_fields = Some(DateFields::MDE);
        b.length = Some(if width == "long" { Length::Long } else { Length::Medium });
        let set = b.build_composite().ok()?;
        let formatter = DateTimeFormatter::try_new(self.prefs, set).ok()?;
        let u = self.icu_input(data, input)?;
        let mut c = Collector::default();
        let _ = formatter.format_unchecked(u).try_write_to_parts(&mut c);
        let text = flatten(&c).into_iter().find(|p| p.kind == kind)?.text;
        Some(if width == "narrow" { first_letter(&text) } else { text })
    }

    pub fn override_names(&self, data: &DateTimeFormatData, a: &FormatInput, b: &FormatInput, pieces: &mut [Piece]) {
        let c = &self.spec.comps;
        let actual = icu_width(c);
        for piece in pieces.iter_mut() {
            let input = if piece.source == "endRange" { b } else { a };
            match (piece.kind, c.weekday, c.month) {
                ("weekday", Some(width), _) if width != actual => {
                    if let Some(text) = self.named(data, input, "weekday", width) {
                        piece.text = text;
                    }
                }
                ("month", _, Some(width)) if matches!(width, "long" | "short" | "narrow") && width != actual => {
                    if let Some(text) = self.named(data, input, "month", width) {
                        piece.text = text;
                    }
                }
                _ => {}
            }
        }
    }
}
