use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Config {
    pub root: Option<PathBuf>,
    pub options: Vec<(String, String)>,
    pub entry: Option<String>,
    pub out: Option<String>,
    pub target: Option<String>,
    pub lto: Option<String>,
    pub intl: Option<bool>,
    pub native: Option<bool>,
    pub optimize: Option<bool>,
    pub inline: Option<bool>,
    pub scripts: Vec<(String, String)>,
    pub main: Option<String>,
    pub pm: Option<toml::Table>,
}

fn scalar(v: &toml::Value) -> Option<String> {
    match v {
        toml::Value::String(s) => Some(s.clone()),
        toml::Value::Integer(i) => Some(i.to_string()),
        toml::Value::Float(f) => Some(f.to_string()),
        toml::Value::Boolean(b) => Some(if *b { "on" } else { "off" }.to_string()),
        toml::Value::Array(a) => Some(a.iter().filter_map(scalar).collect::<Vec<_>>().join("+")),
        _ => None,
    }
}

fn flatten(prefix: &str, t: &toml::Table, out: &mut Vec<(String, String)>) {
    for (k, v) in t {
        let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
        match v {
            toml::Value::Table(inner) => flatten(&key, inner, out),
            other => {
                if let Some(s) = scalar(other) {
                    out.push((key, s));
                }
            }
        }
    }
}

pub fn find_root(start: &Path) -> Option<PathBuf> {
    let mut dir = Some(start);
    while let Some(d) = dir {
        if d.join("overture.toml").is_file() || d.join("package.json").is_file() {
            return Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    None
}

pub fn load(cwd: &Path) -> Result<Config> {
    let mut c = Config::default();
    let Some(root) = find_root(cwd) else { return Ok(c) };
    let toml_path = root.join("overture.toml");
    if toml_path.is_file() {
        let text = std::fs::read_to_string(&toml_path).map_err(|e| anyhow!("cannot read {}: {e}", toml_path.display()))?;
        let table: toml::Table = text.parse().map_err(|e| anyhow!("{}: {e}", toml_path.display()))?;
        for (section, v) in &table {
            let toml::Value::Table(t) = v else { bail!("{}: `{section}` must be a table, e.g. [{section}]", toml_path.display()) };
            match section.as_str() {
                "pm" => {
                    c.pm = Some(t.clone());
                }
                "project" => {
                    c.entry = t.get("entry").and_then(scalar);
                }
                "build" => {
                    let mut rest = t.clone();
                    c.out = rest.remove("out").as_ref().and_then(scalar);
                    c.target = rest.remove("target").as_ref().and_then(scalar);
                    c.lto = rest.remove("lto").as_ref().and_then(scalar);
                    c.intl = rest.remove("intl").and_then(|v| v.as_bool());
                    c.native = rest.remove("native").and_then(|v| v.as_bool());
                    c.optimize = rest.remove("optimize").and_then(|v| v.as_bool());
                    c.inline = rest.remove("inline").and_then(|v| v.as_bool());
                    flatten("build", &rest, &mut c.options);
                }
                _ => flatten(section, t, &mut c.options),
            }
        }
    }
    let pkg = root.join("package.json");
    if pkg.is_file() {
        let text = std::fs::read_to_string(&pkg).map_err(|e| anyhow!("cannot read {}: {e}", pkg.display()))?;
        let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| anyhow!("{}: {e}", pkg.display()))?;
        if let Some(m) = v.get("main").and_then(|m| m.as_str()) {
            c.main = Some(m.to_string());
        }
        if let Some(s) = v.get("scripts").and_then(|s| s.as_object()) {
            for (k, v) in s {
                if let Some(cmd) = v.as_str() {
                    c.scripts.push((k.clone(), cmd.to_string()));
                }
            }
        }
    }
    c.root = Some(root);
    Ok(c)
}

impl Config {
    pub fn script(&self, name: &str) -> Option<&str> {
        self.scripts.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    pub fn entry_path(&self) -> Option<PathBuf> {
        let root = self.root.as_ref()?;
        let e = self.entry.as_ref().or(self.main.as_ref())?;
        Some(root.join(e))
    }
}
