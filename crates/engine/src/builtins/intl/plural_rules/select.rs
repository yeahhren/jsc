use super::PluralRulesData;
use crate::builtins::intl::number_format::plural::category_name;
use crate::builtins::intl::number_format::Num;
use icu_plurals::PluralOperands;

fn operands(data: &PluralRulesData, n: &Num) -> Option<PluralOperands> {
    if !matches!(n, Num::Fin(_)) {
        return None;
    }
    let numeric = data.formatter.numeric(n);
    let rounded = numeric.rounded?;
    Some(PluralOperands::from_significand_and_exponent(&rounded.absolute, numeric.exponent.max(0) as u8))
}

pub fn select(data: &PluralRulesData, n: &Num) -> &'static str {
    match operands(data, n) {
        Some(o) => category_name(data.rules.category_for(o)),
        None => "other",
    }
}

pub fn select_range(data: &PluralRulesData, x: &Num, y: &Num) -> &'static str {
    let (Some(a), Some(b)) = (operands(data, x), operands(data, y)) else {
        return "other";
    };
    match &data.ranges {
        Some(r) => category_name(r.category_for_range(a, b)),
        None => category_name(data.rules.category_for(b)),
    }
}

pub fn categories(data: &PluralRulesData) -> Vec<&'static str> {
    let mut names: Vec<&'static str> = data.rules.categories().map(category_name).collect();
    let order = ["zero", "one", "two", "few", "many", "other"];
    names.sort_by_key(|n| order.iter().position(|o| o == n));
    names.dedup();
    names
}
