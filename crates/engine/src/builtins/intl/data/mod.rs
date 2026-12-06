pub mod aliases;
pub mod digits;
pub mod lists;

pub fn digits_of(system: &str) -> Option<&'static str> {
    digits::SIMPLE_DIGITS.iter().find(|(n, _)| *n == system).map(|(_, d)| *d)
}
