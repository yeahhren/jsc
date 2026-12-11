use overture_base::progress;
use overture_base::term::{painter, Painter, Stream, Tone};
use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const VERSION: &str = crate::version::VERSION;

const VIOLET: (u8, u8, u8) = (167, 139, 250);
const PINK: (u8, u8, u8) = (244, 114, 182);
const CYAN: (u8, u8, u8) = (103, 232, 249);
const GREEN: (u8, u8, u8) = (74, 222, 128);
const TRACK: (u8, u8, u8) = (58, 58, 72);
const SPIN: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

static LIVE: AtomicBool = AtomicBool::new(false);
static LINE: Mutex<()> = Mutex::new(());

pub fn out() -> Painter {
    painter(Stream::Out)
}

pub fn err() -> Painter {
    painter(Stream::Err)
}

fn mix(a: (u8, u8, u8), b: (u8, u8, u8), t: f64) -> (u8, u8, u8) {
    let l = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t).round().clamp(0.0, 255.0) as u8;
    (l(a.0, b.0), l(a.1, b.1), l(a.2, b.2))
}

fn ramp(t: f64) -> (u8, u8, u8) {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        mix(VIOLET, PINK, t * 2.0)
    } else {
        mix(PINK, CYAN, (t - 0.5) * 2.0)
    }
}

pub fn gradient(p: &Painter, s: &str) -> String {
    if !p.enabled() {
        return s.to_string();
    }
    let n = s.chars().count().max(2) - 1;
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        o.push_str(&p.rgb(ramp(i as f64 / n as f64), Tone::Accent, c));
    }
    o
}

fn bold_gradient(p: &Painter, s: &str) -> String {
    if p.enabled() {
        format!("\x1b[1m{}\x1b[0m", gradient(p, s).replace("\x1b[0m", "\x1b[0m\x1b[1m"))
    } else {
        s.to_string()
    }
}

fn emit(f: impl FnOnce()) {
    let _g = LINE.lock();
    if LIVE.load(Ordering::Relaxed) {
        let mut e = std::io::stderr();
        let _ = write!(e, "\r\x1b[2K");
        let _ = e.flush();
    }
    f();
}

pub fn update_hint() {
    if !std::io::stderr().is_terminal() {
        return;
    }
    if let Some(msg) = crate::upgrade::notice() {
        let p = err();
        eprintln!(" {} {} {}", p.rgb(PINK, Tone::Accent, "↑"), p.strong(Tone::Accent, "update"), p.dim(msg));
    }
}

pub fn ms(d: Duration) -> String {
    let s = d.as_secs_f64();
    if s >= 60.0 {
        format!("{}m{:02}s", (s / 60.0) as u64, (s % 60.0) as u64)
    } else if s >= 1.0 {
        format!("{s:.2}s")
    } else {
        format!("{:.0}ms", (s * 1000.0).max(1.0))
    }
}

pub fn bytes(n: u64) -> String {
    const U: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", U[i])
    }
}

pub fn count(n: u64) -> String {
    let s = n.to_string();
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o.push(',');
        }
        o.push(c);
    }
    o
}

pub fn banner(cmd: &str) {
    let p = err();
    emit(|| eprintln!("\n {} {} {}\n", bold_gradient(&p, "overture"), p.bold(cmd), p.dim(format!("v{VERSION}"))));
}

pub fn success(label: &str, what: &str, detail: &str) {
    let p = out();
    let tail = if detail.is_empty() { String::new() } else { format!("  {}", p.dim(detail)) };
    emit(|| println!(" {} {} {}{}", p.rgb(GREEN, Tone::Ok, "✓"), p.strong(Tone::Ok, label), p.bold(what), tail));
}

pub fn step(label: &str, what: &str) {
    let p = err();
    emit(|| eprintln!(" {} {} {}", p.rgb(PINK, Tone::Accent, "›"), p.bold(label), p.dim(what)));
}

pub fn note(msg: &str) {
    let p = err();
    emit(|| eprintln!(" {} {}", p.rgb(CYAN, Tone::Info, "●"), msg));
}

pub fn warn(msg: &str) {
    let p = err();
    emit(|| eprintln!(" {} {} {}", p.strong(Tone::Warn, "▲"), p.strong(Tone::Warn, "warn"), msg));
}

pub fn item(sign: &str, tone: Tone, name: &str, version: &str, extra: &str) {
    let p = out();
    let tail = if extra.is_empty() { String::new() } else { format!(" {}", p.dim(extra)) };
    emit(|| println!("   {} {}{}{}", p.strong(tone, sign), p.bold(name), p.dim(format!("@{version}")), tail));
}

pub fn fail(e: &anyhow::Error) {
    let p = err();
    let text = format!("{e:#}");
    let mut lines = text.lines();
    let head = lines.next().unwrap_or("");
    emit(|| {
        eprintln!();
        eprintln!(" {} {}  {}", p.strong(Tone::Err, "✗"), p.strong(Tone::Err, "error"), p.bold(head));
        for l in lines {
            eprintln!("   {} {}", p.err("│"), l);
        }
        eprintln!();
    });
}

fn visible(s: &str) -> usize {
    let mut n = 0;
    let mut esc = false;
    for c in s.chars() {
        if esc {
            if c == 'm' {
                esc = false;
            }
        } else if c == '\x1b' {
            esc = true;
        } else {
            n += 1;
        }
    }
    n
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    if max <= 1 {
        return String::new();
    }
    let tail: String = s.chars().rev().take(max - 1).collect::<Vec<_>>().into_iter().rev().collect();
    format!("…{tail}")
}

fn bar(p: &Painter, frac: f64, width: usize, tick: usize) -> String {
    let cells = width as f64 * frac.clamp(0.0, 1.0);
    let full = cells.floor() as usize;
    let mut s = String::new();
    for i in 0..width {
        let t = i as f64 / (width.max(2) - 1) as f64;
        if i < full {
            let shimmer = ((tick as f64 * 0.35 - i as f64 * 0.3).sin() * 0.08).max(0.0);
            let c = mix(ramp(t), (255, 255, 255), shimmer);
            s.push_str(&p.rgb(c, Tone::Accent, "━"));
        } else if i == full && cells > full as f64 {
            s.push_str(&p.rgb(ramp(t), Tone::Accent, "╸"));
        } else {
            s.push_str(&p.rgb(TRACK, Tone::Dim, "━"));
        }
    }
    s
}

fn frame(p: &Painter, snap: &progress::Snapshot, tick: usize, since: Duration) -> String {
    let w = overture_base::term::width().saturating_sub(1).max(40);
    let spin = p.rgb(ramp((tick % 20) as f64 / 19.0), Tone::Accent, SPIN[tick % SPIN.len()]);
    let label = format!("{:<11}", snap.label);
    let mut line = format!(" {} {}", spin, p.bold(&label));
    if snap.total > 0 {
        let frac = snap.done as f64 / snap.total as f64;
        let bw = if w >= 110 { 32 } else if w >= 90 { 24 } else { 16 };
        line.push_str(&bar(p, frac, bw, tick));
        line.push_str(&format!(
            " {}{}{} {} {}",
            p.bold(count(snap.done.min(snap.total))),
            p.dim("/"),
            count(snap.total),
            p.dim(&snap.unit),
            p.rgb(ramp(frac), Tone::Accent, format!("{:>3.0}%", frac * 100.0))
        ));
    } else if snap.done > 0 {
        line.push_str(&format!("{} {}", p.bold(count(snap.done)), p.dim(&snap.unit)));
    }
    line.push_str(&format!("  {}", p.dim(ms(since))));
    let used = visible(&line);
    if !snap.item.is_empty() && used + 4 < w {
        line.push_str(&format!("  {}", p.dim(clip(&snap.item, w - used - 2))));
    }
    line
}

pub struct Live {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

pub fn live(quiet: bool) -> Option<Live> {
    let p = err();
    if quiet || !p.enabled() || !std::io::stderr().is_terminal() || std::env::var_os("CI").is_some() {
        return None;
    }
    progress::clear();
    let stop = Arc::new(AtomicBool::new(false));
    let s2 = stop.clone();
    let handle = std::thread::Builder::new()
        .name("progress".into())
        .spawn(move || {
            let p = err();
            let start = Instant::now();
            let mut tick = 0usize;
            let mut e = std::io::stderr();
            let _ = write!(e, "\x1b[?25l");
            while !s2.load(Ordering::Relaxed) {
                let snap = progress::snapshot();
                {
                    let _g = LINE.lock();
                    if !snap.label.is_empty() {
                        LIVE.store(true, Ordering::Relaxed);
                        let _ = write!(e, "\r\x1b[2K{}", frame(&p, &snap, tick, start.elapsed()));
                        let _ = e.flush();
                    }
                }
                tick += 1;
                std::thread::sleep(Duration::from_millis(70));
            }
            let _g = LINE.lock();
            let _ = write!(e, "\r\x1b[2K\x1b[?25h");
            let _ = e.flush();
            LIVE.store(false, Ordering::Relaxed);
        })
        .ok()?;
    Some(Live { stop, handle: Some(handle) })
}

impl Live {
    pub fn finish(mut self) {
        self.end();
    }

    fn end(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        progress::clear();
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.end();
    }
}

pub fn phases(parts: &[(&str, Duration)]) {
    let p = out();
    let total: f64 = parts.iter().map(|x| x.1.as_secs_f64()).sum::<f64>().max(1e-9);
    let width = 30usize;
    emit(|| {
        let mut s = String::from("   ");
        let mut at = 0usize;
        for (i, (_, d)) in parts.iter().enumerate() {
            let mut n = ((d.as_secs_f64() / total) * width as f64).round() as usize;
            if i == parts.len() - 1 {
                n = width.saturating_sub(at);
            }
            let c = ramp(i as f64 / (parts.len().max(2) - 1) as f64);
            s.push_str(&p.rgb(c, Tone::Accent, "█".repeat(n)));
            at += n;
        }
        println!("{s}");
        let mut legend = String::from("   ");
        for (i, (name, d)) in parts.iter().enumerate() {
            let c = ramp(i as f64 / (parts.len().max(2) - 1) as f64);
            legend.push_str(&format!("{} {} {}   ", p.rgb(c, Tone::Accent, "■"), name, p.dim(ms(*d))));
        }
        println!("{}", legend.trim_end());
    });
}

fn row(p: &Painter, name: &str, width: usize, doc: &str) -> String {
    let pad = " ".repeat(width.saturating_sub(name.chars().count()));
    format!("   {}{}  {}\n", p.rgb(CYAN, Tone::Info, name), pad, doc)
}

fn section(p: &Painter, s: &mut String, title: &str, rows: &[(&str, &str)], width: usize) {
    s.push_str(&format!(" {}\n", p.bold(gradient(p, title))));
    for (n, d) in rows {
        s.push_str(&row(p, n, width, d));
    }
    s.push('\n');
}

pub fn help() -> String {
    let p = out();
    let mut s = String::new();
    s.push('\n');
    s.push_str(&format!(" {}  {}\n", bold_gradient(&p, "overture"), p.dim(format!("v{VERSION}"))));
    s.push_str(&format!(" {}\n\n", p.dim("ahead-of-time JavaScript & TypeScript · runtime · bundler · package manager")));
    s.push_str(&format!(" {}  {} {} {}\n\n", p.bold("Usage"), p.rgb(PINK, Tone::Accent, "overture"), p.rgb(CYAN, Tone::Info, "<command>"), p.dim("[file] [options]")));
    let run: &[(&str, &str)] = &[
        ("run", "Compile in memory and run a file, or run a package.json script"),
        ("dev", "Run with function-granular hot reload"),
        ("test", "Run *.test.* and *.spec.* files"),
        ("exec", "Run plain JavaScript on the dynamic engine"),
    ];
    let build: &[(&str, &str)] = &[
        ("build", "Compile to a native executable"),
        ("bundle", "Print the single-file JavaScript bundle for an entry point"),
        ("check", "Type-check and lower a file without generating code"),
        ("mir", "Print the optimized intermediate representation"),
    ];
    let pkgs: &[(&str, &str)] = &[
        ("install", "Install dependencies and link workspaces  (--production, --frozen)"),
        ("add", "Add packages: add <pkg>[@range] ...  (-D, --optional, -w <workspace>)"),
        ("remove", "Remove packages from package.json and node_modules"),
        ("update", "Update packages within their ranges"),
        ("workspaces", "List the workspace packages of this project"),
    ];
    let tool: &[(&str, &str)] = &[
        ("init", "Create overture.toml, package.json and a starter project"),
        ("options", "List every runtime option with its default"),
        ("upgrade", "Update overture  (--canary, --stable, --check, --auto on|off)"),
        ("self", "Uninstall Overture with `self uninstall`, or update it with `self update`"),
        ("version", "Print the version, commit and build target"),
    ];
    let w = run.iter().chain(build).chain(pkgs).chain(tool).map(|c| c.0.len()).max().unwrap_or(0);
    section(&p, &mut s, "Run", run, w);
    section(&p, &mut s, "Build", build, w);
    section(&p, &mut s, "Packages", pkgs, w);
    section(&p, &mut s, "Toolchain", tool, w);
    let flags: &[(&str, &str)] = &[
        ("-o <path>", "Output path for build"),
        ("--target <triple>", "Target triple (other targets need --emit obj for now)"),
        ("--lto <mode>", "off, thin (default) or aggressive"),
        ("--native", "Allow host-specific CPU features (not portable)"),
        ("--typed", "Force the typed-subset compiler for .ts files"),
        ("--dynamic", "Force the full JavaScript engine"),
        ("--intl", "Link the full Intl and Temporal runtime"),
        ("--aot", "Ahead-of-time only: no eval, no new Function, no in-process native tier"),
        ("--no-eval", "Leave the JavaScript front end out of the executable"),
        ("--no-jit", "Leave the in-process native tier out of the executable"),
        ("--no-compact", "Compile dependencies with full inline fast paths (larger executable)"),
        ("--no-strip", "Link every built-in and the JavaScript front end even when the program cannot reach them (same as -O opt.adce-runtime=off)"),
        ("--no-opt", "Skip optimization for fast compiles"),
        ("--no-inline", "Disable the inliner"),
        ("--no-rc-opts", "Disable retain/release elision"),
        ("--emit obj", "Write an object file instead of linking"),
        ("--time", "Print per-phase timings"),
    ];
    let ws: &[(&str, &str)] = &[
        ("--workspaces", "With run: run the script in every workspace that has it"),
        ("--filter <glob>", "With run: only workspaces whose name or path matches"),
        ("-w <name>", "With add/remove: edit that workspace's package.json"),
    ];
    let g: &[(&str, &str)] = &[
        ("-O, --option k=v", "Set a runtime option, repeatable (list them with `overture options`)"),
        ("--color <mode>", "auto, always or never (NO_COLOR is respected)"),
        ("-q, --quiet", "Only print errors"),
        ("-h, --help", "Show this help"),
        ("-V, --version", "Show the version"),
    ];
    let w = flags.iter().chain(ws).chain(g).map(|c| c.0.len()).max().unwrap_or(0);
    section(&p, &mut s, "Build options", flags, w);
    section(&p, &mut s, "Workspaces", ws, w);
    section(&p, &mut s, "Global", g, w);
    let cfg: &[(&str, &str)] = &[
        ("overture.toml", "Runtime and build settings, one table per area"),
        ("package.json", "Project manifest, scripts and workspaces"),
        ("overture.lock", "Exact dependency versions and integrity hashes (package-lock.json is read too)"),
        ("OVERTURE_OPTIONS", "Comma-separated key=value overrides, e.g. gc.nursery-mb=16,tier.hot=2"),
    ];
    let w = cfg.iter().map(|c| c.0.len()).max().unwrap_or(0);
    section(&p, &mut s, "Configuration", cfg, w);
    s.push_str(&format!(" {}\n", p.bold(gradient(&p, "Examples"))));
    for ex in ["overture init my-app", "overture add discord.js", "overture run src/index.ts", "overture build src/index.ts -o app --lto aggressive", "overture run --workspaces build"] {
        s.push_str(&format!("   {} {}\n", p.rgb(PINK, Tone::Accent, "$"), ex));
    }
    s.push('\n');
    s
}

pub fn options_table(filter: Option<&str>) -> String {
    let p = out();
    let o = overture_base::options::Options::default();
    let mut s = String::new();
    let mut group = "";
    let w = overture_base::options::ENTRIES.iter().map(|e| e.key.len()).max().unwrap_or(0);
    s.push('\n');
    for e in overture_base::options::ENTRIES {
        if let Some(f) = filter {
            if !e.key.contains(f) {
                continue;
            }
        }
        let g = e.key.split('.').next().unwrap_or("");
        if g != group {
            group = g;
            s.push_str(&format!("\n {}\n", p.bold(gradient(&p, group))));
        }
        let pad = " ".repeat(w - e.key.len());
        s.push_str(&format!("   {}{}  {}  {}\n", p.rgb(CYAN, Tone::Info, e.key), pad, e.doc, p.dim(format!("[{}, default {}]", e.ty, (e.get)(&o)))));
    }
    s.push('\n');
    s.push_str(&format!(" {}\n\n", p.dim("Set with -O key=value, OVERTURE_OPTIONS, or a table in overture.toml. Prefix a flag with no- to turn it off.")));
    s
}
