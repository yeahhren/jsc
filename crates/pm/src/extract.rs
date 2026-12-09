use anyhow::{anyhow, bail, Context, Result};
use flate2::read::GzDecoder;
use std::fs;
use std::io::{self, BufReader};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub files: u64,
    pub bytes: u64,
}

pub fn temp_sibling(dest: &Path) -> PathBuf {
    let name = dest.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "pkg".to_string());
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    dest.with_file_name(format!(".{name}.overture-tmp-{}-{n}", std::process::id()))
}

pub fn sanitize(path: &Path) -> Result<Option<PathBuf>> {
    let mut out = PathBuf::new();
    let mut first = true;
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::Normal(n) => {
                if first {
                    first = false;
                    continue;
                }
                let s = n.to_string_lossy();
                if s.contains('\\') || s.contains('\0') || (cfg!(windows) && s.contains(':')) {
                    bail!("unsafe path `{}` in archive", path.display());
                }
                out.push(n);
            }
            _ => bail!("unsafe path `{}` in archive", path.display()),
        }
    }
    Ok(if out.as_os_str().is_empty() { None } else { Some(out) })
}

pub fn extract_tgz(archive: &Path, dest: &Path) -> Result<Stats> {
    let file = fs::File::open(archive).with_context(|| format!("cannot open {}", archive.display()))?;
    let tmp = temp_sibling(dest);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).with_context(|| format!("cannot create {}", parent.display()))?;
    }
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).with_context(|| format!("cannot create {}", tmp.display()))?;
    let stats = match unpack(file, &tmp) {
        Ok(s) => s,
        Err(e) => {
            let _ = fs::remove_dir_all(&tmp);
            return Err(e);
        }
    };
    if dest.exists() {
        fs::remove_dir_all(dest).with_context(|| format!("cannot replace {}", dest.display()))?;
    }
    if let Err(e) = fs::rename(&tmp, dest) {
        let _ = fs::remove_dir_all(&tmp);
        return Err(anyhow!("cannot move into {}: {e}", dest.display()));
    }
    Ok(stats)
}

fn unpack<R: io::Read>(src: R, into: &Path) -> Result<Stats> {
    let mut ar = tar::Archive::new(GzDecoder::new(BufReader::with_capacity(64 * 1024, src)));
    let mut stats = Stats::default();
    for entry in ar.entries().context("not a valid tarball")? {
        let mut e = entry.context("corrupt tarball entry")?;
        let kind = e.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) {
            continue;
        }
        let raw = e.path().context("bad path in tarball")?.into_owned();
        let Some(rel) = sanitize(&raw)? else { continue };
        let target = into.join(&rel);
        if kind.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mode = e.header().mode().unwrap_or(0o644);
        let mut out = fs::File::create(&target).with_context(|| format!("cannot write {}", target.display()))?;
        stats.bytes += io::copy(&mut e, &mut out).with_context(|| format!("cannot extract {}", rel.display()))?;
        stats.files += 1;
        drop(out);
        set_mode(&target, mode);
    }
    Ok(stats)
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let m = if mode & 0o111 != 0 { 0o755 } else { 0o644 };
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(m));
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) {}

#[cfg(test)]
pub mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;

    pub fn build_tgz(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut tar_bytes = Vec::new();
        {
            let mut b = tar::Builder::new(&mut tar_bytes);
            for (path, data) in entries {
                let mut h = tar::Header::new_gnu();
                h.set_size(data.len() as u64);
                h.set_mode(0o644);
                h.set_entry_type(tar::EntryType::Regular);
                h.set_cksum();
                b.append_data(&mut h, path, *data).unwrap();
            }
            b.finish().unwrap();
        }
        let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
        io::Write::write_all(&mut gz, &tar_bytes).unwrap();
        gz.finish().unwrap()
    }

    pub fn scratch(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("overture-pm-test-{}-{tag}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn extracts_and_strips_root() {
        let dir = scratch("extract");
        let tgz = build_tgz(&[("package/package.json", b"{\"name\":\"a\"}"), ("package/lib/index.js", b"module.exports=1"), ("package/readme.md", b"hi")]);
        let archive = dir.join("a.tgz");
        fs::write(&archive, tgz).unwrap();
        let dest = dir.join("node_modules").join("@s").join("a");
        let st = extract_tgz(&archive, &dest).unwrap();
        assert_eq!(st.files, 3);
        assert_eq!(fs::read_to_string(dest.join("lib").join("index.js")).unwrap(), "module.exports=1");
        assert_eq!(fs::read_to_string(dest.join("package.json")).unwrap(), "{\"name\":\"a\"}");
        let leftovers: Vec<_> = fs::read_dir(dest.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert_eq!(leftovers, vec!["a".to_string()]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn replaces_existing_directory() {
        let dir = scratch("replace");
        let archive = dir.join("a.tgz");
        fs::write(&archive, build_tgz(&[("package/new.js", b"1")])).unwrap();
        let dest = dir.join("pkg");
        fs::create_dir_all(&dest).unwrap();
        fs::write(dest.join("old.js"), "x").unwrap();
        extract_tgz(&archive, &dest).unwrap();
        assert!(dest.join("new.js").is_file());
        assert!(!dest.join("old.js").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitize_blocks_traversal() {
        assert!(sanitize(Path::new("package/../../evil")).is_err());
        assert!(sanitize(Path::new("/abs/evil")).is_err());
        assert!(sanitize(Path::new("package/a\\..\\b")).is_err());
        assert_eq!(sanitize(Path::new("package/a/b.js")).unwrap().unwrap(), PathBuf::from("a").join("b.js"));
        assert!(sanitize(Path::new("package")).unwrap().is_none());
        assert!(sanitize(Path::new("./package/")).unwrap().is_none());
    }

    #[test]
    fn corrupt_archive_leaves_nothing_behind() {
        let dir = scratch("corrupt");
        let archive = dir.join("bad.tgz");
        fs::write(&archive, b"this is not gzip").unwrap();
        let dest = dir.join("pkg");
        assert!(extract_tgz(&archive, &dest).is_err());
        assert!(!dest.exists());
        let n = fs::read_dir(&dir).unwrap().count();
        assert_eq!(n, 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
