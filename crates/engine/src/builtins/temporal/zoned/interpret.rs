use crate::builtins::temporal::iso::{
    date_epoch_days, local_epoch_ns, IsoDate, IsoDateTime, IsoTime, NS_PER_DAY, NS_PER_MIN,
};
use crate::builtins::temporal::options::OffsetOpt;
use crate::builtins::temporal::timezone::{disambiguate, epoch_ns_for, is_valid_epoch_ns, Disambiguation, TimeZone};
use crate::builtins::temporal::units::{round_to_increment, RoundingMode};
use crate::value::JsResult;
use crate::vm::Vm;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Behaviour {
    Option,
    Exact,
    Wall,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MatchMode {
    Exactly,
    Minutes,
}

pub fn start_of_day(vm: &mut Vm, tz: &TimeZone, date: IsoDate) -> JsResult<i128> {
    let dt = IsoDateTime { date, time: IsoTime::MIDNIGHT };
    let possible = tz.possible_epoch_ns(&dt);
    if let Some(first) = possible.first() {
        if !is_valid_epoch_ns(*first) {
            return vm.range_error("date is outside the representable range");
        }
        return Ok(*first);
    }
    let day_before = local_epoch_ns(&dt) - NS_PER_DAY;
    match tz.next_transition(day_before) {
        Some(ns) => Ok(ns),
        None => epoch_ns_for(vm, tz, &dt, Disambiguation::Later),
    }
}

pub struct Interpret {
    pub behaviour: Behaviour,
    pub offset_ns: i128,
    pub disambiguation: Disambiguation,
    pub offset_opt: OffsetOpt,
    pub mode: MatchMode,
}

pub fn interpret_offset(vm: &mut Vm, dt: &IsoDateTime, tz: &TimeZone, i: &Interpret) -> JsResult<i128> {
    let wall =
        i.behaviour == Behaviour::Wall || (i.behaviour == Behaviour::Option && i.offset_opt == OffsetOpt::Ignore);
    if wall {
        return epoch_ns_for(vm, tz, dt, i.disambiguation);
    }
    let local = local_epoch_ns(dt);
    let exact = i.behaviour == Behaviour::Exact || (i.behaviour == Behaviour::Option && i.offset_opt == OffsetOpt::Use);
    if exact {
        let ns = local - i.offset_ns;
        if !is_valid_epoch_ns(ns) {
            return vm.range_error("result is outside the representable range");
        }
        return Ok(ns);
    }
    if date_epoch_days(dt.date).abs() > 100_000_000 {
        return vm.range_error("date is outside the representable range");
    }
    let possible = tz.possible_epoch_ns(dt);
    if possible.iter().any(|ns| !is_valid_epoch_ns(*ns)) {
        return vm.range_error("result is outside the representable range");
    }
    for ns in &possible {
        let candidate = ns_offset(*ns, local);
        if candidate == i.offset_ns {
            return Ok(*ns);
        }
        if i.mode == MatchMode::Minutes
            && round_to_increment(candidate, NS_PER_MIN, RoundingMode::HalfExpand) == i.offset_ns
        {
            return Ok(*ns);
        }
    }
    if i.offset_opt == OffsetOpt::Reject {
        return vm.range_error("offset does not match the time zone");
    }
    disambiguate(vm, tz, dt, possible, i.disambiguation)
}

fn ns_offset(epoch: i128, local: i128) -> i128 {
    local - epoch
}
