use crate::term::{painter, Stream, Tone};
use std::fmt::Display;
use std::io::Write;
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    Error = 1,
    Warn,
    Info,
    Debug,
    Trace,
}

impl Level {
    fn parse(s: &str) -> Option<Level> {
        match s {
            "error" => Some(Level::Error),
            "warn" | "warning" => Some(Level::Warn),
            "info" => Some(Level::Info),
            "debug" => Some(Level::Debug),
            "trace" | "all" => Some(Level::Trace),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warn => "warn",
            Level::Info => "info",
            Level::Debug => "debug",
            Level::Trace => "trace",
        }
    }
}

struct Filter {
    default: Option<Level>,
    targets: Vec<(String, Option<Level>)>,
    json: bool,
}

static FILTER: OnceLock<Filter> = OnceLock::new();

fn parse_filter(spec: &str, json: bool) -> Filter {
    let mut f = Filter { default: Some(Level::Warn), targets: Vec::new(), json };
    for part in spec.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        match part.split_once('=') {
            Some((t, l)) => f.targets.push((t.to_string(), if l == "off" { None } else { Level::parse(l) })),
            None if part == "off" => f.default = None,
            None => {
                if let Some(l) = Level::parse(part) {
                    f.default = Some(l);
                } else {
                    f.targets.push((part.to_string(), Some(Level::Trace)));
                }
            }
        }
    }
    f
}

fn filter() -> &'static Filter {
    FILTER.get_or_init(|| {
        let o = crate::options::get();
        crate::term::set_mode(crate::term::Mode::parse(&o.log_color).unwrap_or(crate::term::Mode::Auto));
        parse_filter(&o.log_filter, o.log_format == "json")
    })
}

#[inline]
pub fn enabled(level: Level, target: &str) -> bool {
    let f = filter();
    let max = f.targets.iter().find(|(t, _)| t == target).map(|(_, l)| *l).unwrap_or(f.default);
    max.is_some_and(|m| level <= m)
}

fn clock() -> (u64, u32, u32, u32, u32) {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = d.as_secs();
    (secs / 86400, ((secs / 3600) % 24) as u32, ((secs / 60) % 60) as u32, (secs % 60) as u32, d.subsec_millis())
}

fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

pub fn emit(level: Level, target: &str, msg: &str, fields: &[(&str, &dyn Display)]) {
    let f = filter();
    let (_, h, m, s, ms) = clock();
    let mut line = String::new();
    if f.json {
        line.push_str(&format!("{{\"time\":\"{h:02}:{m:02}:{s:02}.{ms:03}\",\"level\":\"{}\",\"target\":{},\"msg\":{}", level.name(), json_str(target), json_str(msg)));
        for (k, v) in fields {
            let v = v.to_string();
            let plain = v.parse::<f64>().is_ok() || v == "true" || v == "false";
            line.push_str(&format!(",{}:{}", json_str(k), if plain { v } else { json_str(&v) }));
        }
        line.push('}');
    } else {
        let p = painter(Stream::Err);
        let tone = match level {
            Level::Error => Tone::Err,
            Level::Warn => Tone::Warn,
            Level::Info => Tone::Ok,
            Level::Debug => Tone::Info,
            Level::Trace => Tone::Dim,
        };
        line.push_str(&p.dim(format!("{h:02}:{m:02}:{s:02}.{ms:03}")));
        line.push(' ');
        line.push_str(&p.strong(tone, format!("{:<5}", level.name().to_uppercase())));
        line.push(' ');
        line.push_str(&p.accent(format!("{target:<8}")));
        line.push(' ');
        line.push_str(msg);
        for (k, v) in fields {
            line.push(' ');
            line.push_str(&p.dim(format!("{k}=")));
            line.push_str(&v.to_string());
        }
    }
    line.push('\n');
    let _ = std::io::stderr().lock().write_all(line.as_bytes());
}

#[macro_export]
macro_rules! ov_log {
    ($lvl:expr, $target:expr, $msg:expr $(, $k:ident = $v:expr)* $(,)?) => {
        if $crate::log::enabled($lvl, $target) {
            $crate::log::emit($lvl, $target, &$msg.to_string(), &[$((stringify!($k), &$v as &dyn ::std::fmt::Display)),*]);
        }
    };
}

#[macro_export]
macro_rules! ov_error { ($($t:tt)*) => { $crate::ov_log!($crate::log::Level::Error, $($t)*) }; }
#[macro_export]
macro_rules! ov_warn { ($($t:tt)*) => { $crate::ov_log!($crate::log::Level::Warn, $($t)*) }; }
#[macro_export]
macro_rules! ov_info { ($($t:tt)*) => { $crate::ov_log!($crate::log::Level::Info, $($t)*) }; }
#[macro_export]
macro_rules! ov_debug { ($($t:tt)*) => { $crate::ov_log!($crate::log::Level::Debug, $($t)*) }; }
#[macro_export]
macro_rules! ov_trace { ($($t:tt)*) => { $crate::ov_log!($crate::log::Level::Trace, $($t)*) }; }

fn plain(level: Level, target: &str, args: std::fmt::Arguments<'_>) {
    if enabled(level, target) {
        emit(level, target, &args.to_string(), &[]);
    }
}

pub fn error(target: &str, args: std::fmt::Arguments<'_>) {
    plain(Level::Error, target, args)
}
pub fn warn(target: &str, args: std::fmt::Arguments<'_>) {
    plain(Level::Warn, target, args)
}
pub fn info(target: &str, args: std::fmt::Arguments<'_>) {
    plain(Level::Info, target, args)
}
pub fn debug(target: &str, args: std::fmt::Arguments<'_>) {
    plain(Level::Debug, target, args)
}
pub fn trace(target: &str, args: std::fmt::Arguments<'_>) {
    plain(Level::Trace, target, args)
}
