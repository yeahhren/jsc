use super::convert::to_icu;
use super::Cal;
use crate::builtins::temporal::iso::IsoDate;

pub struct Info {
    pub era: Option<String>,
    pub era_year: Option<i32>,
    pub year: i32,
    pub month: u8,
    pub month_code: String,
    pub day: u8,
    pub day_of_year: u16,
    pub days_in_month: u8,
    pub days_in_year: u16,
    pub months_in_year: u8,
    pub in_leap_year: bool,
}

pub fn info(cal: Cal, iso: IsoDate) -> Info {
    let date = to_icu(cal, iso);
    let year = date.year();
    let month = date.month();
    let era = year.era();
    Info {
        era: era.map(|e| e.era.to_string()),
        era_year: era.map(|e| e.year),
        year: year.extended_year(),
        month: month.ordinal,
        month_code: month.to_input().code().0.to_string(),
        day: date.day_of_month().0,
        day_of_year: date.day_of_year().0,
        days_in_month: date.days_in_month(),
        days_in_year: date.days_in_year(),
        months_in_year: date.months_in_year(),
        in_leap_year: date.is_in_leap_year(),
    }
}
