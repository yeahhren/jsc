use fixed_decimal::{SignedRoundingMode, UnsignedRoundingMode};
use icu_locale::Locale;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    Decimal,
    Percent,
    Currency,
    Unit,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Notation {
    Standard,
    Scientific,
    Engineering,
    Compact,
}

pub const NOTATION_NAMES: &[&str] = &["standard", "scientific", "engineering", "compact"];

impl Notation {
    pub fn parse(s: &str) -> Notation {
        match s {
            "scientific" => Notation::Scientific,
            "engineering" => Notation::Engineering,
            "compact" => Notation::Compact,
            _ => Notation::Standard,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Notation::Standard => "standard",
            Notation::Scientific => "scientific",
            Notation::Engineering => "engineering",
            Notation::Compact => "compact",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SignDisplay {
    Auto,
    Never,
    Always,
    ExceptZero,
    Negative,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Grouping {
    Off,
    Auto,
    Always,
    Min2,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RoundKind {
    Fraction,
    Significant,
    MorePrecision,
    LessPrecision,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RoundMode {
    Ceil,
    Floor,
    Expand,
    Trunc,
    HalfCeil,
    HalfFloor,
    HalfExpand,
    HalfTrunc,
    HalfEven,
}

pub const ROUND_MODE_NAMES: &[&str] =
    &["ceil", "floor", "expand", "trunc", "halfCeil", "halfFloor", "halfExpand", "halfTrunc", "halfEven"];

impl RoundMode {
    pub fn parse(s: &str) -> RoundMode {
        match s {
            "ceil" => RoundMode::Ceil,
            "floor" => RoundMode::Floor,
            "expand" => RoundMode::Expand,
            "trunc" => RoundMode::Trunc,
            "halfCeil" => RoundMode::HalfCeil,
            "halfFloor" => RoundMode::HalfFloor,
            "halfTrunc" => RoundMode::HalfTrunc,
            "halfEven" => RoundMode::HalfEven,
            _ => RoundMode::HalfExpand,
        }
    }

    pub fn name(self) -> &'static str {
        ROUND_MODE_NAMES[self as usize]
    }

    pub fn signed(self) -> SignedRoundingMode {
        match self {
            RoundMode::Ceil => SignedRoundingMode::Ceil,
            RoundMode::Floor => SignedRoundingMode::Floor,
            RoundMode::Expand => SignedRoundingMode::Unsigned(UnsignedRoundingMode::Expand),
            RoundMode::Trunc => SignedRoundingMode::Unsigned(UnsignedRoundingMode::Trunc),
            RoundMode::HalfCeil => SignedRoundingMode::HalfCeil,
            RoundMode::HalfFloor => SignedRoundingMode::HalfFloor,
            RoundMode::HalfExpand => SignedRoundingMode::Unsigned(UnsignedRoundingMode::HalfExpand),
            RoundMode::HalfTrunc => SignedRoundingMode::Unsigned(UnsignedRoundingMode::HalfTrunc),
            RoundMode::HalfEven => SignedRoundingMode::Unsigned(UnsignedRoundingMode::HalfEven),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Digits {
    pub min_int: u32,
    pub min_frac: u32,
    pub max_frac: u32,
    pub min_sig: u32,
    pub max_sig: u32,
    pub kind: RoundKind,
    pub priority: &'static str,
    pub increment: u32,
    pub mode: RoundMode,
    pub strip_trailing: bool,
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub locale: Locale,
    pub data_locale: Locale,
    pub numbering_system: String,
    pub style: Style,
    pub currency: Option<String>,
    pub currency_display: String,
    pub currency_sign: String,
    pub unit: Option<String>,
    pub unit_display: String,
    pub notation: Notation,
    pub compact_display: String,
    pub sign_display: SignDisplay,
    pub grouping: Grouping,
    pub digits: Digits,
}

impl Settings {
    pub fn for_plural(
        locale: Locale,
        data_locale: Locale,
        notation: Notation,
        compact_display: String,
        digits: Digits,
    ) -> Settings {
        Settings {
            locale,
            data_locale,
            numbering_system: "latn".into(),
            style: Style::Decimal,
            currency: None,
            currency_display: "symbol".into(),
            currency_sign: "standard".into(),
            unit: None,
            unit_display: "short".into(),
            notation,
            compact_display,
            sign_display: SignDisplay::Auto,
            grouping: Grouping::Off,
            digits,
        }
    }
}

impl Settings {
    pub fn plain(locale: Locale, data_locale: Locale, numbering_system: String, digits: Digits) -> Settings {
        let mut s = Settings::for_plural(locale, data_locale, Notation::Standard, "short".into(), digits);
        s.numbering_system = numbering_system;
        s
    }
}
