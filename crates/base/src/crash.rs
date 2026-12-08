use crate::term::{painter, Stream};
use std::io::Write;
use std::panic::PanicHookInfo;

fn describe(info: &PanicHookInfo<'_>) -> (String, String) {
    let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = info.payload().downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic".to_string()
    };
    let at = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_else(|| "unknown location".to_string());
    (msg, at)
}

thread_local! {
    static GUARDED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

pub fn guarded<R>(f: impl FnOnce() -> R + std::panic::UnwindSafe) -> std::thread::Result<R> {
    GUARDED.with(|g| g.set(g.get() + 1));
    let r = std::panic::catch_unwind(f);
    GUARDED.with(|g| g.set(g.get() - 1));
    r
}

pub fn install(app: &'static str, version: &'static str) {
    std::panic::set_hook(Box::new(move |info| {
        let (msg, at) = describe(info);
        if GUARDED.with(|g| g.get()) > 0 {
            crate::log::debug("panic", format_args!("recovered: {msg} at {at}"));
            return;
        }
        let o = crate::options::get();
        let thread = std::thread::current();
        let tname = thread.name().unwrap_or("<unnamed>").to_string();
        let want_report = o.crash_report.is_some();
        let bt = if o.crash_backtrace || want_report { Some(std::backtrace::Backtrace::force_capture().to_string()) } else { None };
        let p = painter(Stream::Err);
        let mut out = String::new();
        out.push('\n');
        out.push_str(&format!(" {} {}\n\n", p.strong(crate::term::Tone::Err, format!("{app} crashed")), p.dim(format!("v{version}"))));
        out.push_str(&format!("  {} {}\n", p.dim("message"), msg));
        out.push_str(&format!("  {} {}\n", p.dim("where  "), at));
        out.push_str(&format!("  {} {}\n", p.dim("thread "), tname));
        out.push_str(&format!("  {} {} {}\n", p.dim("system "), std::env::consts::OS, std::env::consts::ARCH));
        let path = o.crash_report.as_ref().map(|r| {
            if r == "auto" {
                let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                format!("{app}-crash-{t}.txt")
            } else {
                r.clone()
            }
        });
        match &path {
            Some(path) => {
                let mut report = format!("{app} {version}\nmessage: {msg}\nwhere: {at}\nthread: {tname}\nsystem: {} {}\nargs: {:?}\n\noptions:\n", std::env::consts::OS, std::env::consts::ARCH, std::env::args().collect::<Vec<_>>());
                for e in crate::options::ENTRIES {
                    report.push_str(&format!("  {} = {}\n", e.key, (e.get)(o)));
                }
                if let Some(bt) = &bt {
                    report.push_str("\nbacktrace:\n");
                    report.push_str(bt);
                }
                match std::fs::write(path, report) {
                    Ok(_) => out.push_str(&format!("\n  {} {}\n", p.dim("report "), path)),
                    Err(e) => out.push_str(&format!("\n  could not write the crash report to {path}: {e}\n")),
                }
            }
            None => {
                out.push_str(&format!("\n  {}\n", p.dim("Set crash.report=auto (overture.toml or OVERTURE_OPTIONS) to write a full report.")));
            }
        }
        if o.crash_backtrace {
            if let Some(bt) = &bt {
                out.push_str(&format!("\n{bt}\n"));
            }
        }
        let _ = std::io::stderr().lock().write_all(out.as_bytes());
    }));
}
