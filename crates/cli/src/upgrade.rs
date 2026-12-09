use crate::version::{self, Semver};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DEFAULT_REPO: &str = "yeahhren/overture";
const CHECK_INTERVAL_SECS: u64 = 24 * 3600;

pub struct Options {
    pub check: bool,
    pub pre: Option<bool>,
    pub version: Option<String>,
    pub force: bool,
}

#[derive(Clone, Debug)]
pub struct Release {
    pub tag: String,
    pub version: Semver,
    pub prerelease: bool,
    pub body: String,
    pub assets: Vec<(String, String)>,
}

fn repo() -> String {
    std::env::var("OVERTURE_REPO").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| DEFAULT_REPO.to_string())
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout(timeout)
        .user_agent(&format!("overture-cli/{}", version::VERSION))
        .build()
}

fn authorized(req: ureq::Request) -> ureq::Request {
    match std::env::var("GITHUB_TOKEN").ok().or_else(|| std::env::var("GH_TOKEN").ok()).filter(|t| !t.is_empty()) {
        Some(t) => req.set("Authorization", &format!("Bearer {t}")),
        None => req,
    }
}

fn parse_releases(v: &Value) -> Vec<Release> {
    let Some(list) = v.as_array() else { return vec![] };
    list.iter()
        .filter(|r| !r["draft"].as_bool().unwrap_or(false))
        .filter_map(|r| {
            let tag = r["tag_name"].as_str()?.to_string();
            let version = Semver::parse(&tag)?;
            let assets = r["assets"]
                .as_array()?
                .iter()
                .filter_map(|a| Some((a["name"].as_str()?.to_string(), a["browser_download_url"].as_str()?.to_string())))
                .collect();
            Some(Release { tag, version, prerelease: r["prerelease"].as_bool().unwrap_or(false), body: r["body"].as_str().unwrap_or("").to_string(), assets })
        })
        .collect()
}

pub fn fetch_releases(timeout: Duration) -> Result<Vec<Release>> {
    let url = format!("https://api.github.com/repos/{}/releases?per_page=50", repo());
    let resp = authorized(agent(timeout).get(&url).set("Accept", "application/vnd.github+json")).call().map_err(|e| anyhow!("cannot reach GitHub releases: {e}"))?;
    let v: Value = resp.into_json().context("invalid release listing")?;
    Ok(parse_releases(&v))
}

pub fn select(releases: &[Release], include_pre: bool, exact: Option<&str>) -> Option<Release> {
    if let Some(want) = exact {
        let target = Semver::parse(want)?;
        return releases.iter().find(|r| r.version == target).cloned();
    }
    releases.iter().filter(|r| include_pre || !r.prerelease).max_by(|a, b| a.version.cmp(&b.version)).cloned()
}

fn current() -> Semver {
    Semver::parse(version::VERSION).unwrap_or_else(|| Semver::parse("0.0.0").unwrap())
}

fn archive_name() -> String {
    format!("overture-{}.tar.gz", version::TARGET)
}

fn install_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
    exe.parent().map(|p| p.to_path_buf()).ok_or_else(|| anyhow!("cannot locate the install directory"))
}

fn download(url: &str, dest: &Path) -> Result<String> {
    let resp = authorized(agent(Duration::from_secs(900)).get(url).set("Accept", "application/octet-stream")).call().map_err(|e| anyhow!("download failed: {e}"))?;
    let mut reader = resp.into_reader();
    let mut file = std::fs::File::create(dest)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])?;
    }
    file.flush()?;
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn fetch_text(url: &str) -> Result<String> {
    authorized(agent(Duration::from_secs(60)).get(url)).call().map_err(|e| anyhow!("download failed: {e}"))?.into_string().map_err(Into::into)
}

fn expected_sum(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let (hash, file) = l.split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name).then(|| hash.to_lowercase())
    })
}

fn install_file(dest: &Path, data: &[u8], mode: Option<u32>) -> Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let staged = dest.with_extension(format!("{}.new", dest.extension().and_then(|e| e.to_str()).unwrap_or("")));
    std::fs::write(&staged, data)?;
    #[cfg(unix)]
    if let Some(m) = mode {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(m))?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    if dest.exists() {
        let aside = aside_path(dest);
        let _ = std::fs::remove_file(&aside);
        if std::fs::rename(dest, &aside).is_err() {
            let _ = std::fs::remove_file(&staged);
            bail!("cannot replace {} (is it in use?)", dest.display());
        }
    }
    std::fs::rename(&staged, dest).with_context(|| format!("cannot install {}", dest.display()))?;
    Ok(())
}

fn aside_path(p: &Path) -> PathBuf {
    let mut name = p.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".old");
    p.with_file_name(name)
}

pub fn cleanup() {
    if let Ok(exe) = std::env::current_exe() {
        let aside = aside_path(&exe);
        if aside.exists() {
            let _ = std::fs::remove_file(aside);
        }
    }
}

fn extract(archive: &Path, dir: &Path) -> Result<usize> {
    let file = std::fs::File::open(archive)?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
    let mut count = 0;
    for entry in tar.entries()? {
        let mut entry = entry?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path()?.into_owned();
        let rel: PathBuf = path.components().skip(1).collect();
        if rel.as_os_str().is_empty() || rel.components().any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::RootDir | std::path::Component::Prefix(_))) {
            continue;
        }
        let mode = entry.header().mode().ok();
        let mut data = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut data)?;
        install_file(&dir.join(&rel), &data, mode)?;
        count += 1;
    }
    Ok(count)
}

pub fn run(opts: Options) -> Result<()> {
    let cur = current();
    let include_pre = opts.pre.unwrap_or_else(|| cur.is_pre() || version::CHANNEL == "pre");
    let releases = fetch_releases(Duration::from_secs(30))?;
    let Some(rel) = select(&releases, include_pre, opts.version.as_deref()) else {
        bail!("no matching release found in {}", repo());
    };
    let channel = if rel.prerelease { "pre-release" } else { "stable" };
    if !opts.force && opts.version.is_none() && rel.version <= cur {
        println!("overture {} is up to date ({channel} channel)", version::VERSION);
        return Ok(());
    }
    println!("overture {} -> {} ({channel})", version::VERSION, rel.tag);
    if opts.check {
        println!("run `overture upgrade` to install it");
        return Ok(());
    }
    let name = archive_name();
    let Some((_, url)) = rel.assets.iter().find(|(n, _)| *n == name) else {
        bail!("release {} has no build for {}", rel.tag, version::TARGET);
    };
    let sums_url = rel.assets.iter().find(|(n, _)| n == "SHA256SUMS").map(|(_, u)| u.clone());
    let tmp = std::env::temp_dir().join(format!("overture-upgrade-{}.tar.gz", std::process::id()));
    println!("downloading {name}");
    let digest = download(url, &tmp)?;
    let verified = match sums_url {
        Some(u) => {
            let sums = fetch_text(&u)?;
            match expected_sum(&sums, &name) {
                Some(want) if want == digest => true,
                Some(want) => {
                    let _ = std::fs::remove_file(&tmp);
                    bail!("checksum mismatch for {name}: expected {want}, got {digest}");
                }
                None => bail!("SHA256SUMS has no entry for {name}"),
            }
        }
        None => false,
    };
    if !verified {
        let _ = std::fs::remove_file(&tmp);
        bail!("release {} has no SHA256SUMS; refusing to install an unverified build", rel.tag);
    }
    let dir = install_dir()?;
    let n = extract(&tmp, &dir);
    let _ = std::fs::remove_file(&tmp);
    let n = n?;
    println!("installed {} files into {}", n, dir.display());
    println!("overture is now {}", rel.tag);
    Ok(())
}

fn cache_path() -> Option<PathBuf> {
    let home = std::env::var_os("OVERTURE_HOME").map(PathBuf::from).or_else(|| std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(|h| PathBuf::from(h).join(".overture")))?;
    Some(home.join("update-check.json"))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn hint() -> Option<String> {
    if std::env::var_os("OVERTURE_NO_UPDATE_CHECK").is_some() || std::env::var_os("CI").is_some() {
        return None;
    }
    let path = cache_path()?;
    let cached: Option<Value> = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok());
    let fresh = cached.as_ref().and_then(|c| c["checked"].as_u64()).map(|t| now().saturating_sub(t) < CHECK_INTERVAL_SECS).unwrap_or(false);
    let mut latest = cached.as_ref().and_then(|c| c["latest"].as_str().map(str::to_string));
    if !fresh {
        let include_pre = current().is_pre() || version::CHANNEL == "pre";
        let handle = std::thread::spawn(move || fetch_releases(Duration::from_millis(1500)).ok().and_then(|r| select(&r, include_pre, None)).map(|r| r.tag));
        let started = std::time::Instant::now();
        while !handle.is_finished() && started.elapsed() < Duration::from_millis(1600) {
            std::thread::sleep(Duration::from_millis(20));
        }
        if handle.is_finished() {
            if let Ok(Some(tag)) = handle.join() {
                latest = Some(tag);
            }
        }
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&path, serde_json::json!({ "checked": now(), "latest": latest }).to_string());
    }
    let tag = latest?;
    (Semver::parse(&tag)? > current()).then(|| format!("a newer version is available: {tag} (you have {}); run `overture upgrade`", version::VERSION))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Vec<Release> {
        parse_releases(&json!([
            { "tag_name": "v0.2.0", "prerelease": false, "draft": false, "body": "", "assets": [] },
            { "tag_name": "v0.3.0-pre.4.gabc1234", "prerelease": true, "draft": false, "body": "", "assets": [] },
            { "tag_name": "v0.3.0-pre.12.gdef5678", "prerelease": true, "draft": false, "body": "", "assets": [] },
            { "tag_name": "v9.9.9", "prerelease": false, "draft": true, "body": "", "assets": [] },
            { "tag_name": "nightly", "prerelease": true, "draft": false, "body": "", "assets": [] }
        ]))
    }

    #[test]
    fn stable_channel_ignores_prereleases_and_drafts() {
        assert_eq!(select(&sample(), false, None).unwrap().tag, "v0.2.0");
    }

    #[test]
    fn pre_channel_picks_highest_prerelease() {
        assert_eq!(select(&sample(), true, None).unwrap().tag, "v0.3.0-pre.12.gdef5678");
    }

    #[test]
    fn exact_version_lookup() {
        assert_eq!(select(&sample(), false, Some("0.3.0-pre.4.gabc1234")).unwrap().tag, "v0.3.0-pre.4.gabc1234");
        assert!(select(&sample(), true, Some("1.0.0")).is_none());
    }

    #[test]
    fn checksum_lines_parse() {
        let sums = "AABB  overture-x.tar.gz\nccdd *other.tar.gz\n";
        assert_eq!(expected_sum(sums, "overture-x.tar.gz").as_deref(), Some("aabb"));
        assert_eq!(expected_sum(sums, "other.tar.gz").as_deref(), Some("ccdd"));
        assert!(expected_sum(sums, "missing").is_none());
    }

    #[test]
    fn aside_names_append_old() {
        assert_eq!(aside_path(Path::new("/x/overture.exe")), PathBuf::from("/x/overture.exe.old"));
    }

    #[test]
    fn extraction_strips_top_directory_and_blocks_traversal() {
        let dir = std::env::temp_dir().join(format!("ov-upg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let archive = dir.join("a.tar.gz");
        {
            let gz = flate2::write::GzEncoder::new(std::fs::File::create(&archive).unwrap(), flate2::Compression::fast());
            let mut b = tar::Builder::new(gz);
            for (path, body) in [("pkg/bin/tool", "x"), ("pkg/lib.txt", "y")] {
                let mut h = tar::Header::new_gnu();
                h.set_size(body.len() as u64);
                h.set_mode(0o755);
                h.set_cksum();
                b.append_data(&mut h, path, body.as_bytes()).unwrap();
            }
            b.into_inner().unwrap().finish().unwrap();
        }
        let out = dir.join("out");
        assert_eq!(extract(&archive, &out).unwrap(), 2);
        assert_eq!(std::fs::read_to_string(out.join("bin").join("tool")).unwrap(), "x");
        assert_eq!(std::fs::read_to_string(out.join("lib.txt")).unwrap(), "y");
        std::fs::write(out.join("lib.txt"), "old").unwrap();
        extract(&archive, &out).unwrap();
        assert_eq!(std::fs::read_to_string(out.join("lib.txt")).unwrap(), "y");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
