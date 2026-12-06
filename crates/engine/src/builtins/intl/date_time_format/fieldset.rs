use super::components::{Components, Kind};
use icu_datetime::fieldbag::field::{Day, Hour, Minute, Second};
use icu_datetime::fieldbag::field::{DayPeriod, Era, FractionalSecondDigits, Month, TimeZoneName, Weekday, Year};
use icu_datetime::fieldbag::DateTimeFieldBag;
use icu_datetime::fieldsets::builder::{DateFields, FieldSetBuilder, ZoneStyle};
use icu_datetime::fieldsets::enums::CompositeFieldSet;
use icu_datetime::options::{Length, TimePrecision};

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Spec {
    pub comps: Components,
    pub date_style: Option<&'static str>,
    pub time_style: Option<&'static str>,
}

fn length_for(style: &str) -> Length {
    match style {
        "full" | "long" => Length::Long,
        "medium" => Length::Medium,
        _ => Length::Short,
    }
}

fn date_fields(kind: Kind, style: &str) -> DateFields {
    match kind {
        Kind::PlainYearMonth => DateFields::YM,
        Kind::PlainMonthDay => DateFields::MD,
        _ if style == "full" => DateFields::YMDE,
        _ => DateFields::YMD,
    }
}

fn style_builder(spec: &Spec, kind: Kind) -> FieldSetBuilder {
    let mut b = FieldSetBuilder::new();
    if let Some(ds) = spec.date_style {
        b.date_fields = Some(date_fields(kind, ds));
        b.length = Some(length_for(ds));
    }
    if let Some(ts) = spec.time_style {
        if spec.date_style.is_none() {
            b.length = Some(length_for(ts));
        }
        b.time_precision = Some(if ts == "short" { TimePrecision::Minute } else { TimePrecision::Second });
        if matches!(kind, Kind::Instant | Kind::Moment) {
            match ts {
                "full" => b.zone_style = Some(ZoneStyle::SpecificLong),
                "long" => b.zone_style = Some(ZoneStyle::SpecificShort),
                _ => {}
            }
        }
    }
    b
}

fn bag(c: &Components) -> DateTimeFieldBag {
    let mut b = DateTimeFieldBag::default();
    b.era = c.era.map(|v| match v {
        "long" => Era::Long,
        "narrow" => Era::Narrow,
        _ => Era::Short,
    });
    b.year = c.year.map(|v| if v == "2-digit" { Year::TwoDigit } else { Year::Numeric });
    b.month = c.month.map(|v| match v {
        "2-digit" => Month::TwoDigit,
        "narrow" => Month::Narrow,
        "short" => Month::Short,
        "long" => Month::Long,
        _ => Month::Numeric,
    });
    b.day = c.day.map(|v| if v == "2-digit" { Day::TwoDigit } else { Day::Numeric });
    b.weekday = c.weekday.map(|v| match v {
        "long" => Weekday::Long,
        "narrow" => Weekday::Narrow,
        _ => Weekday::Short,
    });
    b.day_period = c.day_period.map(|v| match v {
        "long" => DayPeriod::FlexibleLong,
        "narrow" => DayPeriod::FlexibleNarrow,
        _ => DayPeriod::FlexibleShort,
    });
    b.hour = c.hour.map(|v| if v == "2-digit" { Hour::TwoDigit } else { Hour::Numeric });
    b.minute = c.minute.map(|v| if v == "2-digit" { Minute::TwoDigit } else { Minute::Numeric });
    b.second = c.second.map(|v| if v == "2-digit" { Second::TwoDigit } else { Second::Numeric });
    b.fractional_second_digits = c.fractional.map(|n| match n {
        1 => FractionalSecondDigits::F1,
        2 => FractionalSecondDigits::F2,
        _ => FractionalSecondDigits::F3,
    });
    b.time_zone_name = c.zone_name.map(|v| match v {
        "long" => TimeZoneName::LongSpecific,
        "shortOffset" => TimeZoneName::ShortOffset,
        "longOffset" => TimeZoneName::LongOffset,
        "shortGeneric" => TimeZoneName::ShortGeneric,
        "longGeneric" => TimeZoneName::LongGeneric,
        _ => TimeZoneName::ShortSpecific,
    });
    b
}

pub fn build(spec: &Spec, kind: Kind) -> CompositeFieldSet {
    let builder = if spec.date_style.is_some() || spec.time_style.is_some() {
        style_builder(spec, kind)
    } else {
        bag(&spec.comps).to_field_set_builder()
    };
    builder.build_composite().unwrap_or_else(|_| fallback())
}

fn fallback() -> CompositeFieldSet {
    bag(&Components::defaults_for(Kind::Instant)).to_composite_field_set()
}
