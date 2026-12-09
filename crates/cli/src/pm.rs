use crate::config::Config;
use crate::ui;
use anyhow::{anyhow, bail, Result};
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
}

struct Ui {
    quiet: bool,
}

impl Reporter for Ui {
    fn step(&self, label: &str, what: &str) {
        if !self.quiet {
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
    let root = match overture_pm::find_root(cwd) {
        Some(r) => r,
        None if create => cwd.to_path_buf(),
        None => bail!("no package.json in {} or any parent; run `overture add <package>` to start one", cwd.display()),
    };
    let pm_cfg = if cfg.root.as_deref() == Some(root.as_path()) { settings(cfg, o.offline)? } else { Settings { offline: o.offline, ..Default::default() } };
    Ok(Project { root, settings: pm_cfg })
}

fn flags(o: &Opts) -> Flags {
    Flags { production: o.production, frozen: o.frozen }
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

fn detail(s: &Summary) -> String {
    let mut parts = Vec::new();
    if s.installed > 0 {
        parts.push(format!("{} installed ({})", s.installed, ui::bytes(s.bytes)));
    }
    if s.removed > 0 {
        parts.push(format!("{} removed", s.removed));
    }
    parts.push(ui::ms(s.elapsed));
    parts.join(", ")
}

fn changes(list: &[Change]) {
    let p = ui::out();
    for c in list {
        let line = match (&c.from, &c.to) {
            (Some(a), Some(b)) => format!("{} {} {} {}", p.info(&c.name), p.dim(a), p.dim("→"), b),
            (None, Some(b)) => format!("{} {}", p.info(&c.name), p.dim(format!("+ {b}"))),
            (Some(a), None) => format!("{} {}", p.info(&c.name), p.dim(format!("- {a}"))),
            (None, None) => continue,
        };
        println!("   {line}");
    }
}

fn finish(s: &Summary, o: &Opts, verb: &str) {
    if !s.scripts_skipped.is_empty() {
        let shown: Vec<&str> = s.scripts_skipped.iter().take(6).map(|x| x.as_str()).collect();
        let more = if s.scripts_skipped.len() > 6 { format!(" and {} more", s.scripts_skipped.len() - 6) } else { String::new() };
        ui::note(&format!(
            "{} package{} ship install scripts that were not run: {}{more}. Allow them with `trusted = [\"name\"]` under [pm] in overture.toml",
            s.scripts_skipped.len(),
            plural(s.scripts_skipped.len()),
            shown.join(", ")
        ));
    }
    if o.quiet {
        return;
    }
    if s.is_noop() {
        ui::success("up to date", &format!("{} package{}", s.total, plural(s.total)), &ui::ms(s.elapsed));
    } else {
        ui::success(verb, &format!("{} package{} in node_modules", s.total, plural(s.total)), &detail(s));
    }
}

pub fn install(cwd: &Path, cfg: &Config, o: &Opts) -> Result<()> {
    let p = project(cwd, cfg, o, false)?;
    let r = Ui { quiet: o.quiet };
    let s = overture_pm::install(&p, flags(o), &r)?;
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
    let r = Ui { quiet: o.quiet };
    let (s, added) = overture_pm::add(&p, specs, kind, flags(o), &r)?;
    finish(&s, o, "installed");
    if !o.quiet {
        let pr = ui::out();
        for a in &added {
            println!("   {} {} {}", pr.info(&a.name), pr.dim("→"), format!("{} {}", a.version, pr.dim(format!("({})", a.range))));
        }
    }
    Ok(())
}

pub fn remove(cwd: &Path, cfg: &Config, o: &Opts, names: &[String]) -> Result<()> {
    let p = project(cwd, cfg, o, false)?;
    let r = Ui { quiet: o.quiet };
    let s = overture_pm::remove(&p, names, flags(o), &r)?;
    if !o.quiet {
        ui::success("removed", &names.join(", "), &detail(&s));
    }
    Ok(())
}

pub fn update(cwd: &Path, cfg: &Config, o: &Opts, names: &[String]) -> Result<()> {
    let p = project(cwd, cfg, o, false)?;
    let r = Ui { quiet: o.quiet };
    let s = overture_pm::update(&p, names, flags(o), &r)?;
    if s.changes.is_empty() {
        if !o.quiet {
            ui::success("up to date", &format!("{} package{}", s.total, plural(s.total)), &ui::ms(s.elapsed));
        }
    } else {
        if !o.quiet {
            ui::success("updated", &format!("{} package{}", s.changes.len(), plural(s.changes.len())), &detail(&s));
            changes(&s.changes);
        }
    }
    finish_scripts_only(&s);
    Ok(())
}

fn finish_scripts_only(s: &Summary) {
    if !s.scripts_skipped.is_empty() {
        ui::note(&format!("{} package{} ship install scripts that were not run; allow them with `trusted` under [pm] in overture.toml", s.scripts_skipped.len(), plural(s.scripts_skipped.len())));
    }
}

pub fn require_args(cmd: &str, args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(anyhow!("`overture {cmd}` needs at least one package name"));
    }
    Ok(())
}

