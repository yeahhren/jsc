use crate::builtins::intl::data::lists::UNITS;

struct Names {
    unit: &'static str,
    short: (&'static str, &'static str),
    narrow: &'static str,
    long: (&'static str, &'static str),
}

macro_rules! n {
    ($u:literal, $s1:literal, $s2:literal, $n:literal, $l1:literal, $l2:literal) => {
        Names { unit: $u, short: ($s1, $s2), narrow: $n, long: ($l1, $l2) }
    };
}

const TABLE: &[Names] = &[
    n!("acre", " ac", " ac", "ac", " acre", " acres"),
    n!("bit", " bit", " bit", "bit", " bit", " bits"),
    n!("byte", " byte", " byte", "B", " byte", " bytes"),
    n!("celsius", "°C", "°C", "°C", " degree Celsius", " degrees Celsius"),
    n!("centimeter", " cm", " cm", "cm", " centimeter", " centimeters"),
    n!("day", " day", " days", "d", " day", " days"),
    n!("degree", " deg", " deg", "°", " degree", " degrees"),
    n!("fahrenheit", "°F", "°F", "°", " degree Fahrenheit", " degrees Fahrenheit"),
    n!("fluid-ounce", " fl oz", " fl oz", "fl oz", " fluid ounce", " fluid ounces"),
    n!("foot", " ft", " ft", "′", " foot", " feet"),
    n!("gallon", " gal", " gal", "gal", " gallon", " gallons"),
    n!("gigabit", " Gb", " Gb", "Gb", " gigabit", " gigabits"),
    n!("gigabyte", " GB", " GB", "GB", " gigabyte", " gigabytes"),
    n!("gram", " g", " g", "g", " gram", " grams"),
    n!("hectare", " ha", " ha", "ha", " hectare", " hectares"),
    n!("hour", " hr", " hr", "h", " hour", " hours"),
    n!("inch", " in", " in", "″", " inch", " inches"),
    n!("kilobit", " kb", " kb", "kb", " kilobit", " kilobits"),
    n!("kilobyte", " kB", " kB", "kB", " kilobyte", " kilobytes"),
    n!("kilogram", " kg", " kg", "kg", " kilogram", " kilograms"),
    n!("kilometer", " km", " km", "km", " kilometer", " kilometers"),
    n!("liter", " L", " L", "L", " liter", " liters"),
    n!("megabit", " Mb", " Mb", "Mb", " megabit", " megabits"),
    n!("megabyte", " MB", " MB", "MB", " megabyte", " megabytes"),
    n!("meter", " m", " m", "m", " meter", " meters"),
    n!("microsecond", " μs", " μs", "μs", " microsecond", " microseconds"),
    n!("mile", " mi", " mi", "mi", " mile", " miles"),
    n!("mile-scandinavian", " smi", " smi", "smi", " mile-scandinavian", " miles-scandinavian"),
    n!("milliliter", " mL", " mL", "mL", " milliliter", " milliliters"),
    n!("millimeter", " mm", " mm", "mm", " millimeter", " millimeters"),
    n!("millisecond", " ms", " ms", "ms", " millisecond", " milliseconds"),
    n!("minute", " min", " min", "m", " minute", " minutes"),
    n!("month", " mth", " mths", "m", " month", " months"),
    n!("nanosecond", " ns", " ns", "ns", " nanosecond", " nanoseconds"),
    n!("ounce", " oz", " oz", "oz", " ounce", " ounces"),
    n!("percent", "%", "%", "%", " percent", " percent"),
    n!("petabyte", " PB", " PB", "PB", " petabyte", " petabytes"),
    n!("pound", " lb", " lb", "#", " pound", " pounds"),
    n!("second", " sec", " sec", "s", " second", " seconds"),
    n!("stone", " st", " st", "st", " stone", " stone"),
    n!("terabit", " Tb", " Tb", "Tb", " terabit", " terabits"),
    n!("terabyte", " TB", " TB", "TB", " terabyte", " terabytes"),
    n!("week", " wk", " wks", "w", " week", " weeks"),
    n!("yard", " yd", " yd", "yd", " yard", " yards"),
    n!("year", " yr", " yrs", "y", " year", " years"),
];

pub fn is_simple(unit: &str) -> bool {
    UNITS.contains(&unit)
}

pub fn is_valid(unit: &str) -> bool {
    match unit.split_once("-per-") {
        Some((a, b)) => is_simple(a) && is_simple(b),
        None => is_simple(unit),
    }
}

fn simple(unit: &str, display: &str, plural: bool) -> String {
    let Some(n) = TABLE.iter().find(|n| n.unit == unit) else {
        return format!(" {unit}");
    };
    match display {
        "narrow" => n.narrow.to_string(),
        "long" => if plural { n.long.1 } else { n.long.0 }.to_string(),
        _ => if plural { n.short.1 } else { n.short.0 }.to_string(),
    }
}

pub fn suffix(unit: &str, display: &str, plural: bool) -> String {
    let Some((numerator, denominator)) = unit.split_once("-per-") else {
        return simple(unit, display, plural);
    };
    match (numerator, denominator, display) {
        ("kilometer", "hour", "long") => return format!(" kilometer{} per hour", if plural { "s" } else { "" }),
        ("kilometer", "hour", "narrow") => return "km/h".to_string(),
        ("kilometer", "hour", _) => return " km/h".to_string(),
        ("mile", "hour", "long") => return format!(" mile{} per hour", if plural { "s" } else { "" }),
        ("mile", "hour", "narrow") => return "mph".to_string(),
        ("mile", "hour", _) => return " mph".to_string(),
        _ => {}
    }
    let top = simple(numerator, display, plural);
    let bottom = simple(denominator, display, false);
    if display == "long" {
        format!("{top} per{bottom}")
    } else {
        format!("{top}/{}", bottom.trim_start())
    }
}
