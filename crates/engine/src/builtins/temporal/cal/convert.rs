use super::Cal;
use crate::builtins::temporal::iso::{date_epoch_days, date_from_epoch_days, IsoDate};
use icu_calendar::types::RataDie;
use icu_calendar::{AnyCalendar, Date, Ref};
use std::cell::RefCell;

pub type IcuDate = Date<Ref<'static, AnyCalendar>>;

const UNIX_EPOCH_RATA_DIE: i64 = 719_163;

thread_local! {
    static CALENDARS: RefCell<[Option<&'static AnyCalendar>; 16]> = const { RefCell::new([None; 16]) };
}

pub fn calendar(cal: Cal) -> Ref<'static, AnyCalendar> {
    let found = CALENDARS.with(|cache| {
        let mut cache = cache.borrow_mut();
        *cache[cal as usize].get_or_insert_with(|| Box::leak(Box::new(AnyCalendar::new(cal.kind()))))
    });
    Ref(found)
}

pub fn to_icu(cal: Cal, iso: IsoDate) -> IcuDate {
    Date::from_rata_die(RataDie::new(date_epoch_days(iso) + UNIX_EPOCH_RATA_DIE), calendar(cal))
}

pub fn from_icu(date: &IcuDate) -> IsoDate {
    date_from_epoch_days(date.to_rata_die().to_i64_date() - UNIX_EPOCH_RATA_DIE)
}
