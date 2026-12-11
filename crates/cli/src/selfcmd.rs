use anyhow::{anyhow, bail, Result};
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

pub fn home() -> Option<PathBuf> {
    std::env::var_os("OVERTURE_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(|h| PathBuf::from(h).join(".overture")))
}

fn same(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

fn confirm(question: &str) -> Result<bool> {
    if !std::io::stdin().is_terminal() {
        bail!("cannot ask for confirmation without a terminal, so rerun with -y to confirm");
    }
    eprint!(" ? {question} [y/N] ");
    std::io::stderr().flush()?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes"))
}

pub fn run(sub: Option<&str>, yes: bool) -> Result<()> {
    match sub {
        Some("uninstall") => uninstall(yes),
        Some("update") => crate::upgrade::run(crate::upgrade::Options { check: false, pre: None, version: None, force: false, auto: None, background: false }),
        Some(other) => bail!("unknown `self` command `{other}` (use `overture self uninstall` or `overture self update`)"),
        None => bail!("usage: overture self uninstall | overture self update"),
    }
}

fn uninstall(yes: bool) -> Result<()> {
    let home = home().ok_or_else(|| anyhow!("cannot find your home directory"))?;
    let bin = home.join("bin");
    let exe = std::env::current_exe()?;
    let Some(exe_dir) = exe.parent() else { bail!("cannot locate the running executable") };
    if !same(exe_dir, &bin) {
        bail!("{} was not installed by the Overture installer, so remove it the same way you installed it", exe.display());
    }
    let profiles = read_profiles(&home);
    eprintln!();
    eprintln!(" this will remove:");
    eprintln!("   {}", home.display());
    #[cfg(windows)]
    eprintln!("   {} from your user PATH", bin.display());
    for p in &profiles {
        eprintln!("   the overture line in {}", p.display());
    }
    eprintln!();
    eprintln!(" downloaded npm packages stay in the package cache");
    eprintln!();
    if !yes && !confirm("uninstall overture?")? {
        eprintln!(" cancelled");
        return Ok(());
    }
    #[cfg(windows)]
    {
        let entry = std::fs::read_to_string(home.join("path-entry")).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| bin.display().to_string());
        winpath::remove(&entry)?;
    }
    let line = format!(". \"{}\"", home.join("env").display());
    for p in &profiles {
        if p.file_name().is_some_and(|n| n == "overture.env.fish") {
            let _ = std::fs::remove_file(p);
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(p) {
            let kept: Vec<&str> = text.lines().filter(|l| l.trim() != line).collect();
            let mut out = kept.join("\n");
            if text.ends_with('\n') && !out.is_empty() {
                out.push('\n');
            }
            if out != text {
                std::fs::write(p, out)?;
            }
        }
    }
    remove_home(&home)?;
    eprintln!(" overture is uninstalled, open a new terminal to refresh your PATH");
    Ok(())
}

fn read_profiles(home: &Path) -> Vec<PathBuf> {
    std::fs::read_to_string(home.join("profiles")).map(|t| t.lines().map(str::trim).filter(|l| !l.is_empty()).map(PathBuf::from).collect()).unwrap_or_default()
}

#[cfg(unix)]
fn remove_home(home: &Path) -> Result<()> {
    std::fs::remove_dir_all(home).map_err(|e| anyhow!("cannot remove {}: {e}", home.display()))
}

#[cfg(windows)]
fn remove_home(home: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    for entry in std::fs::read_dir(home)?.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n == "bin") {
                for f in std::fs::read_dir(&p)?.flatten() {
                    let _ = std::fs::remove_file(f.path());
                }
                continue;
            }
            let _ = std::fs::remove_dir_all(&p);
        } else {
            let _ = std::fs::remove_file(&p);
        }
    }
    let script = format!("ping -n 3 127.0.0.1 >NUL & rmdir /S /Q \"{}\"", home.display());
    std::process::Command::new("cmd")
        .args(["/D", "/C"])
        .raw_arg(format!("\"{script}\""))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(0x0800_0000 | 0x0000_0008)
        .spawn()
        .map_err(|e| anyhow!("cannot schedule removal of {}: {e}", home.display()))?;
    Ok(())
}

#[cfg(windows)]
mod winpath {
    use anyhow::{bail, Result};

    type Hkey = isize;
    const HKEY_CURRENT_USER: Hkey = 0x8000_0001u32 as i32 as isize;
    const KEY_READ: u32 = 0x20019;
    const KEY_WRITE: u32 = 0x20006;
    const REG_EXPAND_SZ: u32 = 2;
    const REG_SZ: u32 = 1;
    const WM_SETTINGCHANGE: u32 = 0x001A;
    const SMTO_ABORTIFHUNG: u32 = 0x0002;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegOpenKeyExW(key: Hkey, sub: *const u16, opts: u32, sam: u32, out: *mut Hkey) -> i32;
        fn RegQueryValueExW(key: Hkey, name: *const u16, reserved: *mut u32, kind: *mut u32, data: *mut u8, len: *mut u32) -> i32;
        fn RegSetValueExW(key: Hkey, name: *const u16, reserved: u32, kind: u32, data: *const u8, len: u32) -> i32;
        fn RegCloseKey(key: Hkey) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn SendMessageTimeoutW(hwnd: isize, msg: u32, wparam: usize, lparam: *const u16, flags: u32, timeout: u32, result: *mut usize) -> isize;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn norm(s: &str) -> String {
        s.trim().trim_end_matches(['\\', '/']).to_ascii_lowercase()
    }

    pub fn remove(entry: &str) -> Result<()> {
        unsafe {
            let mut key: Hkey = 0;
            if RegOpenKeyExW(HKEY_CURRENT_USER, wide("Environment").as_ptr(), 0, KEY_READ | KEY_WRITE, &mut key) != 0 {
                bail!("cannot open HKCU\\Environment");
            }
            let name = wide("Path");
            let mut kind = 0u32;
            let mut len = 0u32;
            let st = RegQueryValueExW(key, name.as_ptr(), std::ptr::null_mut(), &mut kind, std::ptr::null_mut(), &mut len);
            if st != 0 {
                RegCloseKey(key);
                return Ok(());
            }
            let mut buf = vec![0u16; (len as usize).div_ceil(2) + 1];
            let mut len2 = (buf.len() * 2) as u32;
            if RegQueryValueExW(key, name.as_ptr(), std::ptr::null_mut(), &mut kind, buf.as_mut_ptr() as *mut u8, &mut len2) != 0 {
                RegCloseKey(key);
                bail!("cannot read the user PATH");
            }
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let cur = String::from_utf16_lossy(&buf[..end]);
            let want = norm(entry);
            let kept: Vec<&str> = cur.split(';').filter(|p| !p.is_empty() && norm(p) != want).collect();
            let next = kept.join(";");
            if next != cur {
                let data = wide(&next);
                let k = if kind == REG_SZ { REG_SZ } else { REG_EXPAND_SZ };
                if RegSetValueExW(key, name.as_ptr(), 0, k, data.as_ptr() as *const u8, (data.len() * 2) as u32) != 0 {
                    RegCloseKey(key);
                    bail!("cannot write the user PATH");
                }
                let mut r = 0usize;
                SendMessageTimeoutW(0xffff, WM_SETTINGCHANGE, 0, wide("Environment").as_ptr(), SMTO_ABORTIFHUNG, 5000, &mut r);
            }
            RegCloseKey(key);
        }
        Ok(())
    }
}
