use std::cell::RefCell;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

thread_local! {
    static ROWS: RefCell<Vec<(String, Duration)>> = const { RefCell::new(Vec::new()) };
    static MEM: RefCell<Vec<(String, isize, isize)>> = const { RefCell::new(Vec::new()) };
}

static PROBE: OnceLock<(fn() -> isize, fn() -> isize)> = OnceLock::new();

pub fn set_memory_probe(reset: fn() -> isize, peak: fn() -> isize) {
    let _ = PROBE.set((reset, peak));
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
    let probe = PROBE.get().copied();
    let base = probe.map(|(reset, _)| reset());
    let t = Instant::now();
    let r = f();
    record(name, t.elapsed());
    if let (Some((reset, peak)), Some(b)) = (probe, base) {
        let top = peak();
        let end = reset();
        MEM.with(|m| m.borrow_mut().push((name.to_string(), top - b, end - b)));
    }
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
    let mem = MEM.with(|m| std::mem::take(&mut *m.borrow_mut()));
    if !mem.is_empty() {
        let mut agg: Vec<(String, isize, isize)> = Vec::new();
        for (n, p, k) in mem {
            match agg.iter_mut().find(|a| a.0 == n) {
                Some(a) => {
                    a.1 = a.1.max(p);
                    a.2 += k;
                }
                None => agg.push((n, p, k)),
            }
        }
        agg.sort_by(|a, b| b.1.cmp(&a.1));
        let mut m = format!("b3phmem {label}:");
        for (n, p, k) in agg.iter().take(12) {
            m.push_str(&format!(" {n}={}K/{:+}K", p >> 10, k >> 10));
        }
        eprintln!("{m}");
    }
}

pub fn short_name<F>() -> &'static str {
    let n = std::any::type_name::<F>();
    let n = n.split('<').next().unwrap_or(n);
    let n = n.trim_end_matches("::{{closure}}");
    n.rsplit("::").next().unwrap_or(n)
}
