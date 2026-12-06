use super::settings::{Digits, Notation, RoundKind, RoundMode, ROUND_MODE_NAMES};
use crate::builtins::intl::options::{default_number_option, Opts};
use crate::value::{JsResult, Value};
use crate::vm::Vm;

const INCREMENTS: &[u32] = &[1, 2, 5, 10, 20, 25, 50, 100, 200, 250, 500, 1000, 2000, 2500, 5000];

fn fraction_pair(
    vm: &mut Vm,
    mnfd: &Value,
    mxfd: &Value,
    mnfd_default: u32,
    mxfd_default: u32,
) -> JsResult<(u32, u32)> {
    let mn = default_number_option(vm, mnfd, 0.0, 100.0, "minimumFractionDigits")?;
    let mx = default_number_option(vm, mxfd, 0.0, 100.0, "maximumFractionDigits")?;
    Ok(match (mn, mx) {
        (None, None) => (mnfd_default, mxfd_default),
        (None, Some(mx)) => ((mnfd_default as f64).min(mx) as u32, mx as u32),
        (Some(mn), None) => (mn as u32, (mxfd_default as f64).max(mn) as u32),
        (Some(mn), Some(mx)) => {
            if mn > mx {
                return vm.range_error("minimumFractionDigits is greater than maximumFractionDigits");
            }
            (mn as u32, mx as u32)
        }
    })
}

pub fn read_digits(
    vm: &mut Vm,
    opts: &Opts,
    mnfd_default: u32,
    mut mxfd_default: u32,
    notation: Notation,
) -> JsResult<Digits> {
    let min_int = opts.number(vm, "minimumIntegerDigits", 1.0, 21.0)?.unwrap_or(1.0) as u32;
    let mnfd = opts.raw(vm, "minimumFractionDigits")?;
    let mxfd = opts.raw(vm, "maximumFractionDigits")?;
    let mnsd = opts.raw(vm, "minimumSignificantDigits")?;
    let mxsd = opts.raw(vm, "maximumSignificantDigits")?;
    let increment = opts.number(vm, "roundingIncrement", 1.0, 5000.0)?.unwrap_or(1.0) as u32;
    if !INCREMENTS.contains(&increment) {
        return vm.range_error("roundingIncrement value is out of range");
    }
    let mode = RoundMode::parse(&opts.string_or(vm, "roundingMode", ROUND_MODE_NAMES, "halfExpand")?);
    let priority = opts.string_or(vm, "roundingPriority", &["auto", "morePrecision", "lessPrecision"], "auto")?;
    let trailing = opts.string_or(vm, "trailingZeroDisplay", &["auto", "stripIfInteger"], "auto")?;
    if increment != 1 {
        mxfd_default = mnfd_default;
    }
    let has_sd = !mnsd.is_undefined() || !mxsd.is_undefined();
    let has_fd = !mnfd.is_undefined() || !mxfd.is_undefined();
    let mut need_sd = true;
    let mut need_fd = true;
    if priority == "auto" {
        need_sd = has_sd;
        if need_sd || (!has_fd && notation == Notation::Compact) {
            need_fd = false;
        }
    }
    let (mut min_sig, mut max_sig) = (1, 21);
    if need_sd && has_sd {
        let mn = default_number_option(vm, &mnsd, 1.0, 21.0, "minimumSignificantDigits")?.unwrap_or(1.0);
        let mx = default_number_option(vm, &mxsd, mn, 21.0, "maximumSignificantDigits")?.unwrap_or(21.0);
        min_sig = mn as u32;
        max_sig = mx as u32;
    }
    let (mut min_frac, mut max_frac) = (mnfd_default, mxfd_default);
    if need_fd && has_fd {
        (min_frac, max_frac) = fraction_pair(vm, &mnfd, &mxfd, mnfd_default, mxfd_default)?;
    }
    let (kind, computed) = if !need_sd && !need_fd {
        (min_frac, max_frac, min_sig, max_sig) = (0, 0, 1, 2);
        (RoundKind::MorePrecision, "morePrecision")
    } else if priority == "morePrecision" {
        (RoundKind::MorePrecision, "morePrecision")
    } else if priority == "lessPrecision" {
        (RoundKind::LessPrecision, "lessPrecision")
    } else if has_sd {
        (RoundKind::Significant, "auto")
    } else {
        (RoundKind::Fraction, "auto")
    };
    if increment != 1 {
        if kind != RoundKind::Fraction {
            return vm.type_error("roundingIncrement requires fraction digit rounding");
        }
        if max_frac != min_frac {
            return vm.range_error("roundingIncrement requires equal minimum and maximum fraction digits");
        }
    }
    Ok(Digits {
        min_int,
        min_frac,
        max_frac,
        min_sig,
        max_sig,
        kind,
        priority: computed,
        increment,
        mode,
        strip_trailing: trailing == "stripIfInteger",
    })
}
