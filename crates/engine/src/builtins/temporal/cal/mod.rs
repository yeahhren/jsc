mod convert;
mod fields;
mod info;
mod math;
mod reference;

pub use fields::{date_from_fields, month_day_from_fields, year_month_from_fields};
pub use info::info;
pub use math::{add, until};
pub use reference::{month_day_reference, year_month_reference};

use icu_calendar::AnyCalendarKind;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Cal {
    #[default]
    Iso,
    Gregory,
    Buddhist,
    Chinese,
    Coptic,
    Dangi,
    Ethiopic,
    EthioAa,
    Hebrew,
    Indian,
    IslamicCivil,
    IslamicTbla,
    IslamicUmalqura,
    Japanese,
    Persian,
    Roc,
}

const ALL: [(Cal, &str); 16] = [
    (Cal::Iso, "iso8601"),
    (Cal::Gregory, "gregory"),
    (Cal::Buddhist, "buddhist"),
    (Cal::Chinese, "chinese"),
    (Cal::Coptic, "coptic"),
    (Cal::Dangi, "dangi"),
    (Cal::Ethiopic, "ethiopic"),
    (Cal::EthioAa, "ethioaa"),
    (Cal::Hebrew, "hebrew"),
    (Cal::Indian, "indian"),
    (Cal::IslamicCivil, "islamic-civil"),
    (Cal::IslamicTbla, "islamic-tbla"),
    (Cal::IslamicUmalqura, "islamic-umalqura"),
    (Cal::Japanese, "japanese"),
    (Cal::Persian, "persian"),
    (Cal::Roc, "roc"),
];

impl Cal {
    pub fn parse(id: &str) -> Option<Cal> {
        let lower = id.to_ascii_lowercase();
        let canonical = match lower.as_str() {
            "islamicc" => "islamic-civil",
            "ethiopic-amete-alem" => "ethioaa",
            other => other,
        };
        ALL.iter().find(|(_, name)| *name == canonical).map(|(cal, _)| *cal)
    }

    pub fn id(self) -> &'static str {
        ALL.iter().find(|(cal, _)| *cal == self).map_or("iso8601", |(_, name)| name)
    }

    pub fn is_iso(self) -> bool {
        self == Cal::Iso
    }

    pub fn has_eras(self) -> bool {
        !matches!(self, Cal::Iso | Cal::Chinese | Cal::Dangi)
    }

    fn kind(self) -> AnyCalendarKind {
        match self {
            Cal::Iso => AnyCalendarKind::Iso,
            Cal::Gregory => AnyCalendarKind::Gregorian,
            Cal::Buddhist => AnyCalendarKind::Buddhist,
            Cal::Chinese => AnyCalendarKind::Chinese,
            Cal::Coptic => AnyCalendarKind::Coptic,
            Cal::Dangi => AnyCalendarKind::Dangi,
            Cal::Ethiopic => AnyCalendarKind::Ethiopian,
            Cal::EthioAa => AnyCalendarKind::EthiopianAmeteAlem,
            Cal::Hebrew => AnyCalendarKind::Hebrew,
            Cal::Indian => AnyCalendarKind::Indian,
            Cal::IslamicCivil => AnyCalendarKind::HijriTabularTypeIIFriday,
            Cal::IslamicTbla => AnyCalendarKind::HijriTabularTypeIIThursday,
            Cal::IslamicUmalqura => AnyCalendarKind::HijriUmmAlQura,
            Cal::Japanese => AnyCalendarKind::Japanese,
            Cal::Persian => AnyCalendarKind::Persian,
            Cal::Roc => AnyCalendarKind::Roc,
        }
    }
}
