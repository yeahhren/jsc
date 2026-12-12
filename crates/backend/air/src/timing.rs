use std::cell::RefCell;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

thread_local! {
    static ROWS: RefCell<Vec<(String, Duration)>> = const { RefCell::new(Vec::new()) };
}

pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OV_R6_TIME").is_some())
}

pub fn record(name: &str, d: Duration) {
    ROWS.with(|r| r.borrow_mut().push((name.to_string(), d)));
}

pub fn time<R>(name: &str, f: impl FnOnce() -> R) -> R {
    if !enabled() {
        return f();
    }
    let t = Instant::now();
    let r = f();
    record(name, t.elapsed());
    r
}

pub fn flush(label: &str, size: usize) {
    if !enabled() {
        return;
    }
    let rows = ROWS.with(|r| std::mem::take(&mut *r.borrow_mut()));
    let total: Duration = rows.iter().map(|r| r.1).sum();
    if total < Duration::from_millis(5) {
        return;
    }
    let mut s = format!("b3time {label} size={size} total={:.2}ms:", total.as_secs_f64() * 1e3);
    for (n, d) in rows.iter().filter(|r| r.1 >= total / 40) {
        s.push_str(&format!(" {n}={:.2}", d.as_secs_f64() * 1e3));
    }
    eprintln!("{s}");
}

pub fn short_name<F>() -> &'static str {
    let n = std::any::type_name::<F>();
    let n = n.split('<').next().unwrap_or(n);
    let n = n.trim_end_matches("::{{closure}}");
    n.rsplit("::").next().unwrap_or(n)
}
