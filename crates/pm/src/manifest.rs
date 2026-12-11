use crate::json::{detect_indent, Json};
use anyhow::{anyhow, Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepKind {
    Prod,
    Dev,
    Optional,
}

impl DepKind {
    pub fn field(self) -> &'static str {
        match self {
            DepKind::Prod => "dependencies",
            DepKind::Dev => "devDependencies",
            DepKind::Optional => "optionalDependencies",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Requirements {
    pub deps: BTreeMap<String, String>,
    pub dev: BTreeMap<String, String>,
    pub optional: BTreeMap<String, String>,
    pub workspaces: BTreeSet<String>,
}

impl Requirements {
    pub fn all_names(&self) -> Vec<&String> {
        let mut v: Vec<&String> = self.deps.keys().chain(self.dev.keys()).chain(self.optional.keys()).collect();
        v.sort();
        v.dedup();
        v
    }
}

pub struct Manifest {
    pub path: PathBuf,
    pub json: Json,
    indent: String,
    existed: bool,
}

impl Manifest {
    pub fn load(path: &Path) -> Result<Manifest> {
        let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        let json = Json::parse(&text).map_err(|e| anyhow!("{}: {e}", path.display()))?;
        if json.as_obj().is_none() {
            return Err(anyhow!("{}: expected a JSON object", path.display()));
        }
        Ok(Manifest { path: path.to_path_buf(), indent: detect_indent(&text), json, existed: true })
    }

    pub fn create(path: &Path, name: &str) -> Manifest {
        let json = Json::Obj(vec![
            ("name".into(), Json::Str(name.to_string())),
            ("version".into(), Json::Str("1.0.0".into())),
            ("private".into(), Json::Bool(true)),
        ]);
        Manifest { path: path.to_path_buf(), json, indent: "  ".into(), existed: false }
    }

    pub fn existed(&self) -> bool {
        self.existed
    }

    pub fn name(&self) -> Option<&str> {
        self.json.get("name").and_then(|n| n.as_str())
    }

    pub fn requirements(&self) -> Requirements {
        let field = |k: &str| -> BTreeMap<String, String> { self.json.get(k).map(|v| v.string_map().into_iter().collect()).unwrap_or_default() };
        let optional = field("optionalDependencies");
        let mut deps = field("dependencies");
        let mut dev = field("devDependencies");
        for k in optional.keys() {
            deps.remove(k);
            dev.remove(k);
        }
        for k in deps.keys() {
            dev.remove(k);
        }
        Requirements { deps, dev, optional, workspaces: BTreeSet::new() }
    }

    pub fn set_dep(&mut self, kind: DepKind, name: &str, range: &str) {
        for other in [DepKind::Prod, DepKind::Dev, DepKind::Optional] {
            if other != kind {
                self.remove_from(other, name);
            }
        }
        let field = kind.field();
        let mut entries: Vec<(String, Json)> = match self.json.get(field) {
            Some(Json::Obj(m)) => m.clone(),
            _ => vec![],
        };
        match entries.iter_mut().find(|(k, _)| k == name) {
            Some((_, v)) => *v = Json::Str(range.to_string()),
            None => entries.push((name.to_string(), Json::Str(range.to_string()))),
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        self.json.set(field, Json::Obj(entries));
    }

    fn remove_from(&mut self, kind: DepKind, name: &str) -> bool {
        let field = kind.field();
        let Some(Json::Obj(m)) = self.json.get_mut(field) else { return false };
        let before = m.len();
        m.retain(|(k, _)| k != name);
        let removed = m.len() != before;
        if removed && m.is_empty() {
            self.json.remove(field);
        }
        removed
    }

    pub fn remove_dep(&mut self, name: &str) -> bool {
        let mut any = false;
        for kind in [DepKind::Prod, DepKind::Dev, DepKind::Optional] {
            any |= self.remove_from(kind, name);
        }
        any
    }

    pub fn render(&self) -> String {
        let mut s = self.json.write(&self.indent);
        s.push('\n');
        s
    }

    pub fn save(&mut self) -> Result<()> {
        std::fs::write(&self.path, self.render()).with_context(|| format!("cannot write {}", self.path.display()))?;
        self.existed = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(src: &str) -> Manifest {
        Manifest { path: PathBuf::from("package.json"), json: Json::parse(src).unwrap(), indent: "  ".into(), existed: true }
    }

    #[test]
    fn reads_requirements_with_precedence() {
        let mm = m(r#"{"dependencies":{"a":"^1","b":"^2"},"devDependencies":{"a":"^9","c":"*"},"optionalDependencies":{"b":"^3"}}"#);
        let r = mm.requirements();
        assert_eq!(r.deps.keys().collect::<Vec<_>>(), vec!["a"]);
        assert_eq!(r.dev.keys().collect::<Vec<_>>(), vec!["c"]);
        assert_eq!(r.optional["b"], "^3");
    }

    #[test]
    fn add_keeps_order_sorts_deps_and_moves_between_sections() {
        let mut mm = m("{\n  \"name\": \"x\",\n  \"scripts\": {},\n  \"dependencies\": {\n    \"z\": \"1\"\n  }\n}");
        mm.set_dep(DepKind::Prod, "a", "^1.0.0");
        mm.set_dep(DepKind::Dev, "z", "^2.0.0");
        let out = mm.render();
        let keys: Vec<_> = mm.json.as_obj().unwrap().iter().map(|(k, _)| k.clone()).collect();
        assert_eq!(keys, ["name", "scripts", "dependencies", "devDependencies"]);
        assert!(out.contains("\"a\": \"^1.0.0\""));
        assert!(!out.contains("\"z\": \"1\""));
        assert_eq!(mm.requirements().dev["z"], "^2.0.0");
    }

    #[test]
    fn remove_drops_empty_sections() {
        let mut mm = m(r#"{"name":"x","dependencies":{"a":"1"}}"#);
        assert!(mm.remove_dep("a"));
        assert!(!mm.remove_dep("a"));
        assert!(mm.json.get("dependencies").is_none());
    }
}
