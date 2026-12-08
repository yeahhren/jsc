use crate::ui;
use anyhow::{anyhow, Result};
use overture_base::term::Tone;
use std::path::{Path, PathBuf};

const TOML: &str = "\
[project]
entry = \"src/index.ts\"

[build]
lto = \"thin\"

[gc]
nursery-mb = 8
min-mb = 64

[tier]
enabled = true

[log]
filter = \"warn\"
";

const INDEX: &str = "\
const greeting: string = \"hello from overture\";

function fib(n: number): number {
  return n < 2 ? n : fib(n - 1) + fib(n - 2);
}

console.log(greeting);
console.log(\"fib(30) =\", fib(30));
";

const GITIGNORE: &str = "/target\n/out\n*.exe\n*.obj\n*.o\noverture-crash-*.txt\n";

fn package_json(name: &str) -> String {
    format!(
        "{{\n  \"name\": \"{name}\",\n  \"version\": \"0.1.0\",\n  \"private\": true,\n  \"type\": \"module\",\n  \"main\": \"src/index.ts\",\n  \"scripts\": {{\n    \"start\": \"overture run src/index.ts\",\n    \"dev\": \"overture dev src/index.ts\",\n    \"build\": \"overture build src/index.ts -o out/{name}\",\n    \"check\": \"overture check src/index.ts\"\n  }}\n}}\n"
    )
}

fn sanitize(s: &str) -> String {
    let n: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect();
    let n = n.trim_matches('-').to_string();
    if n.is_empty() {
        "overture-app".to_string()
    } else {
        n
    }
}

fn write_new(path: &Path, text: &str, made: &mut Vec<PathBuf>, kept: &mut Vec<PathBuf>) -> Result<()> {
    if path.exists() {
        kept.push(path.to_path_buf());
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, text).map_err(|e| anyhow!("cannot write {}: {e}", path.display()))?;
    made.push(path.to_path_buf());
    Ok(())
}

pub fn run(dir: Option<&str>) -> Result<()> {
    let target = match dir {
        Some(d) => PathBuf::from(d),
        None => std::env::current_dir()?,
    };
    std::fs::create_dir_all(&target)?;
    let abs = target.canonicalize().unwrap_or_else(|_| target.clone());
    let name = sanitize(&abs.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    let mut made = vec![];
    let mut kept = vec![];
    write_new(&target.join("overture.toml"), TOML, &mut made, &mut kept)?;
    write_new(&target.join("package.json"), &package_json(&name), &mut made, &mut kept)?;
    write_new(&target.join("src").join("index.ts"), INDEX, &mut made, &mut kept)?;
    write_new(&target.join(".gitignore"), GITIGNORE, &mut made, &mut kept)?;
    let p = ui::out();
    println!("\n {} {}\n", p.strong(Tone::Accent, "overture init"), p.dim(&name));
    for f in &made {
        let rel = f.strip_prefix(&target).unwrap_or(f);
        println!("  {} {}", p.ok("+"), rel.display());
    }
    for f in &kept {
        let rel = f.strip_prefix(&target).unwrap_or(f);
        println!("  {} {} {}", p.dim("·"), rel.display(), p.dim("(exists, left alone)"));
    }
    println!("\n {}", p.bold("Next"));
    if dir.is_some() {
        println!("  {} cd {}", p.dim("$"), dir.unwrap_or("."));
    }
    println!("  {} overture run src/index.ts", p.dim("$"));
    println!("  {} overture build src/index.ts\n", p.dim("$"));
    Ok(())
}
