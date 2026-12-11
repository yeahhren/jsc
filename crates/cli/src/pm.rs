use crate::config::Config;
use crate::ui;
use anyhow::{anyhow, bail, Result};
use overture_base::term::Tone;
use overture_pm::manifest::DepKind;
use overture_pm::{Change, Flags, Project, Reporter, Settings, Summary};
use std::path::{Path, PathBuf};

pub struct Opts {
    pub dev: bool,
    pub optional: bool,
    pub production: bool,
    pub frozen: bool,
    pub offline: bool,
    pub quiet: bool,
    pub workspace: Option<String>,
}

struct Ui {
    quiet: bool,
    live: bool,
}

impl Reporter for Ui {
    fn step(&self, label: &str, what: &str) {
        if !self.quiet && !self.live {
            ui::step(label, what);
        }
    }

    fn note(&self, msg: &str) {
        if !self.quiet {
            ui::note(msg);
        }
    }

    fn warn(&self, msg: &str) {
        ui::warn(msg);
    }
}

fn settings(cfg: &Config, offline: bool) -> Result<Settings> {
    let mut s = Settings { offline, ..Default::default() };
    let Some(t) = &cfg.pm else { return Ok(s) };
    for (k, v) in t {
        match (k.as_str(), v) {
            ("registry", toml::Value::String(r)) => s.registry = Some(r.clone()),
            ("cache-dir", toml::Value::String(d)) => s.cache_dir = Some(PathBuf::from(d)),
            ("concurrency", toml::Value::Integer(n)) if *n > 0 => s.concurrency = Some(*n as usize),
            ("trusted", toml::Value::Array(a)) => {
                for x in a {
                    match x {
                        toml::Value::String(n) => s.trusted.push(n.clone()),
                        _ => bail!("overture.toml [pm]: `trusted` takes package names"),
                    }
                }
            }
            (other, _) => bail!("overture.toml [pm]: unknown or mistyped key `{other}` (expected registry, cache-dir, concurrency or trusted)"),
        }
    }
    Ok(s)
}

fn project(cwd: &Path, cfg: &Config, o: &Opts, create: bool) -> Result<Project> {
    let (root, mut member) = match overture_pm::locate(cwd) {
        Some(r) => r,
        None if create => (cwd.to_path_buf(), None),
        None => bail!("no package.json in {} or any parent directory (run `overture add <package>` to create one)", cwd.display()),
    };
    if let Some(w) = &o.workspace {
        let members = overture_pm::members(&root)?;
        let wn = w.replace('\\', "/");
        let wn = wn.trim_start_matches("./").trim_end_matches('/');
        let hit = members.iter().find(|m| m.name == wn || m.path == wn).ok_or_else(|| {
            let known: Vec<_> = members.iter().map(|m| m.name.clone()).collect();
            if known.is_empty() {
                anyhow!("this project has no workspaces")
            } else {
                anyhow!("no workspace named `{w}` (this project has {})", known.join(", "))
            }
        })?;
        member = Some(hit.path.clone());
    }
    let pm_cfg = if cfg.root.as_deref() == Some(root.as_path()) { settings(cfg, o.offline)? } else { Settings { offline: o.offline, ..Default::default() } };
    Ok(Project { root, settings: pm_cfg, member })
}

fn flags(o: &Opts) -> Flags {
    Flags { production: o.production, frozen: o.frozen }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", ui::count(n as u64), if n == 1 { one } else { many })
}

fn detail(s: &Summary) -> String {
    let mut parts = Vec::new();
    if s.installed > 0 {
        parts.push(format!("{} new ({})", ui::count(s.installed as u64), ui::bytes(s.bytes)));
    }
    if s.removed > 0 {
        parts.push(format!("{} removed", ui::count(s.removed as u64)));
    }
    if s.workspaces > 0 {
        parts.push(plural(s.workspaces, "workspace", "workspaces"));
    }
    parts.push(format!("[{}]", ui::ms(s.elapsed)));
    parts.join(" · ")
}

fn changes(list: &[Change]) {
    for c in list {
        match (&c.from, &c.to) {
            (Some(a), Some(b)) => ui::item("↑", Tone::Info, &c.name, b, &format!("(was {a})")),
            (None, Some(b)) => ui::item("+", Tone::Ok, &c.name, b, ""),
            (Some(a), None) => ui::item("−", Tone::Err, &c.name, a, ""),
            (None, None) => {}
        }
    }
}

fn skipped_scripts(s: &Summary) {
    if s.scripts_skipped.is_empty() {
        return;
    }
    let shown: Vec<&str> = s.scripts_skipped.iter().take(6).map(|x| x.as_str()).collect();
    let more = if s.scripts_skipped.len() > 6 { format!(" and {} more", s.scripts_skipped.len() - 6) } else { String::new() };
    ui::note(&format!(
        "{} ship install scripts that were not run: {}{more}. Allow them with `trusted = [\"name\"]` under [pm] in overture.toml",
        plural(s.scripts_skipped.len(), "package", "packages"),
        shown.join(", ")
    ));
}

fn finish(s: &Summary, o: &Opts, verb: &str) {
    skipped_scripts(s);
    if o.quiet {
        return;
    }
    if !s.changes.is_empty() {
        changes(&s.changes);
        println!();
    }
    if s.is_noop() {
        ui::success("up to date", &plural(s.total, "package", "packages"), &detail(s));
    } else {
        ui::success(verb, &plural(s.total, "package", "packages"), &detail(s));
    }
    println!();
}

fn run<T>(o: &Opts, cmd: &str, f: impl FnOnce(&Ui) -> Result<T>) -> Result<T> {
    if !o.quiet {
        ui::banner(cmd);
    }
    let live = ui::live(o.quiet);
    let r = Ui { quiet: o.quiet, live: live.is_some() };
    let out = f(&r);
    if let Some(l) = live {
        l.finish();
    }
    out
}

fn where_(p: &Project) {
    if let Some(m) = &p.member {
        ui::step("workspace", m);
    }
}

pub fn install(cwd: &Path, cfg: &Config, o: &Opts) -> Result<()> {
    let p = project(cwd, cfg, o, false)?;
    let s = run(o, "install", |r| overture_pm::install(&p, flags(o), r))?;
    finish(&s, o, "installed");
    Ok(())
}

pub fn add(cwd: &Path, cfg: &Config, o: &Opts, specs: &[String]) -> Result<()> {
    let p = project(cwd, cfg, o, true)?;
    let kind = if o.optional {
        DepKind::Optional
    } else if o.dev {
        DepKind::Dev
    } else {
        DepKind::Prod
    };
    let (s, added) = run(o, "add", |r| {
        where_(&p);
        overture_pm::add(&p, specs, kind, flags(o), r)
    })?;
    skipped_scripts(&s);
    if !o.quiet {
        for a in &added {
            let tag = match kind {
                DepKind::Dev => "dev",
                DepKind::Optional => "optional",
                DepKind::Prod => "",
            };
            let extra = if tag.is_empty() { format!("({})", a.range) } else { format!("({}, {tag})", a.range) };
            ui::item("+", Tone::Ok, &a.name, if a.version.is_empty() { "workspace" } else { &a.version }, &extra);
        }
        println!();
        ui::success("installed", &plural(s.total, "package", "packages"), &detail(&s));
        println!();
    }
    Ok(())
}

pub fn remove(cwd: &Path, cfg: &Config, o: &Opts, names: &[String]) -> Result<()> {
    let p = project(cwd, cfg, o, false)?;
    let s = run(o, "remove", |r| {
        where_(&p);
        overture_pm::remove(&p, names, flags(o), r)
    })?;
    if !o.quiet {
        for n in names {
            ui::item("−", Tone::Err, n, "removed", "");
        }
        println!();
        ui::success("removed", &plural(names.len(), "package", "packages"), &detail(&s));
        println!();
    }
    Ok(())
}

pub fn update(cwd: &Path, cfg: &Config, o: &Opts, names: &[String]) -> Result<()> {
    let p = project(cwd, cfg, o, false)?;
    let s = run(o, "update", |r| {
        where_(&p);
        overture_pm::update(&p, names, flags(o), r)
    })?;
    skipped_scripts(&s);
    if !o.quiet {
        if s.changes.is_empty() {
            ui::success("up to date", &plural(s.total, "package", "packages"), &detail(&s));
        } else {
            changes(&s.changes);
            println!();
            ui::success("updated", &plural(s.changes.len(), "package", "packages"), &detail(&s));
        }
        println!();
    }
    Ok(())
}

pub fn list_workspaces(cwd: &Path) -> Result<()> {
    let (root, _) = overture_pm::locate(cwd).ok_or_else(|| anyhow!("no package.json in {} or any parent", cwd.display()))?;
    let members = overture_pm::members(&root)?;
    ui::banner("workspaces");
    if members.is_empty() {
        ui::note("this project has no workspaces (add `\"workspaces\": [\"packages/*\"]` to package.json to define them)");
        println!();
        return Ok(());
    }
    let order = overture_pm::workspace::topo(&members);
    let names: std::collections::BTreeSet<&str> = members.iter().map(|m| m.name.as_str()).collect();
    let wn = members.iter().map(|m| m.name.len() + m.version.len() + 1).max().unwrap_or(0);
    let p = ui::out();
    for i in order {
        let m = &members[i];
        let local: Vec<String> = m.depends_on().into_iter().filter(|d| names.contains(d.as_str())).collect();
        let pad = " ".repeat(wn.saturating_sub(m.name.len() + m.version.len() + 1));
        let deps = if local.is_empty() { String::new() } else { format!("  {} {}", p.dim("→"), local.join(", ")) };
        println!("   {} {}{}{}  {}{}", p.strong(Tone::Accent, "◆"), p.bold(&m.name), p.dim(format!("@{}", m.version)), pad, p.dim(&m.path), deps);
    }
    println!();
    ui::success("found", &plural(members.len(), "workspace", "workspaces"), &format!("in {}", root.display()));
    println!();
    Ok(())
}

pub fn require_args(cmd: &str, args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(anyhow!("`overture {cmd}` needs at least one package name"));
    }
    Ok(())
}
