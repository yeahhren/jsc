use overture_base::term::{painter, Painter, Stream, Tone};
use std::time::Duration;

pub const VERSION: &str = crate::version::VERSION;

pub fn update_hint() {
    if !std::io::IsTerminal::is_terminal(&std::io::stderr()) {
        return;
    }
    if let Some(msg) = crate::upgrade::hint() {
        let p = err();
        eprintln!("{} {}", p.strong(Tone::Accent, "update"), p.dim(msg));
    }
}

pub fn out() -> Painter {
    painter(Stream::Out)
}

pub fn err() -> Painter {
    painter(Stream::Err)
}

pub fn ms(d: Duration) -> String {
    let s = d.as_secs_f64();
    if s >= 1.0 {
        format!("{s:.2}s")
    } else {
        format!("{:.1}ms", s * 1000.0)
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

pub fn success(label: &str, what: &str, detail: &str) {
    let p = out();
    let tail = if detail.is_empty() { String::new() } else { format!("  {}", p.dim(detail)) };
    println!(" {} {} {}{}", p.strong(Tone::Ok, "✓"), p.bold(label), what, tail);
}

pub fn step(label: &str, what: &str) {
    let p = err();
    eprintln!(" {} {} {}", p.accent("›"), p.bold(label), p.dim(what));
}

pub fn note(msg: &str) {
    let p = err();
    eprintln!(" {} {}", p.info("i"), msg);
}

pub fn warn(msg: &str) {
    let p = err();
    eprintln!(" {} {}", p.strong(Tone::Warn, "warning"), msg);
}

pub fn fail(e: &anyhow::Error) {
    let p = err();
    let text = format!("{e:#}");
    let mut lines = text.lines();
    eprintln!("\n {} {}", p.strong(Tone::Err, "error"), lines.next().unwrap_or(""));
    for l in lines {
        eprintln!("       {l}");
    }
    eprintln!();
}

fn row(p: &Painter, name: &str, width: usize, doc: &str) -> String {
    let pad = " ".repeat(width.saturating_sub(name.chars().count()));
    format!("  {}{}  {}\n", p.info(name), pad, doc)
}

pub fn help() -> String {
    let p = out();
    let mut s = String::new();
    s.push('\n');
    s.push_str(&format!(
        " {} {}  {}\n",
        p.strong(Tone::Accent, "overture"),
        p.dim(format!("v{VERSION}")),
        p.dim("ahead-of-time JavaScript & TypeScript")
    ));
    s.push('\n');
    s.push_str(&format!(" {}\n", p.bold("Usage")));
    s.push_str(&format!("  {} {} {}\n\n", p.accent("overture"), p.info("<command>"), p.dim("[file] [options]")));
    s.push_str(&format!(" {}\n", p.bold("Commands")));
    let cmds: &[(&str, &str)] = &[
        ("init", "Create overture.toml, package.json and a starter project"),
        ("install", "Install package.json dependencies into node_modules (--production, --frozen)"),
        ("add", "Add packages: add <pkg>[@range] ... [-D | --optional]"),
        ("remove", "Remove packages from package.json and node_modules"),
        ("update", "Update packages within their ranges, rewriting ^ and ~ ranges"),
        ("run", "Compile in memory and run a file, or run a package.json script"),
        ("dev", "Run with function-granular hot reload"),
        ("build", "Compile to a native executable"),
        ("exec", "Run plain JavaScript on the dynamic engine"),
        ("bundle", "Print the single-file JavaScript bundle for an entry point"),
        ("check", "Type-check and lower a file without generating code"),
        ("mir", "Print the optimized intermediate representation"),
        ("options", "List every runtime option with its default"),
        ("upgrade", "Install the latest release (--pre for pre-releases, --check to only look)"),
        ("version", "Print the version, commit and build target"),
    ];
    let w = cmds.iter().map(|c| c.0.len()).max().unwrap_or(0);
    for (n, d) in cmds {
        s.push_str(&row(&p, n, w, d));
    }
    s.push('\n');
    s.push_str(&format!(" {}\n", p.bold("Build options")));
    let flags: &[(&str, &str)] = &[
        ("-o <path>", "Output path for build"),
        ("--target <triple>", "Cross-compile, e.g. aarch64-apple-darwin"),
        ("--lto <mode>", "off, thin (default) or aggressive"),
        ("--native", "Allow host-specific CPU features (not portable)"),
        ("--typed", "Force the typed-subset compiler for .ts files"),
        ("--dynamic", "Force the full JavaScript engine"),
        ("--intl", "Link the full Intl and Temporal runtime"),
        ("--aot", "Ahead-of-time only: no eval, no new Function, no in-process native tier"),
        ("--no-eval", "Leave the JavaScript front end out of the executable"),
        ("--no-jit", "Leave the in-process native tier out of the executable"),
        ("--no-opt", "Skip optimization for fast compiles"),
        ("--no-inline", "Disable the inliner"),
        ("--no-rc-opts", "Disable retain/release elision"),
        ("--emit obj", "Write an object file instead of linking"),
        ("--time", "Print per-phase timings"),
    ];
    let w = flags.iter().map(|c| c.0.len()).max().unwrap_or(0);
    for (n, d) in flags {
        s.push_str(&row(&p, n, w, d));
    }
    s.push('\n');
    s.push_str(&format!(" {}\n", p.bold("Global")));
    let g: &[(&str, &str)] = &[
        ("-O, --option k=v", "Set a runtime option (repeatable); see `overture options`"),
        ("--color <mode>", "auto, always or never (NO_COLOR is respected)"),
        ("-q, --quiet", "Only print errors"),
        ("-h, --help", "Show this help"),
        ("-V, --version", "Show the version"),
    ];
    let w = g.iter().map(|c| c.0.len()).max().unwrap_or(0);
    for (n, d) in g {
        s.push_str(&row(&p, n, w, d));
    }
    s.push('\n');
    s.push_str(&format!(" {}\n", p.bold("Configuration")));
    s.push_str(&format!(
        "  {}  {}\n  {}  {}\n  {}  {}\n  {}  {}\n\n",
        p.info("overture.toml  "),
        "Runtime and build settings, one table per area",
        p.info("package.json    "),
        "Project manifest and scripts",
        p.info("overture.lock   "),
        "Exact dependency versions and integrity hashes; package-lock.json is read too",
        p.info("OVERTURE_OPTIONS"),
        p.dim("Comma-separated key=value overrides, e.g. gc.nursery-mb=16,tier.hot=2")
    ));
    s.push_str(&format!(" {} {}\n\n", p.dim("Examples"), p.dim("──────────────────────────────────────────")));
    for ex in ["overture init my-app", "overture run src/index.ts", "overture build src/index.ts -o app --lto aggressive", "overture run app.ts -O gc.nursery-mb=32 -O log.filter=gc=debug"] {
        s.push_str(&format!("  {} {}\n", p.dim("$"), ex));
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
            s.push_str(&format!("\n {}\n", p.strong(Tone::Accent, group)));
        }
        let pad = " ".repeat(w - e.key.len());
        s.push_str(&format!("  {}{}  {}  {}\n", p.info(e.key), pad, e.doc, p.dim(format!("[{}, default {}]", e.ty, (e.get)(&o)))));
    }
    s.push('\n');
    s.push_str(&format!(
        " {}\n\n",
        p.dim("Set with -O key=value, OVERTURE_OPTIONS, or a table in overture.toml. Prefix a flag with no- to turn it off.")
    ));
    s
}
