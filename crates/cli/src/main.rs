mod config;
mod dynamic;
mod init;
mod pm;
mod selfcmd;
mod ui;
mod upgrade;
mod version;

use anyhow::{anyhow, bail, Result};
use overture_base::term::{self, Mode};
use overture_compiler::{jit::HotSession, CompileOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

struct Args {
    cmd: String,
    file: Option<PathBuf>,
    out: Option<PathBuf>,
    emit_obj: bool,
    time: bool,
    jit: bool,
    typed: bool,
    dynamic: bool,
    intl: bool,
    quiet: bool,
    color: Option<Mode>,
    option_flags: Vec<String>,
    lto_set: bool,
    target_set: bool,
    frames: Option<u64>,
    check: bool,
    pre: Option<bool>,
    want_version: Option<String>,
    force: bool,
    auto: Option<bool>,
    background: bool,
    yes: bool,
    pm: pm::Opts,
    opts: CompileOptions,
    rest: Vec<String>,
    workspaces: bool,
    filters: Vec<String>,
}

fn parse_lto(v: &str) -> Result<overture_compiler::fast::inline::Lto> {
    use overture_compiler::fast::inline::Lto;
    Ok(match v {
        "off" => Lto::Off,
        "thin" => Lto::Thin,
        "aggressive" | "full" => Lto::Aggressive,
        _ => bail!("lto takes off, thin or aggressive, not `{v}`"),
    })
}

fn parse_args() -> Result<Args> {
    let mut it = std::env::args().skip(1).peekable();
    let mut a = Args {
        cmd: String::new(),
        file: None,
        out: None,
        emit_obj: false,
        time: false,
        jit: false,
        typed: false,
        dynamic: false,
        intl: false,
        quiet: false,
        color: None,
        option_flags: vec![],
        lto_set: false,
        target_set: false,
        frames: None,
        check: false,
        pre: None,
        want_version: None,
        force: false,
        auto: None,
        background: false,
        yes: false,
        pm: pm::Opts { dev: false, optional: false, production: false, frozen: false, offline: false, quiet: false, workspace: None },
        opts: CompileOptions::default(),
        rest: vec![],
        workspaces: false,
        filters: vec![],
    };
    let mut cmd_seen = false;
    while let Some(x) = it.next() {
        if a.file.is_some() && a.cmd == "run" {
            a.rest.push(x);
            continue;
        }
        match x.as_str() {
            "-o" => a.out = Some(it.next().ok_or_else(|| anyhow!("-o needs a path"))?.into()),
            "-O" | "--option" => a.option_flags.push(it.next().ok_or_else(|| anyhow!("{x} needs key=value"))?),
            "-q" | "--quiet" => a.quiet = true,
            "-h" | "--help" => a.cmd = "help".to_string(),
            "-V" => a.cmd = "version".to_string(),
            "--version" if a.cmd == "upgrade" => a.want_version = Some(it.next().ok_or_else(|| anyhow!("--version needs a version"))?),
            "--version" => a.cmd = "version".to_string(),
            "--check" => a.check = true,
            "--pre" | "--canary" => a.pre = Some(true),
            "--stable" => a.pre = Some(false),
            "--auto" if a.cmd == "upgrade" => a.auto = Some(match it.next().as_deref() {
                Some("on") | Some("true") | Some("1") => true,
                Some("off") | Some("false") | Some("0") => false,
                other => bail!("--auto takes on or off, not `{}`", other.unwrap_or("")),
            }),
            "--background" if a.cmd == "upgrade" => a.background = true,
            "-y" | "--yes" => a.yes = true,
            "--force" => a.force = true,
            "-D" | "--dev" | "--save-dev" => a.pm.dev = true,
            "--optional" | "--save-optional" => a.pm.optional = true,
            "--production" | "--prod" => a.pm.production = true,
            "--frozen" | "--frozen-lockfile" | "--ci" => a.pm.frozen = true,
            "--offline" => a.pm.offline = true,
            "-w" | "--workspace" => a.pm.workspace = Some(it.next().ok_or_else(|| anyhow!("{x} needs a workspace name or path"))?),
            "--workspaces" | "-ws" => a.workspaces = true,
            "-F" | "--filter" => {
                a.filters.push(it.next().ok_or_else(|| anyhow!("{x} needs a name or glob"))?);
                a.workspaces = true;
            }
            "--color" => {
                let v = it.next().unwrap_or_default();
                a.color = Some(Mode::parse(&v).ok_or_else(|| anyhow!("--color takes auto, always or never, not `{v}`"))?);
            }
            "--no-opt" => a.opts.optimize = false,
            "--no-inline" => a.opts.inline = false,
            "--no-rc-opts" => a.opts.rc_opts = false,
            "--lto" => {
                a.opts.lto = parse_lto(&it.next().unwrap_or_default())?;
                a.lto_set = true;
            }
            "--native" => a.opts.native_cpu = true,
            "--verify" => a.opts.verify = true,
            "--time" => a.time = true,
            "--jit" => a.jit = true,
            "--typed" => a.typed = true,
            "--dynamic" => a.dynamic = true,
            "--intl" => a.intl = true,
            "--aot" => a.option_flags.push("build.aot=on".to_string()),
            "--no-eval" => a.option_flags.push("runtime.eval=off".to_string()),
            "--no-jit" => a.option_flags.push("runtime.jit=off".to_string()),
            "--no-compact" => a.option_flags.push("build.compact=none".to_string()),
            "--no-strip" => a.option_flags.push("opt.adce-runtime=off".to_string()),
            "--emit" => {
                let v = it.next().unwrap_or_default();
                if v == "obj" {
                    a.emit_obj = true;
                } else {
                    bail!("--emit supports only `obj`");
                }
            }
            "--target" => {
                a.opts.target = Some(it.next().ok_or_else(|| anyhow!("--target needs a triple"))?);
                a.target_set = true;
            }
            "--frames" => {
                a.frames =
                    Some(it.next().and_then(|s| s.parse().ok()).ok_or_else(|| anyhow!("--frames needs a number"))?)
            }
            s if s.starts_with("-O") && s.len() > 2 => a.option_flags.push(s[2..].to_string()),
            s if s.starts_with('-') => bail!("unknown flag `{s}`, run `overture help` to see every flag"),
            s => {
                if !cmd_seen && a.cmd.is_empty() {
                    a.cmd = s.to_string();
                    cmd_seen = true;
                } else if a.file.is_none() {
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
    ui::ms(d)
}

const STACK_BYTES: usize = 256 * 1024 * 1024;

fn main() {
    overture_engine::strip::install_all(overture_engine::all_gates!());
    overture_compiler::fast::regex::install();
    overture_compiler::fast::wasm::install();
    upgrade::cleanup();
    overture_base::crash::install("overture", ui::VERSION);
    let h = std::thread::Builder::new().stack_size(STACK_BYTES).spawn(real_main);
    let r = match h {
        Ok(h) => h.join().unwrap_or_else(|_| std::process::exit(70)),
        Err(_) => real_main(),
    };
    if let Err(e) = r {
        ui::fail(&e);
        std::process::exit(1);
    }
}

fn setup_options(a: &Args, cfg: &config::Config) -> Result<()> {
    let mut o = overture_base::Options::default();
    for (k, v) in &cfg.options {
        o.set(k, v).map_err(|e| anyhow!("overture.toml: {e}"))?;
    }
    if let Ok(v) = std::env::var("OVERTURE_OPTIONS") {
        o.apply(&v).map_err(|e| anyhow!("OVERTURE_OPTIONS: {e}"))?;
    }
    for f in &a.option_flags {
        o.apply(f).map_err(|e| anyhow!("-O {f}: {e}"))?;
    }
    if a.color.is_none() {
        if let Some(m) = Mode::parse(&o.log_color) {
            term::set_mode(m);
        }
    }
    overture_base::options::init(o);
    Ok(())
}

fn apply_config(a: &mut Args, cfg: &config::Config) -> Result<()> {
    if let Some(v) = cfg.optimize {
        if a.opts.optimize {
            a.opts.optimize = v;
        }
    }
    if let Some(v) = cfg.inline {
        if a.opts.inline {
            a.opts.inline = v;
        }
    }
    if let Some(v) = cfg.native {
        a.opts.native_cpu |= v;
    }
    if let Some(v) = cfg.intl {
        a.intl |= v;
    }
    if !a.lto_set {
        if let Some(l) = &cfg.lto {
            a.opts.lto = parse_lto(l).map_err(|e| anyhow!("overture.toml [build]: {e}"))?;
        }
    }
    if !a.target_set {
        if let Some(t) = &cfg.target {
            a.opts.target = Some(t.clone());
        }
    }
    if a.out.is_none() {
        if let (Some(o), Some(root)) = (&cfg.out, &cfg.root) {
            a.out = Some(root.join(o));
        }
    }
    Ok(())
}

fn script_path(dir: &Path, root: &Path) -> Result<std::ffi::OsString> {
    let exe = std::env::current_exe()?;
    let mut paths = vec![dir.join("node_modules").join(".bin")];
    if root != dir {
        paths.push(root.join("node_modules").join(".bin"));
    }
    if let Some(d) = exe.parent() {
        paths.push(d.to_path_buf());
    }
    paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    Ok(std::env::join_paths(paths)?)
}

fn spawn_script(dir: &Path, root: &Path, line: &str) -> Result<std::process::ExitStatus> {
    let path = script_path(dir, root)?;
    let mut cmd = if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.arg("/C").arg(line);
        c
    } else {
        let mut c = std::process::Command::new("sh");
        c.arg("-c").arg(line);
        c
    };
    cmd.current_dir(dir).env("PATH", path).env("INIT_CWD", std::env::current_dir().unwrap_or_default()).status().map_err(|e| anyhow!("cannot start `{line}`: {e}"))
}

fn workspace_scripts(cwd: &Path, name: &str, filters: &[String], extra: &[String], quiet: bool) -> Result<()> {
    let (root, _) = overture_pm::locate(cwd).ok_or_else(|| anyhow!("no package.json in {} or any parent", cwd.display()))?;
    let members = overture_pm::members(&root)?;
    if members.is_empty() {
        bail!("this project has no workspaces (add `\"workspaces\": [\"packages/*\"]` to {} to define them)", root.join("package.json").display());
    }
    let picked: Vec<usize> = overture_pm::workspace::topo(&members)
        .into_iter()
        .filter(|i| {
            let m = &members[*i];
            filters.is_empty() || filters.iter().any(|f| overture_pm::workspace::wildcard(f, &m.name) || overture_pm::workspace::wildcard(f.trim_start_matches("./").trim_end_matches('/'), &m.path))
        })
        .collect();
    if picked.is_empty() {
        bail!("no workspace matches {}", filters.join(", "));
    }
    let with: Vec<usize> = picked.iter().copied().filter(|i| members[*i].scripts.contains_key(name)).collect();
    if with.is_empty() {
        bail!("no matching workspace has a `{name}` script");
    }
    if !quiet {
        ui::banner(&format!("run {name}"));
    }
    let p = ui::err();
    let started = Instant::now();
    let mut failed: Vec<String> = Vec::new();
    for (n, i) in with.iter().enumerate() {
        let m = &members[*i];
        let mut line = m.scripts[name].clone();
        for e in extra {
            line.push(' ');
            line.push_str(e);
        }
        if !quiet {
            eprintln!(" {} {} {} {}", p.dim(format!("[{}/{}]", n + 1, with.len())), p.bold(ui::gradient(&p, &m.name)), p.dim("$"), p.dim(&line));
        }
        let t = Instant::now();
        let st = spawn_script(&m.dir, &root, &line)?;
        if st.success() {
            if !quiet {
                eprintln!(" {} {} {}
", p.ok("✓"), m.name, p.dim(ui::ms(t.elapsed())));
            }
        } else {
            eprintln!(" {} {} {}
", p.err("✗"), m.name, p.dim(format!("exited with {}", st.code().map(|c| c.to_string()).unwrap_or_else(|| "a signal".into()))));
            failed.push(m.name.clone());
            break;
        }
    }
    if !failed.is_empty() {
        bail!("`{name}` failed in {}", failed.join(", "));
    }
    if !quiet {
        ui::success("ran", &format!("{name} in {} workspace{}", with.len(), if with.len() == 1 { "" } else { "s" }), &format!("[{}]", ui::ms(started.elapsed())));
        println!();
    }
    Ok(())
}

fn run_script(cfg: &config::Config, name: &str, script: &str, extra: &[String]) -> Result<()> {
    let root = cfg.root.clone().unwrap_or_else(|| PathBuf::from("."));
    let p = ui::err();
    eprintln!(" {} {} {} {}", p.rgb((244, 114, 182), term::Tone::Accent, "›"), p.bold(name), p.dim("$"), p.dim(script));
    let mut line = script.to_string();
    for e in extra {
        line.push(' ');
        line.push_str(e);
    }
    let ws_root = overture_pm::locate(&root).map(|r| r.0).unwrap_or_else(|| root.clone());
    let status = spawn_script(&root, &ws_root, &line)?;
    if !status.success() {
        std::process::exit(status.code().unwrap_or(1));
    }
    Ok(())
}

fn collect_tests(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if name == "node_modules" || name.starts_with('.') || name == "target" {
                continue;
            }
            collect_tests(&p, out);
        } else {
            let is_test = ["test", "spec", "_test", "_spec"].iter().any(|m| {
                let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(&name);
                stem.ends_with(&format!(".{}", m.trim_start_matches('_'))) || stem.ends_with(m)
            });
            let ext_ok = matches!(p.extension().and_then(|x| x.to_str()), Some("ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs"));
            if is_test && ext_ok {
                out.push(p);
            }
        }
    }
}

fn test_cmd(a: &Args, cwd: &Path) -> Result<()> {
    let mut filters: Vec<String> = Vec::new();
    if let Some(f) = &a.file {
        filters.push(f.to_string_lossy().to_string());
    }
    filters.extend(a.rest.iter().filter(|r| !r.starts_with('-')).cloned());
    let mut files = Vec::new();
    let explicit: Vec<PathBuf> = filters.iter().map(PathBuf::from).filter(|p| p.is_file()).collect();
    if !explicit.is_empty() && explicit.len() == filters.len() {
        files = explicit;
    } else {
        collect_tests(cwd, &mut files);
        if !filters.is_empty() {
            files.retain(|f| {
                let s = f.to_string_lossy().replace('\\', "/");
                filters.iter().any(|q| s.contains(q.trim_start_matches("./")))
            });
        }
    }
    let p = ui::err();
    if files.is_empty() {
        bail!("no test files found (looked for *.test.*, *.spec.*, *_test.*, *_spec.* under {})", cwd.display());
    }
    eprintln!("{} {}
", p.bold(&format!("overture test v{}", ui::VERSION)), p.dim(&format!("({} file{})", files.len(), if files.len() == 1 { "" } else { "s" })));
    let exe = std::env::current_exe()?;
    let report = std::env::temp_dir().join(format!("overture-test-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&report);
    let started = Instant::now();
    let mut failed_files = 0usize;
    for f in &files {
        let mut cmd = std::process::Command::new(&exe);
        cmd.arg("run").arg(f).env("OVERTURE_TEST_REPORT", &report);
        for o in &a.option_flags {
            cmd.arg("-O").arg(o);
        }
        let status = cmd.status().map_err(|e| anyhow!("cannot run {}: {e}", f.display()))?;
        if !status.success() {
            failed_files += 1;
        }
        println!();
    }
    let (mut pass, mut fail, mut skip, mut todo, mut expects) = (0u64, 0u64, 0u64, 0u64, 0u64);
    if let Ok(text) = std::fs::read_to_string(&report) {
        for line in text.lines() {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                let g = |k: &str| v.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
                pass += g("pass");
                fail += g("fail");
                skip += g("skip");
                todo += g("todo");
                expects += g("expects");
            }
        }
    }
    let _ = std::fs::remove_file(&report);
    let line = |n: u64, label: &str, paint: &dyn Fn(&str) -> String| paint(&format!("{n} {label}"));
    eprintln!(" {}", line(pass, "pass", &|s| p.ok(s)));
    if skip > 0 {
        eprintln!(" {}", line(skip, "skip", &|s| p.warn(s)));
    }
    if todo > 0 {
        eprintln!(" {}", line(todo, "todo", &|s| p.dim(s)));
    }
    eprintln!(" {}", if fail > 0 { p.err(format!("{fail} fail")) } else { p.dim("0 fail") });
    eprintln!(" {expects} expect() calls");
    eprintln!("Ran {} tests across {} file{}. {}", pass + fail + skip + todo, files.len(), if files.len() == 1 { "" } else { "s" }, p.dim(&format!("[{}]", ms(started.elapsed()))));
    if fail > 0 || failed_files > 0 {
        std::process::exit(1);
    }
    Ok(())
}

fn real_main() -> Result<()> {
    let mut a = parse_args()?;
    if let Some(m) = a.color {
        term::set_mode(m);
    }
    let cwd = std::env::current_dir()?;
    let cfg = config::load(&cwd)?;
    setup_options(&a, &cfg)?;
    apply_config(&mut a, &cfg)?;
    if a.cmd != "upgrade" && a.cmd != "self" {
        upgrade::spawn_check();
    }
    if !a.quiet && matches!(a.cmd.as_str(), "" | "help" | "version" | "build" | "init" | "install" | "i" | "add" | "remove" | "rm" | "uninstall" | "update" | "up" | "workspaces" | "ws") {
        ui::update_hint();
    }
    match a.cmd.as_str() {
        "" | "help" => {
            print!("{}", ui::help());
            return Ok(());
        }
        "version" => {
            println!("overture {}", version::long());
            return Ok(());
        }
        "self" => return selfcmd::run(a.file.as_ref().and_then(|f| f.to_str()), a.yes),
        "upgrade" => return upgrade::run(upgrade::Options { check: a.check, pre: a.pre, version: a.want_version.clone(), force: a.force, auto: a.auto, background: a.background }),
        "options" => {
            print!("{}", ui::options_table(a.file.as_ref().and_then(|f| f.to_str())));
            return Ok(());
        }
        "init" => return init::run(a.file.as_ref().and_then(|f| f.to_str())),
        "test" => return test_cmd(&a, &cwd),
        "workspaces" | "ws" => return pm::list_workspaces(&cwd),
        "run" if a.workspaces => {
            let name = a.file.as_ref().map(|f| f.to_string_lossy().to_string()).ok_or_else(|| anyhow!("name the script to run, e.g. `overture run --workspaces build`"))?;
            return workspace_scripts(&cwd, &name, &a.filters, &a.rest, a.quiet);
        }
        "install" | "i" | "add" | "remove" | "rm" | "uninstall" | "update" | "up" => {
            a.pm.quiet = a.quiet;
            let mut names: Vec<String> = a.file.iter().map(|f| f.to_string_lossy().to_string()).collect();
            names.extend(a.rest.iter().cloned());
            return match a.cmd.as_str() {
                "install" | "i" if names.is_empty() => pm::install(&cwd, &cfg, &a.pm),
                "install" | "i" | "add" => {
                    pm::require_args("add", &names)?;
                    pm::add(&cwd, &cfg, &a.pm, &names)
                }
                "remove" | "rm" | "uninstall" => {
                    pm::require_args("remove", &names)?;
                    pm::remove(&cwd, &cfg, &a.pm, &names)
                }
                _ => pm::update(&cwd, &cfg, &a.pm, &names),
            };
        }
        _ => {}
    }
    let file = match a.file.clone() {
        Some(f) if f.exists() || a.cmd != "run" => f,
        Some(f) => {
            let name = f.to_string_lossy().to_string();
            return match cfg.script(&name) {
                Some(s) => run_script(&cfg, &name, s, &a.rest),
                None => bail!("no such file or script `{name}`"),
            };
        }
        None => match cfg.entry_path() {
            Some(p) => p,
            None => bail!("no input file: pass one, or set `entry` under [project] in overture.toml"),
        },
    };
    match a.cmd.as_str() {
        "check" if use_dynamic(&file, &a) => {
            let t = Instant::now();
            let p = overture_compiler::dynbuild::prepare(&file)?;
            let origin: std::rc::Rc<str> = std::rc::Rc::from(std::path::absolute(&file).unwrap_or_else(|_| file.clone()).to_string_lossy().as_ref());
            let code = overture_engine::compiler::compile_script_in(&p.text, origin).map_err(|e| anyhow!("{}", e.0))?;
            fn count(c: &overture_engine::bytecode::FuncCode) -> usize {
                1 + c.funcs.iter().map(|f| count(f)).sum::<usize>()
            }
            let modules = if p.modules == 1 { "1 module".to_string() } else { format!("{} modules", p.modules) };
            ui::success("checked", &file.display().to_string(), &format!("{modules}, {} functions in {}", count(&code), ms(t.elapsed())));
            Ok(())
        }
        "mir" if use_dynamic(&file, &a) => bail!(
            "`mir` shows the typed compiler's IR, but {} uses modules or features that run on the full JavaScript engine, so there is no IR to show (`overture bundle` prints the code that gets compiled)",
            file.display()
        ),
        "check" => {
            let src = read(&file)?;
            let fe = overture_compiler::frontend(&src, &file.to_string_lossy(), &a.opts)?;
            ui::success("checked", &file.display().to_string(), &format!("{} functions", fe.module.funcs.len()));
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
                ui::success("wrote", &path.display().to_string(), &format!("{} in {}", ui::bytes(obj.len() as u64), ms(fe.timings.total() + t.elapsed())));
                return Ok(());
            }
            if let Some(dir) = out.parent() {
                if !dir.as_os_str().is_empty() {
                    std::fs::create_dir_all(dir)?;
                }
            }
            if !a.quiet {
                ui::banner("build");
                ui::step("entry", &file.display().to_string());
            }
            let dynamic = use_dynamic(&file, &a);
            let started = Instant::now();
            let live = ui::live(a.quiet);
            let rep = if dynamic {
                overture_compiler::dynbuild::build_executable(&file, &out, &a.opts, a.intl)
            } else {
                overture_compiler::build_executable(&file, &out, &a.opts)
            };
            if let Some(l) = live {
                l.finish();
            }
            let rep = rep?;
            let size = std::fs::metadata(&rep.exe).map(|m| ui::bytes(m.len())).unwrap_or_default();
            if !a.quiet {
                let t = &rep.timings;
                let wall = started.elapsed();
                let other = wall.saturating_sub(t.parse + t.lower + t.optimize + t.codegen + t.link);
                ui::success("built", &rep.exe.display().to_string(), &format!("{size} in {}", ms(wall)));
                let mut parts: Vec<(&str, Duration)> = vec![("bundle", other), ("parse", t.parse)];
                if !t.lower.is_zero() || !t.optimize.is_zero() {
                    parts.push(("optimize", t.lower + t.optimize));
                }
                parts.push(("codegen", t.codegen));
                parts.push(("link", t.link));
                parts.retain(|p| !p.1.is_zero());
                ui::phases(&parts);
                println!();
            }
            if a.time {
                print_timings(&rep.timings);
            }
            Ok(())
        }
        "bundle" => {
            let p = overture_compiler::dynbuild::prepare(&file)?;
            match &a.out {
                Some(o) => std::fs::write(o, p.text)?,
                None => print!("{}", p.text),
            }
            Ok(())
        }
        "exec" => std::process::exit(dynamic::run(&file, a.jit)?),
        "run" => {
            if use_dynamic(&file, &a) {
                std::process::exit(dynamic::run(&file, a.jit)?)
            }
            run_jit(&file, &a)
        }
        "dev" => dev(&file, &a),
        other => match suggest(other) {
            Some(s) => bail!("unknown command `{other}`, did you mean `{s}`?"),
            None => bail!("unknown command `{other}`, run `overture help` to see every command"),
        },
    }
}

fn suggest(cmd: &str) -> Option<&'static str> {
    const COMMANDS: &[&str] = &[
        "run", "dev", "test", "exec", "build", "bundle", "check", "mir", "install", "add", "remove", "update", "workspaces", "init", "options", "upgrade", "version", "help", "self",
    ];
    fn dist(a: &str, b: &str) -> usize {
        let b: Vec<char> = b.chars().collect();
        let mut prev: Vec<usize> = (0..=b.len()).collect();
        for (i, ca) in a.chars().enumerate() {
            let mut cur = vec![i + 1; b.len() + 1];
            for (j, cb) in b.iter().enumerate() {
                cur[j + 1] = (prev[j] + (ca != *cb) as usize).min(prev[j + 1] + 1).min(cur[j] + 1);
            }
            prev = cur;
        }
        prev[b.len()]
    }
    let cmd = cmd.to_ascii_lowercase();
    COMMANDS.iter().map(|c| (dist(&cmd, c), *c)).filter(|(d, c)| *d <= 2.max(c.len() / 3)).min_by_key(|(d, _)| *d).map(|(_, c)| c)
}

fn use_dynamic(file: &Path, a: &Args) -> bool {
    if a.typed {
        return false;
    }
    if a.dynamic || file.extension().and_then(|e| e.to_str()) != Some("ts") {
        return true;
    }
    let Ok(src) = std::fs::read_to_string(file) else { return true };
    if src.contains("import ") || src.contains("export ") || src.contains("require(") || src.contains("import(") {
        return true;
    }
    overture_compiler::frontend(&src, &file.to_string_lossy(), &a.opts).is_err()
}

fn read(p: &Path) -> Result<String> {
    std::fs::read_to_string(p).map_err(|e| anyhow!("cannot read {}: {e}", p.display()))
}

fn print_timings(t: &overture_compiler::Timings) {
    let p = ui::err();
    let parts = [("parse", t.parse), ("lower", t.lower), ("optimize", t.optimize), ("codegen", t.codegen), ("link", t.link)];
    let line: Vec<String> = parts.iter().map(|(n, d)| format!("{} {}", p.dim(n), ms(*d))).collect();
    eprintln!("   {}  {} {}", line.join("  "), p.dim("total"), p.bold(ms(t.total())));
}

fn run_jit(file: &Path, a: &Args) -> Result<()> {
    let src = read(file)?;
    let mut opts = a.opts.clone();
    opts.parallel = true;
    let mut s = HotSession::new(opts)?;
    let t = Instant::now();
    let rep = s.load(&src, &file.to_string_lossy())?;
    if a.time {
        ui::note(&format!("compiled {} functions in {}", rep.total_functions, ms(t.elapsed())));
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
    ui::step("dev", &format!("{} functions in {}, watching {}", rep.total_functions, ms(t.elapsed()), file.display()));
    s.run_main()?;
    overture_rt::flush_out();
    let has_update = s.has_function("update");
    if has_update {
        ui::note("`update(dt)` found: called every frame, edits are swapped in between frames");
    } else {
        ui::note("no `update(dt)` export: the program re-runs on every change");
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
                    ui::note(&format!(
                        "hot: {} of {} functions recompiled in {} (frontend {}, codegen {}){}: {}",
                        rep.changed.len(),
                        rep.total_functions,
                        ms(t.elapsed()),
                        ms(rep.timings.parse + rep.timings.lower + rep.timings.optimize),
                        ms(rep.timings.codegen),
                        if rep.needs_restart { " — layout changed, state reset" } else { "" },
                        rep.changed.join(", ")
                    ));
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
