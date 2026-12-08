use std::fmt::Display;
use std::io::IsTerminal;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stream {
    Out,
    Err,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Auto,
    Always,
    Never,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        match s {
            "auto" => Some(Mode::Auto),
            "always" | "on" | "true" => Some(Mode::Always),
            "never" | "off" | "false" => Some(Mode::Never),
            _ => None,
        }
    }
}

static MODE: AtomicU8 = AtomicU8::new(0);

pub fn set_mode(m: Mode) {
    MODE.store(m as u8, Ordering::Relaxed);
}

fn mode() -> Mode {
    match MODE.load(Ordering::Relaxed) {
        1 => Mode::Always,
        2 => Mode::Never,
        _ => Mode::Auto,
    }
}

#[cfg(windows)]
fn enable_vt() {
    extern "system" {
        fn GetStdHandle(n: u32) -> isize;
        fn GetConsoleMode(h: isize, m: *mut u32) -> i32;
        fn SetConsoleMode(h: isize, m: u32) -> i32;
    }
    unsafe {
        for id in [0xFFFF_FFF5u32, 0xFFFF_FFF4u32] {
            let h = GetStdHandle(id);
            let mut m = 0u32;
            if h != 0 && h != -1 && GetConsoleMode(h, &mut m) != 0 {
                SetConsoleMode(h, m | 0x0004);
            }
        }
    }
}

#[cfg(not(windows))]
fn enable_vt() {}

pub fn color(s: Stream) -> bool {
    static VT: std::sync::Once = std::sync::Once::new();
    let on = match mode() {
        Mode::Always => true,
        Mode::Never => false,
        Mode::Auto => {
            let no = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
            let force = std::env::var_os("FORCE_COLOR").is_some_and(|v| !v.is_empty() && v != "0");
            let dumb = std::env::var("TERM").is_ok_and(|t| t == "dumb");
            let tty = match s {
                Stream::Out => std::io::stdout().is_terminal(),
                Stream::Err => std::io::stderr().is_terminal(),
            };
            !no && !dumb && (force || tty)
        }
    };
    if on {
        VT.call_once(enable_vt);
    }
    on
}

fn truecolor() -> bool {
    cfg!(windows) || std::env::var("COLORTERM").is_ok_and(|v| v.contains("truecolor") || v.contains("24bit"))
}

#[derive(Clone, Copy)]
pub enum Tone {
    Accent,
    Ok,
    Warn,
    Err,
    Info,
    Dim,
    Plain,
}

pub struct Painter {
    on: bool,
    tc: bool,
}

pub fn painter(s: Stream) -> Painter {
    Painter { on: color(s), tc: truecolor() }
}

impl Painter {
    pub fn enabled(&self) -> bool {
        self.on
    }

    fn code(&self, t: Tone) -> &'static str {
        match (t, self.tc) {
            (Tone::Accent, true) => "38;2;167;139;250",
            (Tone::Accent, false) => "35",
            (Tone::Ok, true) => "38;2;74;222;128",
            (Tone::Ok, false) => "32",
            (Tone::Warn, true) => "38;2;250;204;21",
            (Tone::Warn, false) => "33",
            (Tone::Err, true) => "38;2;248;113;113",
            (Tone::Err, false) => "31",
            (Tone::Info, true) => "38;2;103;232;249",
            (Tone::Info, false) => "36",
            (Tone::Dim, true) => "38;2;140;140;155",
            (Tone::Dim, false) => "90",
            (Tone::Plain, _) => "0",
        }
    }

    pub fn tone(&self, t: Tone, x: impl Display) -> String {
        if self.on {
            format!("\x1b[{}m{}\x1b[0m", self.code(t), x)
        } else {
            x.to_string()
        }
    }

    pub fn bold(&self, x: impl Display) -> String {
        if self.on {
            format!("\x1b[1m{x}\x1b[0m")
        } else {
            x.to_string()
        }
    }

    pub fn strong(&self, t: Tone, x: impl Display) -> String {
        if self.on {
            format!("\x1b[1;{}m{}\x1b[0m", self.code(t), x)
        } else {
            x.to_string()
        }
    }

    pub fn accent(&self, x: impl Display) -> String {
        self.tone(Tone::Accent, x)
    }
    pub fn ok(&self, x: impl Display) -> String {
        self.tone(Tone::Ok, x)
    }
    pub fn warn(&self, x: impl Display) -> String {
        self.tone(Tone::Warn, x)
    }
    pub fn err(&self, x: impl Display) -> String {
        self.tone(Tone::Err, x)
    }
    pub fn info(&self, x: impl Display) -> String {
        self.tone(Tone::Info, x)
    }
    pub fn dim(&self, x: impl Display) -> String {
        self.tone(Tone::Dim, x)
    }
}
