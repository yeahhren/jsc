mod meta;
mod runner;

use anyhow::{anyhow, Result};
use runner::{Harness, Outcome};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

struct Options {
    root: PathBuf,
    filters: Vec<String>,
    jobs: usize,
    failures: Option<PathBuf>,
    verbose: bool,
}

fn parse_args() -> Result<Options> {
    let mut opts = Options {
        root: PathBuf::from("vendor/test262"),
        filters: Vec::new(),
        jobs: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4),
        failures: None,
        verbose: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--root" => opts.root = args.next().ok_or_else(|| anyhow!("--root needs a value"))?.into(),
            "--jobs" => opts.jobs = args.next().ok_or_else(|| anyhow!("--jobs needs a value"))?.parse()?,
            "--failures" => {
                opts.failures = Some(args.next().ok_or_else(|| anyhow!("--failures needs a value"))?.into())
            }
            "--verbose" => opts.verbose = true,
            "--jit" => runner::JIT.store(true, std::sync::atomic::Ordering::Relaxed),
            other => opts.filters.push(other.replace('\\', "/")),
        }
    }
    if opts.filters.is_empty() {
        opts.filters = vec!["test/built-ins".into(), "test/language".into()];
    }
    Ok(opts)
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        if p.is_dir() {
            collect(&p, out);
        } else if p.extension().is_some_and(|x| x == "js") && !p.to_string_lossy().contains("_FIXTURE") {
            out.push(p);
        }
    }
}

fn bucket(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/");
    let parts: Vec<&str> = rel.split('/').collect();
    parts.iter().take(3.min(parts.len().saturating_sub(1))).copied().collect::<Vec<_>>().join("/")
}

#[derive(Default, Clone, Copy)]
struct Tally {
    pass: usize,
    fail: usize,
    skip: usize,
}

fn main() -> Result<()> {
    overture_engine::strip::install_all(overture_engine::all_gates!());
    let opts = parse_args()?;
    let mut files = Vec::new();
    for f in &opts.filters {
        let p = opts.root.join(f);
        if p.is_file() {
            files.push(p);
        } else {
            collect(&p, &mut files);
        }
    }
    let total = files.len();
    let files = Arc::new(files);
    let next = Arc::new(AtomicUsize::new(0));
    let results: Arc<Mutex<Vec<(PathBuf, Outcome)>>> = Arc::new(Mutex::new(Vec::new()));
    let mut handles = Vec::new();
    for _ in 0..opts.jobs {
        let (files, next, results, root, verbose) =
            (files.clone(), next.clone(), results.clone(), opts.root.clone(), opts.verbose);
        let h = std::thread::Builder::new().stack_size(256 * 1024 * 1024).spawn(move || {
            let harness = Harness::new(&root);
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(path) = files.get(i) else {
                    break;
                };
                let outcome = runner::run_test(path, &harness);
                if verbose {
                    eprintln!("{} {:?}", path.display(), outcome);
                }
                if i % 500 == 0 {
                    eprintln!("progress {i}/{}", files.len());
                }
                results.lock().expect("results lock").push((path.clone(), outcome));
            }
        })?;
        handles.push(h);
    }
    for h in handles {
        h.join().map_err(|_| anyhow!("worker panicked"))?;
    }
    let mut results = results.lock().expect("results lock").clone();
    results.sort_by(|a, b| a.0.cmp(&b.0));
    let mut buckets: BTreeMap<String, Tally> = BTreeMap::new();
    let mut all = Tally::default();
    let mut failure_lines = Vec::new();
    for (path, outcome) in &results {
        let t = buckets.entry(bucket(&opts.root, path)).or_default();
        match outcome {
            Outcome::Pass => {
                t.pass += 1;
                all.pass += 1;
            }
            Outcome::Fail(m) => {
                t.fail += 1;
                all.fail += 1;
                let rel = path.strip_prefix(&opts.root).unwrap_or(path).to_string_lossy().replace('\\', "/");
                failure_lines.push(format!("{rel}\t{}", m.replace('\n', " ")));
            }
            Outcome::Skip(_) => {
                t.skip += 1;
                all.skip += 1;
            }
        }
    }
    for (name, t) in &buckets {
        let run = t.pass + t.fail;
        let pct = if run == 0 { 0.0 } else { 100.0 * t.pass as f64 / run as f64 };
        println!("{name:<48} {:>6}/{:<6} {pct:>6.2}%  (skipped {})", t.pass, run, t.skip);
    }
    let run = all.pass + all.fail;
    let pct = if run == 0 { 0.0 } else { 100.0 * all.pass as f64 / run as f64 };
    println!("\nTOTAL {}/{} passed ({pct:.2}%), {} skipped, {total} files", all.pass, run, all.skip);
    if let Some(path) = opts.failures {
        std::fs::write(path, failure_lines.join("\n"))?;
    }
    Ok(())
}
