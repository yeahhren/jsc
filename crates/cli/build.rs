use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8(out.stdout).ok()?.trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn main() {
    let hash = std::env::var("OVERTURE_COMMIT").ok().filter(|s| !s.is_empty()).or_else(|| git(&["rev-parse", "--short=10", "HEAD"])).unwrap_or_else(|| "unknown".into());
    let dirty = git(&["status", "--porcelain", "--untracked-files=no"]).is_some();
    let secs = std::env::var("SOURCE_DATE_EPOCH").ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or_else(|| SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0));
    let (y, m, d) = civil((secs / 86400) as i64);
    let version = std::env::var("OVERTURE_VERSION").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap_or_default());
    let channel = std::env::var("OVERTURE_CHANNEL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| if version.contains('-') { "pre".into() } else { "dev".into() });
    println!("cargo:rustc-env=OVERTURE_BUILD_VERSION={version}");
    println!("cargo:rustc-env=OVERTURE_BUILD_COMMIT={hash}{}", if dirty && std::env::var("OVERTURE_COMMIT").is_err() { "-dirty" } else { "" });
    println!("cargo:rustc-env=OVERTURE_BUILD_DATE={y:04}-{m:02}-{d:02}");
    println!("cargo:rustc-env=OVERTURE_BUILD_CHANNEL={channel}");
    println!("cargo:rustc-env=OVERTURE_BUILD_TARGET={}", std::env::var("TARGET").unwrap_or_default());
    println!("cargo:rerun-if-env-changed=OVERTURE_VERSION");
    println!("cargo:rerun-if-env-changed=OVERTURE_COMMIT");
    println!("cargo:rerun-if-env-changed=OVERTURE_CHANNEL");
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    println!("cargo:rerun-if-changed=../../.git/HEAD");
}
