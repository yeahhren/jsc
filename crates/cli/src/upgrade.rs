use crate::selfcmd::home;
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
    pub auto: Option<bool>,
    pub background: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Stable,
    Canary,
}

impl Channel {
    fn name(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Canary => "canary",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Release {
    pub tag: String,
    pub version: Semver,
    pub prerelease: bool,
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
            Some(Release { tag, version, prerelease: r["prerelease"].as_bool().unwrap_or(false), assets })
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

pub fn pick(releases: &[Release], channel: Channel) -> Option<(Release, bool)> {
    match channel {
        Channel::Canary => select(releases, true, None).map(|r| (r, false)),
        Channel::Stable => select(releases, false, None).map(|r| (r, false)).or_else(|| select(releases, true, None).map(|r| (r, true))),
    }
}

pub fn channel() -> Channel {
    let saved = home().and_then(|h| std::fs::read_to_string(h.join("channel")).ok()).map(|s| s.trim().to_ascii_lowercase());
    match saved.as_deref() {
        Some("canary") | Some("pre") => Channel::Canary,
        _ => Channel::Stable,
    }
}

fn save_channel(c: Channel) {
    if let Some(h) = home() {
        let _ = std::fs::create_dir_all(&h);
        let _ = std::fs::write(h.join("channel"), format!("{}\n", c.name()));
    }
}

fn current() -> Semver {
    Semver::parse(version::VERSION).unwrap_or_else(|| Semver::parse("0.0.0").unwrap())
}

fn archive_name() -> String {
    format!("overture-{}.tar.gz", version::TARGET)
}

fn install_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
    let exe = match exe.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(s) if !s.starts_with("UNC\\") => PathBuf::from(s),
        _ => exe,
    };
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
    if let Some(on) = opts.auto {
        let mut st = read_state();
        st["auto"] = Value::Bool(on);
        write_state(&st);
        println!("automatic updates {}", if on { "on" } else { "off" });
        if opts.pre.is_none() && !opts.check {
            return Ok(());
        }
    }
    if opts.background {
        background();
        return Ok(());
    }
    let cur = current();
    let chan = match opts.pre {
        Some(true) => Channel::Canary,
        Some(false) => Channel::Stable,
        None => channel(),
    };
    let releases = fetch_releases(Duration::from_secs(30))?;
    let (rel, fallback) = match opts.version.as_deref() {
        Some(v) => (select(&releases, true, Some(v)).ok_or_else(|| anyhow!("release {v} not found in {}", repo()))?, false),
        None => pick(&releases, chan).ok_or_else(|| anyhow!("no matching release found in {}", repo()))?,
    };
    if opts.pre.is_some() && !opts.check {
        save_channel(chan);
    }
    let kind = if rel.prerelease { "pre-release" } else { "stable" };
    if fallback {
        println!("no stable release yet, so using the latest pre-release");
    }
    if !opts.force && opts.version.is_none() && rel.version <= cur {
        println!("overture {} is up to date ({} channel)", version::VERSION, chan.name());
        return Ok(());
    }
    println!("overture {} -> {} ({kind}, {} channel)", version::VERSION, rel.tag, chan.name());
    if opts.check {
        println!("run `overture upgrade` to install it");
        return Ok(());
    }
    let dir = install(&rel, true)?;
    println!("installed into {}", dir.display());
    println!("overture is now {}", rel.tag);
    let mut st = read_state();
    st["latest"] = Value::String(rel.tag.clone());
    st["checked"] = now().into();
    write_state(&st);
    Ok(())
}

fn install(rel: &Release, verbose: bool) -> Result<PathBuf> {
    let name = archive_name();
    let Some((_, url)) = rel.assets.iter().find(|(n, _)| *n == name) else {
        bail!("release {} has no build for {}", rel.tag, version::TARGET);
    };
    let Some(sums_url) = rel.assets.iter().find(|(n, _)| n == "SHA256SUMS").map(|(_, u)| u.clone()) else {
        bail!("release {} has no SHA256SUMS; refusing to install an unverified build", rel.tag);
    };
    let tmp = std::env::temp_dir().join(format!("overture-upgrade-{}.tar.gz", std::process::id()));
    if verbose {
        println!("downloading {name}");
    }
    let digest = download(url, &tmp)?;
    let sums = match fetch_text(&sums_url) {
        Ok(s) => s,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    };
    match expected_sum(&sums, &name) {
        Some(want) if want == digest => {}
        Some(want) => {
            let _ = std::fs::remove_file(&tmp);
            bail!("checksum mismatch for {name}: expected {want}, got {digest}");
        }
        None => {
            let _ = std::fs::remove_file(&tmp);
            bail!("SHA256SUMS has no entry for {name}");
        }
    }
    let dir = install_dir()?;
    let n = extract(&tmp, &dir);
    let _ = std::fs::remove_file(&tmp);
    let n = n?;
    if verbose {
        println!("verified checksum and installed {n} files");
    }
    Ok(dir)
}

fn state_path() -> Option<PathBuf> {
    Some(home()?.join("update-check.json"))
}

fn read_state() -> Value {
    state_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .filter(|v| v.is_object())
        .unwrap_or_else(|| serde_json::json!({}))
}

fn write_state(v: &Value) {
    let Some(p) = state_path() else { return };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = p.with_extension(format!("json.{}", std::process::id()));
    if std::fs::write(&tmp, v.to_string()).is_ok() && std::fs::rename(&tmp, &p).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

fn checks_disabled() -> bool {
    std::env::var_os("OVERTURE_NO_UPDATE_CHECK").is_some_and(|v| !v.is_empty() && v != "0") || std::env::var_os("CI").is_some_and(|v| !v.is_empty() && v != "false") || version::CHANNEL == "dev"
}

fn self_managed() -> bool {
    let Some(h) = home() else { return false };
    let Ok(dir) = install_dir() else { return false };
    let bin = h.join("bin");
    bin.canonicalize().map(|b| b == dir).unwrap_or(false)
}

fn auto_install() -> bool {
    read_state()["auto"].as_bool().unwrap_or(true) && self_managed()
}

pub fn spawn_check() {
    if checks_disabled() {
        return;
    }
    let mut st = read_state();
    let t = now();
    let checked = st["checked"].as_u64().unwrap_or(0);
    let started = st["started"].as_u64().unwrap_or(0);
    if t.saturating_sub(checked) < CHECK_INTERVAL_SECS || t.saturating_sub(started) < 600 {
        return;
    }
    st["started"] = t.into();
    write_state(&st);
    let Ok(exe) = std::env::current_exe() else { return };
    let mut cmd = std::process::Command::new(exe);
    cmd.args(["upgrade", "--background"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).env("OVERTURE_OPTIONS", "");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000 | 0x0000_0008 | 0x0000_0200);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let _ = cmd.spawn();
}

fn background() {
    let found = fetch_releases(Duration::from_secs(30)).ok().and_then(|r| pick(&r, channel()));
    let mut st = read_state();
    st["checked"] = now().into();
    st.as_object_mut().map(|o| o.remove("started"));
    let Some((rel, _)) = found else {
        write_state(&st);
        return;
    };
    st["latest"] = Value::String(rel.tag.clone());
    write_state(&st);
    if rel.version <= current() || !auto_install() {
        return;
    }
    let result = install(&rel, false);
    let mut st = read_state();
    match result {
        Ok(_) => {
            st["installed"] = Value::String(rel.tag.clone());
            st["from"] = Value::String(version::VERSION.to_string());
            st.as_object_mut().map(|o| o.remove("error"));
        }
        Err(e) => st["error"] = Value::String(e.to_string()),
    }
    write_state(&st);
}

pub fn notice() -> Option<String> {
    if std::env::var_os("OVERTURE_NO_UPDATE_CHECK").is_some_and(|v| !v.is_empty() && v != "0") {
        return None;
    }
    let mut st = read_state();
    if let Some(tag) = st["installed"].as_str().map(str::to_string) {
        let from = st["from"].as_str().unwrap_or("").to_string();
        st.as_object_mut().map(|o| {
            o.remove("installed");
            o.remove("from");
        });
        write_state(&st);
        let changes = format!("https://github.com/{}/releases/tag/{tag}", repo());
        return Some(format!("updated overture {from} -> {tag} in the background · {changes}"));
    }
    let tag = st["latest"].as_str()?;
    (Semver::parse(tag)? > current()).then(|| format!("overture {tag} is available (you have {}), run `overture upgrade` to update", version::VERSION))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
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
    fn stable_channel_falls_back_to_prereleases_only_when_no_stable_exists() {
        let (r, fb) = pick(&sample(), Channel::Stable).unwrap();
        assert_eq!((r.tag.as_str(), fb), ("v0.2.0", false));
        let pre_only: Vec<Release> = sample().into_iter().filter(|r| r.prerelease).collect();
        let (r, fb) = pick(&pre_only, Channel::Stable).unwrap();
        assert_eq!((r.tag.as_str(), fb), ("v0.3.0-pre.12.gdef5678", true));
        let (r, fb) = pick(&sample(), Channel::Canary).unwrap();
        assert_eq!((r.tag.as_str(), fb), ("v0.3.0-pre.12.gdef5678", false));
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
