use super::options::{
    get_rounding_increment, get_rounding_mode, get_unit_option, validate_increment, validate_unit, Opts,
};
use super::units::{RoundingMode, Unit, UnitGroup, UnitOpt};
use crate::value::JsResult;
use crate::vm::Vm;

pub struct Settings {
    pub largest: Unit,
    pub smallest: Unit,
    pub inc: i128,
    pub mode: RoundingMode,
}

pub fn difference_settings(
    vm: &mut Vm,
    since: bool,
    opts: &Opts,
    group: UnitGroup,
    disallowed: &[Unit],
    fallback_smallest: Unit,
    default_largest: Unit,
) -> JsResult<Settings> {
    let largest = get_unit_option(vm, opts, "largestUnit")?;
    let inc = get_rounding_increment(vm, opts)?;
    let mut mode = get_rounding_mode(vm, opts, RoundingMode::Trunc)?;
    let smallest = get_unit_option(vm, opts, "smallestUnit")?;
    let largest = validate_unit(vm, largest, group, true)?;
    if matches!(largest, UnitOpt::Unit(u) if disallowed.contains(&u)) {
        return vm.range_error("largestUnit is not allowed here");
    }
    let smallest = validate_unit(vm, smallest, group, false)?;
    let smallest = match smallest {
        UnitOpt::Unit(u) => u,
        _ => fallback_smallest,
    };
    if disallowed.contains(&smallest) {
        return vm.range_error("smallestUnit is not allowed here");
    }
    let default = default_largest.max(smallest);
    let largest = match largest {
        UnitOpt::Unit(u) => u,
        _ => default,
    };
    if largest.max(smallest) != largest {
        return vm.range_error("largestUnit must be larger than smallestUnit");
    }
    if let Some(max) = smallest.max_increment() {
        validate_increment(vm, inc, max, false)?;
    }
    if since {
        mode = mode.negate();
    }
    Ok(Settings { largest, smallest, inc, mode })
}

pub struct RoundInputs {
    pub inc: i128,
    pub mode: RoundingMode,
    pub smallest: Unit,
}

pub fn round_inputs(vm: &mut Vm, opts: &Opts, allow_day: bool, instant_style: bool) -> JsResult<RoundInputs> {
    let inc = get_rounding_increment(vm, opts)?;
    let mode = get_rounding_mode(vm, opts, RoundingMode::HalfExpand)?;
    let smallest = get_unit_option(vm, opts, "smallestUnit")?;
    let group = if allow_day { UnitGroup::DateTime } else { UnitGroup::Time };
    let smallest = validate_unit(vm, smallest, group, false)?;
    let smallest = match smallest {
        UnitOpt::Unit(u) if u.is_time() || (allow_day && u == Unit::Day) => u,
        UnitOpt::Unset => return vm.range_error("smallestUnit is required"),
        _ => return vm.range_error("smallestUnit is not allowed here"),
    };
    if smallest == Unit::Day {
        validate_increment(vm, inc, 1, true)?;
    } else if instant_style {
        validate_increment(vm, inc, super::iso::NS_PER_DAY / smallest.ns(), true)?;
    } else if let Some(max) = smallest.max_increment() {
        validate_increment(vm, inc, max, false)?;
    }
    Ok(RoundInputs { inc, mode, smallest })
}
