mod dynamic;

use anyhow::{anyhow, bail, Result};
use overture_compiler::{jit::HotSession, CompileOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

const HELP: &str = "\
\x1b[31m overture [dev]
    > Ahead-of-time compiler for JavaScript

USAGE
  overture build <file.ts> [-o out] [options]   Compile to a native executable
  overture exec  <file.js> [--jit]              Run any JavaScript on the dynamic engine (--jit: native code)
  overture run   <file.ts> [options]            Compile in-memory (JIT) and run immediately
  overture dev   <file.ts> [options]            Run with function-granular hot reload

OPTIONS
  --intl            Link the full Intl/Temporal runtime even if the program does not reference them
  --no-opt          Disable optimizations (fast compile)
  --no-inline       Disable the MIR inliner
  --lto <mode>      Whole-program optimisation: off, thin (default) or aggressive (closed world)
  --no-rc-opts      Disable borrow inference / retain-release elision
  --emit obj        Write a relocatable object file instead of linking
  --target <triple> Cross-compile (e.g. aarch64-apple-ios, x86_64-unknown-linux-gnu)
  --native          Allow host-specific CPU features (not portable)
  --time            Print per-phase timings
";

struct Args {
    cmd: String,
    file: Option<PathBuf>,
    out: Option<PathBuf>,
    emit_obj: bool,
    time: bool,
    jit: bool,
    intl: bool,
    frames: Option<u64>,
    opts: CompileOptions,
    rest: Vec<String>,
}

fn parse_args() -> Result<Args> {
    let mut it = std::env::args().skip(1);
    let cmd = it.next().unwrap_or_default();
    let mut a = Args {
        cmd,
        file: None,
        out: None,
        emit_obj: false,
        time: false,
        jit: false,
        intl: false,
        frames: None,
        opts: CompileOptions::default(),
        rest: vec![],
    };
    while let Some(x) = it.next() {
        match x.as_str() {
            "-o" => a.out = Some(it.next().ok_or_else(|| anyhow!("-o needs a path"))?.into()),
            "--no-opt" => a.opts.optimize = false,
            "--no-inline" => a.opts.inline = false,
            "--no-rc-opts" => a.opts.rc_opts = false,
            "--lto" => {
                let v = it.next().unwrap_or_default();
                a.opts.lto = match v.as_str() {
                    "off" => overture_compiler::fast::inline::Lto::Off,
                    "thin" => overture_compiler::fast::inline::Lto::Thin,
                    "aggressive" | "full" => overture_compiler::fast::inline::Lto::Aggressive,
                    _ => bail!("--lto takes off, thin or aggressive"),
                };
            }
            "--native" => a.opts.native_cpu = true,
            "--verify" => a.opts.verify = true,
            "--time" => a.time = true,
            "--jit" => a.jit = true,
            "--intl" => a.intl = true,
            "--emit" => {
                let v = it.next().unwrap_or_default();
                if v == "obj" {
                    a.emit_obj = true;
                } else {
                    bail!("--emit supports only `obj`");
                }
            }
            "--target" => a.opts.target = Some(it.next().ok_or_else(|| anyhow!("--target needs a triple"))?),
            "--frames" => {
                a.frames =
                    Some(it.next().and_then(|s| s.parse().ok()).ok_or_else(|| anyhow!("--frames needs a number"))?)
            }
            s if s.starts_with('-') => bail!("unknown option `{s}`\n\n{HELP}"),
            s => {
                if a.file.is_none() {
                    a.file = Some(s.into());
                } else {
                    a.rest.push(s.to_string());
                }
            }
        }
    }
    Ok(a)
}

#[global_allocator]
static ALLOC: overture_engine::gc::GcAlloc = overture_engine::gc::GcAlloc;

fn ms(d: Duration) -> String {
    format!("{:.1}ms", d.as_secs_f64() * 1000.0)
}

const STACK_BYTES: usize = 256 * 1024 * 1024;

fn main() {
    let h = std::thread::Builder::new().stack_size(STACK_BYTES).spawn(real_main);
    let r = match h {
        Ok(h) => h.join().unwrap_or_else(|_| std::process::exit(70)),
        Err(_) => real_main(),
    };
    if let Err(e) = r {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn real_main() -> Result<()> {
    let a = parse_args()?;
    if a.cmd.is_empty() || a.cmd == "help" || a.cmd == "--help" || a.cmd == "-h" {
        print!("{HELP}");
        return Ok(());
    }
    let file = a.file.clone().ok_or_else(|| anyhow!("missing input file\n\n{HELP}"))?;
    match a.cmd.as_str() {
        "check" => {
            let src = read(&file)?;
            let fe = overture_compiler::frontend(&src, &file.to_string_lossy(), &a.opts)?;
            println!("ok: {} functions", fe.module.funcs.len());
            if a.time {
                print_timings(&fe.timings);
            }
            Ok(())
        }
        "mir" => {
            let src = read(&file)?;
            let fe = overture_compiler::frontend(&src, &file.to_string_lossy(), &a.opts)?;
            print!("{}", overture_compiler::mir::print_module(&fe.module));
            Ok(())
        }
        "build" => {
            let out = a.out.clone().unwrap_or_else(|| file.with_extension(""));
            if a.emit_obj {
                let src = read(&file)?;
                let fe = overture_compiler::frontend(&src, &file.to_string_lossy(), &a.opts)?;
                let t = Instant::now();
                let obj = overture_compiler::compile_object(&fe.module, &a.opts)?;
                let path = out.with_extension(
                    if a.opts.target.as_deref().map(|t| t.contains("windows")).unwrap_or(cfg!(windows)) {
                        "obj"
                    } else {
                        "o"
                    },
                );
                std::fs::write(&path, &obj)?;
                println!("wrote {} ({} bytes) in {}", path.display(), obj.len(), ms(fe.timings.total() + t.elapsed()));
                return Ok(());
            }
            let dynamic = matches!(file.extension().and_then(|e| e.to_str()), Some("js" | "cjs"));
            let rep = if dynamic {
                overture_compiler::dynbuild::build_executable(&file, &out, &a.opts, a.intl)?
            } else {
                overture_compiler::build_executable(&file, &out, &a.opts)?
            };
            println!("built {} in {}", rep.exe.display(), ms(rep.timings.total()));
            if a.time {
                print_timings(&rep.timings);
            }
            Ok(())
        }
        "exec" => {
            std::process::exit(dynamic::run(&file, a.jit)?)
        }
        "run" => run_jit(&file, &a),
        "dev" => dev(&file, &a),
        other => bail!("unknown command `{other}`\n\n{HELP}"),
    }
}

fn read(p: &Path) -> Result<String> {
    std::fs::read_to_string(p).map_err(|e| anyhow!("cannot read {}: {e}", p.display()))
}

fn print_timings(t: &overture_compiler::Timings) {
    eprintln!(
        "  parse {}  lower {}  optimize {}  codegen {}  link {}  total {}",
        ms(t.parse),
        ms(t.lower),
        ms(t.optimize),
        ms(t.codegen),
        ms(t.link),
        ms(t.total())
    );
}

fn run_jit(file: &Path, a: &Args) -> Result<()> {
    let src = read(file)?;
    let mut opts = a.opts.clone();
    opts.parallel = true;
    let mut s = HotSession::new(opts)?;
    let t = Instant::now();
    let rep = s.load(&src, &file.to_string_lossy())?;
    if a.time {
        eprintln!("[jit] compiled {} functions in {}", rep.total_functions, ms(t.elapsed()));
        print_timings(&rep.timings);
    }
    s.run_main()?;
    let code = overture_rt::rt_shutdown();
    std::process::exit(code);
}

fn mtime(p: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

fn dev(file: &Path, a: &Args) -> Result<()> {
    let mut opts = a.opts.clone();
    opts.parallel = true;
    let mut s = HotSession::new(opts)?;
    let src = read(file)?;
    let t = Instant::now();
    let rep = s.load(&src, &file.to_string_lossy())?;
    eprintln!("[dev] compiled {} functions in {} — watching {}", rep.total_functions, ms(t.elapsed()), file.display());
    s.run_main()?;
    overture_rt::flush_out();
    let has_update = s.has_function("update");
    if has_update {
        eprintln!("[dev] `update(dt)` found: calling it every frame; edits are swapped in between frames");
    } else {
        eprintln!("[dev] no `update(dt)` export: the program re-runs on every change");
    }
    let mut last = mtime(file);
    let mut frame = 0u64;
    let mut last_frame = Instant::now();
    loop {
        if let Some(n) = a.frames {
            if frame >= n {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(if has_update { 16 } else { 30 }));
        let now = Instant::now();
        let dt = now.duration_since(last_frame).as_secs_f64();
        last_frame = now;
        let cur = mtime(file);
        if cur != last && cur.is_some() {
            last = cur;
            let t = Instant::now();
            match read(file).and_then(|src| s.load(&src, &file.to_string_lossy())) {
                Ok(rep) => {
                    eprintln!(
                        "[hot] {} of {} functions recompiled in {} (frontend {}, codegen {}){}: {}",
                        rep.changed.len(),
                        rep.total_functions,
                        ms(t.elapsed()),
                        ms(rep.timings.parse + rep.timings.lower + rep.timings.optimize),
                        ms(rep.timings.codegen),
                        if rep.needs_restart { " — layout changed, state reset" } else { "" },
                        rep.changed.join(", ")
                    );
                    if rep.needs_restart || !has_update {
                        s.reset_state();
                        s.run_main()?;
                    }
                }
                Err(e) => eprintln!("[hot] error (keeping previous code):\n{e}"),
            }
        }
        if has_update {
            s.call_f64("update", dt);
            frame += 1;
        } else if a.frames.is_some() {
            frame += 1;
        }
        overture_rt::flush_out();
    }
    s.shutdown();
    Ok(())
}
