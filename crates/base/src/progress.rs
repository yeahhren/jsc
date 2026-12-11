use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

static TOTAL: AtomicU64 = AtomicU64::new(0);
static DONE: AtomicU64 = AtomicU64::new(0);
static GEN: AtomicU64 = AtomicU64::new(0);
static LABEL: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));
static ITEM: Mutex<String> = Mutex::new(String::new());

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub label: String,
    pub unit: String,
    pub item: String,
    pub done: u64,
    pub total: u64,
    pub generation: u64,
}

pub fn phase(label: &str, unit: &str, total: u64) {
    if let Ok(mut l) = LABEL.lock() {
        *l = (label.to_string(), unit.to_string());
    }
    if let Ok(mut i) = ITEM.lock() {
        i.clear();
    }
    TOTAL.store(total, Ordering::Relaxed);
    DONE.store(0, Ordering::Relaxed);
    GEN.fetch_add(1, Ordering::Relaxed);
}

pub fn set_total(total: u64) {
    TOTAL.store(total, Ordering::Relaxed);
}

pub fn advance(n: u64) {
    DONE.fetch_add(n, Ordering::Relaxed);
}

pub fn item(name: &str) {
    if let Ok(mut i) = ITEM.try_lock() {
        i.clear();
        i.push_str(name);
    }
}

pub fn clear() {
    phase("", "", 0);
}

pub fn snapshot() -> Snapshot {
    let (label, unit) = LABEL.lock().map(|l| l.clone()).unwrap_or_default();
    let item = ITEM.lock().map(|i| i.clone()).unwrap_or_default();
    Snapshot { label, unit, item, done: DONE.load(Ordering::Relaxed), total: TOTAL.load(Ordering::Relaxed), generation: GEN.load(Ordering::Relaxed) }
}
