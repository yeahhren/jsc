mod conn;
mod stats;

use conn::Conn;
use stats::Stats;
use std::net::{SocketAddr, ToSocketAddrs};
use std::process::exit;
use std::thread;
use std::time::{Duration, Instant};

struct Config {
    host: String,
    port: u16,
    path: String,
    connections: usize,
    threads: usize,
    duration: f64,
    warmup: f64,
    method: String,
    body: Vec<u8>,
    headers: Vec<String>,
    pipeline: usize,
    timeout: f64,
}

const USAGE: &str = "usage: loadgen --url http://host:port/path [options]
  -c, --connections N   total connections (default 64)
  -t, --threads N       worker threads (default min(connections, cpus))
  -d, --duration SECS   measured duration (default 10)
  -w, --warmup SECS     warm-up before measuring (default 2)
  -m, --method VERB     request method (default GET)
  -b, --body TEXT       request body
      --body-file PATH  request body from a file
  -H, --header 'K: V'   extra header, repeatable
  -p, --pipeline N      requests in flight per connection (default 1)
      --timeout SECS    socket timeout (default 10)";

fn fail(msg: &str) -> ! {
    eprintln!("loadgen: {msg}");
    eprintln!("{USAGE}");
    exit(2);
}

fn parse_args() -> Config {
    let mut url = String::new();
    let mut connections = 64usize;
    let mut threads = 0usize;
    let mut duration = 10.0f64;
    let mut warmup = 2.0f64;
    let mut method = "GET".to_string();
    let mut body: Vec<u8> = Vec::new();
    let mut headers = Vec::new();
    let mut pipeline = 1usize;
    let mut timeout = 10.0f64;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let (key, inline) = match arg.split_once('=') {
            Some((k, v)) if k.starts_with("--") => (k.to_string(), Some(v.to_string())),
            _ => (arg.clone(), None),
        };
        let mut value = |name: &str| -> String {
            inline.clone().or_else(|| args.next()).unwrap_or_else(|| fail(&format!("missing value for {name}")))
        };
        match key.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                exit(0);
            }
            "--url" | "-u" => url = value("--url"),
            "-c" | "--connections" => connections = value("--connections").parse().unwrap_or_else(|_| fail("bad -c")),
            "-t" | "--threads" => threads = value("--threads").parse().unwrap_or_else(|_| fail("bad -t")),
            "-d" | "--duration" => duration = value("--duration").parse().unwrap_or_else(|_| fail("bad -d")),
            "-w" | "--warmup" => warmup = value("--warmup").parse().unwrap_or_else(|_| fail("bad -w")),
            "-m" | "--method" => method = value("--method").to_ascii_uppercase(),
            "-b" | "--body" => body = value("--body").into_bytes(),
            "--body-file" => {
                let path = value("--body-file");
                body = std::fs::read(&path).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
            }
            "-H" | "--header" => headers.push(value("--header")),
            "-p" | "--pipeline" => pipeline = value("--pipeline").parse().unwrap_or_else(|_| fail("bad -p")),
            "--timeout" => timeout = value("--timeout").parse().unwrap_or_else(|_| fail("bad --timeout")),
            other if !other.starts_with('-') && url.is_empty() => url = other.to_string(),
            other => fail(&format!("unknown argument {other}")),
        }
    }
    if url.is_empty() {
        fail("missing --url");
    }
    let rest = url.strip_prefix("http://").unwrap_or_else(|| fail("only http:// urls are supported"));
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/".to_string()),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().unwrap_or_else(|_| fail("bad port"))),
        None => (authority.to_string(), 80),
    };
    if connections == 0 || pipeline == 0 {
        fail("connections and pipeline must be positive");
    }
    let cpus = thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    if threads == 0 {
        threads = cpus.min(connections);
    }
    threads = threads.min(connections);
    Config { host, port, path, connections, threads, duration, warmup, method, body, headers, pipeline, timeout }
}

fn build_request(cfg: &Config) -> Vec<u8> {
    let mut req = format!("{} {} HTTP/1.1\r\nHost: {}:{}\r\n", cfg.method, cfg.path, cfg.host, cfg.port);
    let has = |name: &str| cfg.headers.iter().any(|h| h.to_ascii_lowercase().starts_with(name));
    for h in &cfg.headers {
        req.push_str(h);
        req.push_str("\r\n");
    }
    if !has("connection:") {
        req.push_str("Connection: keep-alive\r\n");
    }
    if (!cfg.body.is_empty() || matches!(cfg.method.as_str(), "POST" | "PUT" | "PATCH")) && !has("content-length:") {
        req.push_str(&format!("Content-Length: {}\r\n", cfg.body.len()));
    }
    req.push_str("\r\n");
    let mut bytes = req.into_bytes();
    bytes.extend_from_slice(&cfg.body);
    bytes
}

fn worker(
    cfg: &Config,
    addr: SocketAddr,
    request: &[u8],
    count: usize,
    measure_from: Instant,
    stop_at: Instant,
) -> Stats {
    let mut stats = Stats::new();
    let timeout = Duration::from_secs_f64(cfg.timeout);
    let head_only = cfg.method == "HEAD";
    let mut conns: Vec<Option<Conn>> = (0..count).map(|_| None).collect();
    let mut batch: Vec<u8> = Vec::with_capacity(request.len() * cfg.pipeline);
    for _ in 0..cfg.pipeline {
        batch.extend_from_slice(request);
    }
    let mut sent: Vec<Option<Instant>> = vec![None; count];
    let mut backoff = false;
    while Instant::now() < stop_at {
        for i in 0..count {
            sent[i] = None;
            if conns[i].is_none() {
                match Conn::connect(addr, timeout) {
                    Ok(c) => conns[i] = Some(c),
                    Err(_) => {
                        if Instant::now() >= measure_from {
                            stats.errors += 1;
                        }
                        backoff = true;
                        continue;
                    }
                }
            }
            let c = conns[i].as_mut().unwrap();
            let t = Instant::now();
            match c.send(&batch) {
                Ok(()) => sent[i] = Some(t),
                Err(_) => {
                    conns[i] = None;
                    if Instant::now() >= measure_from {
                        stats.errors += 1;
                    }
                }
            }
        }
        for i in 0..count {
            let Some(t) = sent[i] else { continue };
            let c = conns[i].as_mut().unwrap();
            let mut reopen = false;
            for _ in 0..cfg.pipeline {
                match c.read_response(head_only) {
                    Ok(r) => {
                        let now = Instant::now();
                        if now >= measure_from && now <= stop_at {
                            stats.record(now.duration_since(t).as_micros() as u64, r.status);
                        }
                        if !r.keep_alive {
                            reopen = true;
                        }
                    }
                    Err(_) => {
                        if Instant::now() >= measure_from {
                            stats.errors += 1;
                        }
                        reopen = true;
                        break;
                    }
                }
            }
            if reopen {
                conns[i] = None;
            }
        }
        if backoff {
            backoff = false;
            thread::sleep(Duration::from_millis(5));
        }
    }
    stats
}

fn main() {
    let cfg = parse_args();
    let addr = (cfg.host.as_str(), cfg.port)
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.next())
        .unwrap_or_else(|| fail("cannot resolve host"));
    let request = build_request(&cfg);
    let start = Instant::now();
    let measure_from = start + Duration::from_secs_f64(cfg.warmup);
    let stop_at = measure_from + Duration::from_secs_f64(cfg.duration);
    let base = cfg.connections / cfg.threads;
    let extra = cfg.connections % cfg.threads;
    let mut total = Stats::new();
    thread::scope(|scope| {
        let handles: Vec<_> = (0..cfg.threads)
            .map(|t| {
                let count = base + usize::from(t < extra);
                let (cfg, request) = (&cfg, &request);
                scope.spawn(move || worker(cfg, addr, request, count, measure_from, stop_at))
            })
            .collect();
        for h in handles {
            total.merge(&h.join().expect("worker panicked"));
        }
    });
    let secs = cfg.duration.max(f64::MIN_POSITIVE);
    let ms = |us: u64| us as f64 / 1000.0;
    println!(
        "{{\"rps\":{:.1},\"p50_ms\":{:.3},\"p90_ms\":{:.3},\"p99_ms\":{:.3},\"max_ms\":{:.3},\"total\":{},\"errors\":{},\"non2xx\":{},\"duration_s\":{},\"connections\":{},\"threads\":{},\"pipeline\":{}}}",
        total.total as f64 / secs,
        ms(total.percentile_us(0.50)),
        ms(total.percentile_us(0.90)),
        ms(total.percentile_us(0.99)),
        ms(total.max_us),
        total.total,
        total.errors,
        total.non2xx,
        cfg.duration,
        cfg.connections,
        cfg.threads,
        cfg.pipeline
    );
}
