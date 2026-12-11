use std::path::Path;

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

fn scan(text: &str, pat: &str, keys: &mut Vec<String>) {
    let mut rest = text;
    while let Some(i) = rest.find(pat) {
        rest = &rest[i + pat.len()..];
        if let Some(j) = rest.find('"') {
            let k = &rest[..j];
            if !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                keys.push(k.to_string());
            }
        }
    }
}

fn main() {
    let src = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("src");
    println!("cargo:rerun-if-changed=src");
    let mut files = Vec::new();
    walk(&src, &mut files);
    files.sort();
    let mut keys = Vec::new();
    for f in &files {
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        if f.ends_with("lib.rs") || f.ends_with("strip.rs") {
            continue;
        }
        scan(&text, "gate!(\"", &mut keys);
        scan(&text, "gate_op!(\"", &mut keys);
        scan(&text, "export_name = \"ov_bi_", &mut keys);
    }
    keys.sort();
    keys.dedup();
    let mut s = String::from("pub static KEYS: &[&str] = &[\n");
    for k in &keys {
        s.push_str(&format!("    \"{k}\",\n"));
    }
    s.push_str("];\n\n#[macro_export]\nmacro_rules! all_gates {\n    () => {{\n        extern \"Rust\" {\n");
    for (i, k) in keys.iter().enumerate() {
        s.push_str(&format!("            #[link_name = \"ov_bi_{k}\"]\n            fn g{i}();\n"));
    }
    s.push_str("        }\n        vec![\n");
    for (i, k) in keys.iter().enumerate() {
        s.push_str(&format!("            $crate::strip::Entry {{ hash: $crate::strip::key_hash(\"{k}\"), addr: g{i} as usize }},\n"));
    }
    s.push_str("        ]\n    }};\n}\n");
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("gates.rs");
    std::fs::write(out, s).unwrap();
}
