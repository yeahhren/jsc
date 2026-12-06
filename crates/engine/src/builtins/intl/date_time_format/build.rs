use super::adjust::{filter, fixups};
use super::components::Kind;
use super::day_period::{append_year_suffix, apply, flexible_name};
use super::fieldset::{build as build_fieldset, Spec};
use super::input::{at_instant, FormatInput};
use super::render::{flatten, Piece};
use super::DateTimeFormatData;
use crate::builtins::intl::number_format::numbering::decimal_separator;
use crate::builtins::intl::tag::set_keyword;
use crate::builtins::intl::wparts::Collector;
use crate::builtins::temporal::iso::date_epoch_days;
use crate::builtins::temporal::timezone::TimeZone;
use icu_calendar::types::RataDie;
use icu_calendar::{Date, Iso};
use icu_datetime::fieldsets::enums::CompositeFieldSet;
use icu_datetime::preferences::HourCycle;
use icu_datetime::unchecked::DateTimeInputUnchecked;
use icu_datetime::{DateTimeFormatter, DateTimeFormatterPreferences};
use icu_time::zone::{IanaParser, UtcOffset, ZoneNameTimestamp};
use icu_time::{Time, TimeZone as IcuZone};
use writeable::{TryWriteable, Writeable};

pub struct Built {
    pub formatter: DateTimeFormatter<CompositeFieldSet>,
    pub prefs: DateTimeFormatterPreferences,
    pub spec: Spec,
    pub numbering: String,
    pub h24: bool,
    pub short_year: bool,
}

fn preferences(data: &DateTimeFormatData) -> DateTimeFormatterPreferences {
    let mut locale = data.data_locale.clone();
    set_keyword(&mut locale, "ca", &data.calendar);
    set_keyword(&mut locale, "nu", &data.numbering);
    let mut prefs = DateTimeFormatterPreferences::from(&locale);
    prefs.hour_cycle = Some(match data.hour_cycle {
        "h11" => HourCycle::H11,
        "h12" => HourCycle::H12,
        _ => HourCycle::H23,
    });
    prefs
}

const UNIX_EPOCH_RATA_DIE: i64 = 719_163;

pub fn icu_date_time(input: &FormatInput) -> Option<(Date<Iso>, Time)> {
    let t = input.local.time;
    let days = date_epoch_days(input.local.date);
    let date = Date::from_rata_die(RataDie::new(days + UNIX_EPOCH_RATA_DIE), Iso);
    let nanos = t.millisecond as u32 * 1_000_000 + t.microsecond as u32 * 1000 + t.nanosecond as u32;
    let time = Time::try_new(t.hour, t.minute, t.second, nanos).ok()?;
    Some((date, time))
}

impl Built {
    pub fn new(data: &DateTimeFormatData, spec: Spec, kind: Kind) -> Option<Built> {
        let fields = build_fieldset(&spec, kind);
        let mut prefs = preferences(data);
        let formatter = match DateTimeFormatter::try_new(prefs, fields) {
            Ok(f) => f,
            Err(_) => {
                prefs.calendar_algorithm = None;
                DateTimeFormatter::try_new(prefs, fields).ok()?
            }
        };
        let mut built = Built {
            formatter,
            prefs,
            spec,
            numbering: data.numbering.clone(),
            h24: data.hour_cycle == "h24",
            short_year: false,
        };
        built.short_year = built.spec.date_style == Some("short") && built.pattern_has_short_year(data);
        Some(built)
    }

    fn pattern_has_short_year(&self, data: &DateTimeFormatData) -> bool {
        let sample = at_instant(data, 1_709_641_200_000_000_000, Kind::Instant);
        let Some(u) = self.icu_input(data, &sample) else {
            return false;
        };
        let pattern = self.formatter.format_unchecked(u).pattern().write_to_string().to_string();
        pattern.contains("yy") && !pattern.contains("yyy")
    }

    pub fn icu_input(&self, data: &DateTimeFormatData, input: &FormatInput) -> Option<DateTimeInputUnchecked> {
        let (iso, time) = icu_date_time(input)?;
        let date = iso.to_calendar(self.formatter.calendar());
        let mut u = DateTimeInputUnchecked::default();
        u.set_date_fields_unchecked(date);
        u.set_time_fields(time);
        if let Some(ns) = input.instant_ns {
            let id = match &data.zone {
                TimeZone::Named(name) => IanaParser::new().parse(name),
                TimeZone::Offset(_) => IcuZone::UNKNOWN,
            };
            u.set_time_zone_id(id);
            if let Ok(offset) = UtcOffset::try_from_seconds(input.offset_seconds) {
                u.set_time_zone_utc_offset(offset);
            }
            u.set_time_zone_name_timestamp(ZoneNameTimestamp::from_epoch_seconds(ns.div_euclid(1_000_000_000) as i64));
        }
        Some(u)
    }

    pub fn pieces(&self, data: &DateTimeFormatData, input: &FormatInput) -> Vec<Piece> {
        let Some(u) = self.icu_input(data, input) else {
            return Vec::new();
        };
        let mut c = Collector::default();
        let _ = self.formatter.format_unchecked(u).try_write_to_parts(&mut c);
        self.finish(data, flatten(&c), input, input)
    }

    fn localize_decimal(&self, data: &DateTimeFormatData, pieces: &mut [Piece]) {
        let Some(index) = pieces.iter().position(|p| p.kind == "fractionalSecond") else {
            return;
        };
        if index == 0 || pieces[index - 1].kind != "literal" {
            return;
        }
        pieces[index - 1].text = decimal_separator(&data.numbering);
    }

    pub fn finish(
        &self,
        data: &DateTimeFormatData,
        pieces: Vec<Piece>,
        a: &FormatInput,
        b: &FormatInput,
    ) -> Vec<Piece> {
        let styled = self.spec.date_style.is_some() || self.spec.time_style.is_some();
        let mut pieces = if styled { pieces } else { filter(pieces, &self.spec.comps) };
        fixups(&mut pieces, &self.spec.comps, &self.numbering, self.h24, self.short_year);
        if !styled {
            self.override_names(data, a, b, &mut pieces);
        }
        self.localize_decimal(data, &mut pieces);
        for piece in pieces.iter_mut().filter(|p| p.kind == "timeZoneName" && p.text == "GMT+0") {
            piece.text = "GMT".to_string();
        }
        append_year_suffix(&mut pieces, data.data_locale.id.language.as_str());
        if let Some(width) = self.spec.comps.day_period {
            if let Some(name) = flexible_name(data.data_locale.id.language.as_str(), width, &a.local.time) {
                apply(&mut pieces, name);
            }
        }
        pieces
    }
}
