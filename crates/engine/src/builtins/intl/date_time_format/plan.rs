use super::components::{Components, Defaults, Kind, Required};
use super::fieldset::Spec;
use super::DateTimeFormatData;

fn needs_defaults(e: &Components, required: Required) -> bool {
    let date = matches!(required, Required::Any | Required::Date) && e.has_date();
    let time = matches!(required, Required::Any | Required::Time) && e.has_time();
    !(date || time)
}

fn styled(data: &DateTimeFormatData, kind: Kind) -> Option<Spec> {
    let (date, time) = (data.date_style, data.time_style);
    let spec = |d, t| Some(Spec { comps: Components::default(), date_style: d, time_style: t });
    match kind {
        Kind::Instant | Kind::Moment | Kind::PlainDateTime => spec(date, time),
        Kind::PlainDate | Kind::PlainYearMonth | Kind::PlainMonthDay => date.and_then(|d| spec(Some(d), None)),
        Kind::PlainTime => time.and_then(|t| spec(None, Some(t))),
    }
}

pub fn plan(data: &DateTimeFormatData, kind: Kind) -> Option<Spec> {
    if data.date_style.is_some() || data.time_style.is_some() {
        return styled(data, kind);
    }
    let explicit = &data.explicit;
    let defaults = needs_defaults(explicit, data.required);
    let comps = if matches!(kind, Kind::Instant | Kind::Moment) {
        let mut c = explicit.clone();
        if defaults {
            c.apply_defaults(if kind == Kind::Moment { Defaults::All } else { data.defaults });
        }
        c
    } else {
        let mut c = explicit.restrict(kind);
        if defaults {
            let base = Components::defaults_for(kind);
            c.year = c.year.or(base.year);
            c.month = c.month.or(base.month);
            c.day = c.day.or(base.day);
            c.hour = c.hour.or(base.hour);
            c.minute = c.minute.or(base.minute);
            c.second = c.second.or(base.second);
            c = c.restrict(kind);
        } else if !c.has_date() && !c.has_time() {
            return None;
        }
        c
    };
    Some(Spec { comps, date_style: None, time_style: None })
}

pub fn has_hour(spec: &Spec) -> bool {
    spec.comps.hour.is_some() || spec.time_style.is_some()
}
