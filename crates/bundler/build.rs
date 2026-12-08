use std::fmt::Write;
use std::path::Path;

fn walk(dir: &Path, base: &Path, out: &mut Vec<(String, String)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, base, out);
        } else if p.extension().is_some_and(|x| x == "js") {
            let rel = p.strip_prefix(base).unwrap().to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
            out.push((rel, p.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/")));
        }
    }
}

fn main() {
    let root = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("std");
    let mut files = Vec::new();
    walk(&root, &root, &mut files);
    files.sort();
    let mut src = String::from("pub fn lookup(name: &str) -> Option<&'static str> {\n    Some(match name {\n");
    for (rel, abs) in &files {
        let (ns, rest) = rel.split_once('/').unwrap();
        let stem = rest.trim_end_matches(".js").replace("__", "/");
        writeln!(src, "        \"{ns}:{stem}\" => include_str!(\"{abs}\"),").unwrap();
    }
    src.push_str("        _ => return None,\n    })\n}\n");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("std_index.rs");
    std::fs::write(out, src).unwrap();
    println!("cargo:rerun-if-changed=std");
}
