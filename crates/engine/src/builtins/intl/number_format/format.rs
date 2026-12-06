use super::engine::Engine;
use super::localized::Localized;
use super::notation::{numeric_parts, Numeric};
use super::part::{join, Part, PartKind};
use super::settings::{Settings, SignDisplay, Style};
use super::value::Num;

pub struct Formatter {
    pub settings: Settings,
    pub engine: Engine,
    pub localized: Localized,
}

fn sign_kind(display: SignDisplay, negative: bool, zero: bool, nan: bool) -> Option<PartKind> {
    let plus = Some(PartKind::PlusSign);
    let minus = Some(PartKind::MinusSign);
    match display {
        SignDisplay::Never => None,
        SignDisplay::Auto => negative.then_some(PartKind::MinusSign),
        SignDisplay::Always => {
            if negative {
                minus
            } else {
                plus
            }
        }
        SignDisplay::ExceptZero => {
            if zero || nan {
                None
            } else if negative {
                minus
            } else {
                plus
            }
        }
        SignDisplay::Negative => (negative && !zero).then_some(PartKind::MinusSign),
    }
}

impl Formatter {
    pub fn new(settings: Settings) -> Formatter {
        let engine = Engine::new(&settings);
        let localized = Localized::new(&settings);
        Formatter { settings, engine, localized }
    }

    pub fn numeric(&self, n: &Num) -> Numeric {
        numeric_parts(&self.engine, &self.settings, n)
    }

    pub fn format_parts(&self, n: &Num) -> Vec<Part> {
        let numeric = self.numeric(n);
        self.assemble(n, numeric)
    }

    pub fn format(&self, n: &Num) -> String {
        join(&self.format_parts(n))
    }

    pub fn assemble(&self, n: &Num, numeric: Numeric) -> Vec<Part> {
        let s = &self.settings;
        let nan = matches!(n, Num::NaN);
        let negative = n.is_negative();
        let kind = sign_kind(s.sign_display, negative, numeric.zero, nan);
        let sign =
            kind.map(|k| Part::new(k, if k == PartKind::MinusSign { &self.engine.minus } else { &self.engine.plus }));
        match s.style {
            Style::Decimal => prepend(sign, numeric.parts),
            Style::Percent => self.percent_parts(sign, numeric.parts),
            Style::Currency => self.currency_parts(sign, numeric, negative && kind.is_some()),
            Style::Unit => self.unit_parts(sign, numeric),
        }
    }
}

pub fn prepend(sign: Option<Part>, mut parts: Vec<Part>) -> Vec<Part> {
    if let Some(s) = sign {
        parts.insert(0, s);
    }
    parts
}
