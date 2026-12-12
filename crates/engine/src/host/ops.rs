use super::{Data, Fault, OpFn, OpResult};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

static FDS: Mutex<Option<HashMap<i32, File>>> = Mutex::new(None);
static NEXT_FD: Mutex<i32> = Mutex::new(3);

fn with_fds<R>(f: impl FnOnce(&mut HashMap<i32, File>) -> R) -> R {
    let mut g = FDS.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(HashMap::new))
}

pub fn io_fault(e: &std::io::Error, syscall: &str, path: Option<&str>) -> Fault {
    use std::io::ErrorKind as K;
    let raw = e.raw_os_error().unwrap_or(0);
    let (code, desc, errno) = match (e.kind(), raw) {
        (K::NotFound, _) | (_, 2) | (_, 3) => ("ENOENT", "no such file or directory", -2),
        (K::PermissionDenied, _) | (_, 5) => ("EACCES", "permission denied", -13),
        (K::AlreadyExists, _) | (_, 80) | (_, 183) | (_, 17) => ("EEXIST", "file already exists", -17),
        (_, 145) | (_, 39) | (_, 66) => ("ENOTEMPTY", "directory not empty", -39),
        (_, 267) | (_, 20) => ("ENOTDIR", "not a directory", -20),
        (_, 21) => ("EISDIR", "illegal operation on a directory", -21),
        (K::BrokenPipe, _) => ("EPIPE", "broken pipe", -32),
        (K::InvalidInput, _) => ("EINVAL", "invalid argument", -22),
        (K::TimedOut, _) => ("ETIMEDOUT", "connection timed out", -110),
        (K::ConnectionRefused, _) => ("ECONNREFUSED", "connection refused", -111),
        (K::ConnectionReset, _) => ("ECONNRESET", "connection reset by peer", -104),
        (K::AddrInUse, _) => ("EADDRINUSE", "address already in use", -98),
        _ => ("EIO", "i/o error", -5),
    };
    let message = match path {
        Some(p) => format!("{code}: {desc}, {syscall} '{p}'"),
        None => format!("{code}: {desc}, {syscall}"),
    };
    Fault { kind: 0, code: code.to_string(), message, syscall: syscall.to_string(), path: path.map(str::to_string), errno }
}

fn arg(a: &[Data], i: usize) -> &Data {
    a.get(i).unwrap_or(&Data::Undef)
}

fn path_arg(a: &[Data], i: usize) -> Result<&str, Fault> {
    arg(a, i).str()
}

fn ms(t: SystemTime) -> f64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs_f64() * 1000.0,
        Err(e) => -e.duration().as_secs_f64() * 1000.0,
    }
}

fn stat_json(md: &fs::Metadata) -> String {
    let ty = if md.file_type().is_symlink() {
        "symlink"
    } else if md.is_dir() {
        "dir"
    } else if md.is_file() {
        "file"
    } else {
        "other"
    };
    #[cfg(unix)]
    let (mode, ino, dev, uid, gid, nlink) = {
        use std::os::unix::fs::MetadataExt;
        (md.mode(), md.ino(), md.dev(), md.uid(), md.gid(), md.nlink())
    };
    #[cfg(not(unix))]
    let (mode, ino, dev, uid, gid, nlink) = {
        let kind = if md.is_dir() { 0o040000 } else { 0o100000 };
        let perm = if md.permissions().readonly() { 0o444 } else { 0o666 };
        let perm = if md.is_dir() { perm | 0o111 } else { perm };
        (kind | perm, 0u64, 0u64, 0u32, 0u32, 1u64)
    };
    let birth = md.created().map(ms).unwrap_or(0.0);
    let m = md.modified().map(ms).unwrap_or(0.0);
    let at = md.accessed().map(ms).unwrap_or(m);
    serde_json::json!({
        "type": ty, "size": md.len(), "mode": mode, "ino": ino, "dev": dev, "uid": uid, "gid": gid, "nlink": nlink,
        "mtimeMs": m, "atimeMs": at, "ctimeMs": m, "birthtimeMs": birth,
    })
    .to_string()
}

fn fs_read_file(a: &[Data]) -> OpResult {
    let p = path_arg(a, 0)?;
    let mut f = File::open(p).map_err(|e| io_fault(&e, "open", Some(p)))?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).map_err(|e| io_fault(&e, "read", Some(p)))?;
    Ok(Data::Bytes(buf))
}

fn fs_write_file(a: &[Data]) -> OpResult {
    let p = path_arg(a, 0)?;
    let data = arg(a, 1).bytes()?;
    let flag = match arg(a, 2) {
        Data::Str(s) => s.as_str(),
        _ => "w",
    };
    let mut o = OpenOptions::new();
    match flag {
        "a" | "a+" | "as" => o.append(true).create(true),
        "wx" | "xw" => o.write(true).create_new(true),
        _ => o.write(true).create(true).truncate(true),
    };
    let mut f = o.open(p).map_err(|e| io_fault(&e, "open", Some(p)))?;
    f.write_all(&data).map_err(|e| io_fault(&e, "write", Some(p)))?;
    Ok(Data::Undef)
}

fn fs_stat(a: &[Data]) -> OpResult {
    let p = path_arg(a, 0)?;
    let follow = !arg(a, 1).bool();
    let md = if follow { fs::metadata(p) } else { fs::symlink_metadata(p) };
    match md {
        Ok(m) => Ok(Data::Str(stat_json(&m))),
        Err(e) if arg(a, 2).bool() && e.kind() == std::io::ErrorKind::NotFound => Ok(Data::Undef),
        Err(e) => Err(io_fault(&e, if follow { "stat" } else { "lstat" }, Some(p))),
    }
}

fn fs_readdir(a: &[Data]) -> OpResult {
    let p = path_arg(a, 0)?;
    let rd = fs::read_dir(p).map_err(|e| io_fault(&e, "scandir", Some(p)))?;
    let mut out = Vec::new();
    for ent in rd {
        let ent = ent.map_err(|e| io_fault(&e, "scandir", Some(p)))?;
        let ft = ent.file_type().ok();
        let kind = match ft {
            Some(t) if t.is_symlink() => 3.0,
            Some(t) if t.is_dir() => 2.0,
            Some(t) if t.is_file() => 1.0,
            _ => 0.0,
        };
        out.push(Data::List(vec![Data::Str(ent.file_name().to_string_lossy().to_string()), Data::Num(kind)]));
    }
    Ok(Data::List(out))
}

fn fs_mkdir(a: &[Data]) -> OpResult {
    let p = path_arg(a, 0)?;
    if arg(a, 1).bool() {
        let existed = Path::new(p).is_dir();
        fs::create_dir_all(p).map_err(|e| io_fault(&e, "mkdir", Some(p)))?;
        return Ok(if existed { Data::Undef } else { Data::Str(p.to_string()) });
    }
    fs::create_dir(p).map_err(|e| io_fault(&e, "mkdir", Some(p)))?;
    Ok(Data::Undef)
}

fn fs_rm(a: &[Data]) -> OpResult {
    let p = path_arg(a, 0)?;
    let recursive = arg(a, 1).bool();
    let force = arg(a, 2).bool();
    let md = match fs::symlink_metadata(p) {
        Ok(m) => m,
        Err(e) if force && e.kind() == std::io::ErrorKind::NotFound => return Ok(Data::Undef),
        Err(e) => return Err(io_fault(&e, "rm", Some(p))),
    };
    let r = if md.is_dir() && !md.file_type().is_symlink() {
        if recursive {
            fs::remove_dir_all(p)
        } else {
            fs::remove_dir(p)
        }
    } else {
        fs::remove_file(p).or_else(|e| if md.file_type().is_symlink() { fs::remove_dir(p) } else { Err(e) })
    };
    r.map_err(|e| io_fault(&e, if md.is_dir() { "rmdir" } else { "unlink" }, Some(p)))?;
    Ok(Data::Undef)
}

fn fs_rename(a: &[Data]) -> OpResult {
    let (from, to) = (path_arg(a, 0)?, path_arg(a, 1)?);
    fs::rename(from, to).map_err(|e| io_fault(&e, "rename", Some(from)))?;
    Ok(Data::Undef)
}

fn fs_copy_file(a: &[Data]) -> OpResult {
    let (from, to) = (path_arg(a, 0)?, path_arg(a, 1)?);
    if arg(a, 2).bool() && Path::new(to).exists() {
        return Err(io_fault(&std::io::Error::from(std::io::ErrorKind::AlreadyExists), "copyfile", Some(to)));
    }
    fs::copy(from, to).map_err(|e| io_fault(&e, "copyfile", Some(from)))?;
    Ok(Data::Undef)
}

fn fs_exists(a: &[Data]) -> OpResult {
    Ok(Data::Bool(Path::new(path_arg(a, 0)?).exists()))
}

fn fs_realpath(a: &[Data]) -> OpResult {
    let p = path_arg(a, 0)?;
    let r = fs::canonicalize(p).map_err(|e| io_fault(&e, "realpath", Some(p)))?;
    Ok(Data::Str(r.to_string_lossy().trim_start_matches(r"\\?\").to_string()))
}

fn fs_readlink(a: &[Data]) -> OpResult {
    let p = path_arg(a, 0)?;
    let r = fs::read_link(p).map_err(|e| io_fault(&e, "readlink", Some(p)))?;
    Ok(Data::Str(r.to_string_lossy().to_string()))
}

fn fs_symlink(a: &[Data]) -> OpResult {
    let (target, link) = (path_arg(a, 0)?, path_arg(a, 1)?);
    #[cfg(windows)]
    let r = if Path::new(target).is_dir() { std::os::windows::fs::symlink_dir(target, link) } else { std::os::windows::fs::symlink_file(target, link) };
    #[cfg(unix)]
    let r = std::os::unix::fs::symlink(target, link);
    r.map_err(|e| io_fault(&e, "symlink", Some(link)))?;
    Ok(Data::Undef)
}

fn fs_chmod(a: &[Data]) -> OpResult {
    let p = path_arg(a, 0)?;
    let mode = arg(a, 1).num()? as u32;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(p, fs::Permissions::from_mode(mode)).map_err(|e| io_fault(&e, "chmod", Some(p)))?;
    }
    #[cfg(not(unix))]
    {
        let md = fs::metadata(p).map_err(|e| io_fault(&e, "chmod", Some(p)))?;
        let mut perm = md.permissions();
        perm.set_readonly(mode & 0o200 == 0);
        fs::set_permissions(p, perm).map_err(|e| io_fault(&e, "chmod", Some(p)))?;
    }
    Ok(Data::Undef)
}

fn fs_truncate(a: &[Data]) -> OpResult {
    let p = path_arg(a, 0)?;
    let len = match arg(a, 1) {
        Data::Num(n) => *n as u64,
        _ => 0,
    };
    let f = OpenOptions::new().write(true).open(p).map_err(|e| io_fault(&e, "open", Some(p)))?;
    f.set_len(len).map_err(|e| io_fault(&e, "ftruncate", Some(p)))?;
    Ok(Data::Undef)
}

fn fs_utimes(a: &[Data]) -> OpResult {
    let p = path_arg(a, 0)?;
    let at = arg(a, 1).num()?;
    let mt = arg(a, 2).num()?;
    let f = OpenOptions::new().write(true).open(p).map_err(|e| io_fault(&e, "utime", Some(p)))?;
    let to = |s: f64| UNIX_EPOCH + std::time::Duration::from_secs_f64(s.max(0.0));
    f.set_times(fs::FileTimes::new().set_accessed(to(at)).set_modified(to(mt))).map_err(|e| io_fault(&e, "utime", Some(p)))?;
    Ok(Data::Undef)
}

fn fs_mkdtemp(a: &[Data]) -> OpResult {
    let prefix = path_arg(a, 0)?;
    for _ in 0..64 {
        let mut b = [0u8; 4];
        let _ = getrandom::fill(&mut b);
        let name = format!("{prefix}{:08x}", u32::from_le_bytes(b));
        match fs::create_dir(&name) {
            Ok(_) => return Ok(Data::Str(name)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(io_fault(&e, "mkdtemp", Some(&name))),
        }
    }
    Err(Fault::new("EEXIST", "could not create a unique temporary directory"))
}

fn fs_open(a: &[Data]) -> OpResult {
    let p = path_arg(a, 0)?;
    let flags = match arg(a, 1) {
        Data::Str(s) => s.as_str(),
        _ => "r",
    };
    let mut o = OpenOptions::new();
    match flags {
        "r" | "rs" | "sr" => o.read(true),
        "r+" | "rs+" | "sr+" => o.read(true).write(true),
        "w" => o.write(true).create(true).truncate(true),
        "wx" | "xw" => o.write(true).create_new(true),
        "w+" => o.read(true).write(true).create(true).truncate(true),
        "wx+" | "xw+" => o.read(true).write(true).create_new(true),
        "a" | "as" | "sa" => o.append(true).create(true),
        "ax" | "xa" => o.append(true).create_new(true),
        "a+" | "as+" | "sa+" => o.read(true).append(true).create(true),
        "ax+" | "xa+" => o.read(true).append(true).create_new(true),
        other => return Err(Fault::type_error(format!("The argument 'flags' is invalid. Received '{other}'"))),
    };
    let f = o.open(p).map_err(|e| io_fault(&e, "open", Some(p)))?;
    let fd = {
        let mut n = NEXT_FD.lock().unwrap_or_else(|e| e.into_inner());
        *n += 1;
        *n
    };
    with_fds(|t| t.insert(fd, f));
    Ok(Data::Num(fd as f64))
}

fn bad_fd(syscall: &str) -> Fault {
    Fault { kind: 0, code: "EBADF".into(), message: format!("EBADF: bad file descriptor, {syscall}"), syscall: syscall.into(), path: None, errno: -9 }
}

fn fs_close(a: &[Data]) -> OpResult {
    let fd = arg(a, 0).num()? as i32;
    with_fds(|t| t.remove(&fd)).ok_or_else(|| bad_fd("close"))?;
    Ok(Data::Undef)
}

fn fs_read(a: &[Data]) -> OpResult {
    let fd = arg(a, 0).num()? as i32;
    let len = arg(a, 1).num()? as usize;
    let pos = match arg(a, 2) {
        Data::Num(n) if *n >= 0.0 => Some(*n as u64),
        _ => None,
    };
    with_fds(|t| {
        let f = t.get_mut(&fd).ok_or_else(|| bad_fd("read"))?;
        if let Some(p) = pos {
            f.seek(SeekFrom::Start(p)).map_err(|e| io_fault(&e, "read", None))?;
        }
        let mut buf = vec![0u8; len];
        let mut got = 0;
        while got < len {
            let n = f.read(&mut buf[got..]).map_err(|e| io_fault(&e, "read", None))?;
            if n == 0 {
                break;
            }
            got += n;
        }
        buf.truncate(got);
        Ok(Data::Bytes(buf))
    })
}

fn fs_write(a: &[Data]) -> OpResult {
    let fd = arg(a, 0).num()? as i32;
    let data = arg(a, 1).bytes()?;
    let pos = match arg(a, 2) {
        Data::Num(n) if *n >= 0.0 => Some(*n as u64),
        _ => None,
    };
    if fd == 1 || fd == 2 {
        return write_std(fd, &data);
    }
    with_fds(|t| {
        let f = t.get_mut(&fd).ok_or_else(|| bad_fd("write"))?;
        if let Some(p) = pos {
            f.seek(SeekFrom::Start(p)).map_err(|e| io_fault(&e, "write", None))?;
        }
        f.write_all(&data).map_err(|e| io_fault(&e, "write", None))?;
        Ok(Data::Num(data.len() as f64))
    })
}

fn fs_fstat(a: &[Data]) -> OpResult {
    let fd = arg(a, 0).num()? as i32;
    with_fds(|t| {
        let f = t.get(&fd).ok_or_else(|| bad_fd("fstat"))?;
        let md = f.metadata().map_err(|e| io_fault(&e, "fstat", None))?;
        Ok(Data::Str(stat_json(&md)))
    })
}

fn fs_fsync(a: &[Data]) -> OpResult {
    let fd = arg(a, 0).num()? as i32;
    with_fds(|t| {
        let f = t.get(&fd).ok_or_else(|| bad_fd("fsync"))?;
        f.sync_all().map_err(|e| io_fault(&e, "fsync", None))?;
        Ok(Data::Undef)
    })
}

fn fs_ftruncate(a: &[Data]) -> OpResult {
    let fd = arg(a, 0).num()? as i32;
    let len = match arg(a, 1) {
        Data::Num(n) => *n as u64,
        _ => 0,
    };
    with_fds(|t| {
        let f = t.get(&fd).ok_or_else(|| bad_fd("ftruncate"))?;
        f.set_len(len).map_err(|e| io_fault(&e, "ftruncate", None))?;
        Ok(Data::Undef)
    })
}

fn write_std(fd: i32, data: &[u8]) -> OpResult {
    let r = if fd == 2 {
        let mut e = std::io::stderr().lock();
        e.write_all(data).and_then(|_| e.flush())
    } else {
        let mut o = std::io::stdout().lock();
        o.write_all(data)
    };
    r.map_err(|e| io_fault(&e, "write", None))?;
    Ok(Data::Num(data.len() as f64))
}

fn io_stdout(a: &[Data]) -> OpResult {
    write_std(1, &arg(a, 0).bytes()?)
}

fn io_stderr(a: &[Data]) -> OpResult {
    write_std(2, &arg(a, 0).bytes()?)
}

pub fn flush_stdio() {
    let _ = std::io::stdout().flush();
    overture_rt::flush_out();
    let _ = std::io::stderr().flush();
}

fn io_flush(_: &[Data]) -> OpResult {
    flush_stdio();
    Ok(Data::Undef)
}

fn io_stdin(a: &[Data]) -> OpResult {
    let len = match arg(a, 0) {
        Data::Num(n) if *n > 0.0 => *n as usize,
        _ => 65536,
    };
    let mut buf = vec![0u8; len];
    let n = std::io::stdin().lock().read(&mut buf).map_err(|e| io_fault(&e, "read", None))?;
    buf.truncate(n);
    Ok(Data::Bytes(buf))
}

fn io_isatty(a: &[Data]) -> OpResult {
    use std::io::IsTerminal;
    Ok(Data::Bool(match arg(a, 0).num()? as i32 {
        0 => std::io::stdin().is_terminal(),
        1 => std::io::stdout().is_terminal(),
        2 => std::io::stderr().is_terminal(),
        _ => false,
    }))
}

fn proc_argv(_: &[Data]) -> OpResult {
    Ok(Data::List(std::env::args().map(Data::Str).collect()))
}

fn proc_env(_: &[Data]) -> OpResult {
    Ok(Data::List(std::env::vars_os().map(|(k, v)| Data::List(vec![Data::Str(k.to_string_lossy().to_string()), Data::Str(v.to_string_lossy().to_string())])).collect()))
}

fn proc_setenv(a: &[Data]) -> OpResult {
    let k = arg(a, 0).str()?;
    match arg(a, 1) {
        Data::Undef => unsafe { std::env::remove_var(k) },
        v => unsafe { std::env::set_var(k, v.str()?) },
    }
    Ok(Data::Undef)
}

fn proc_cwd(_: &[Data]) -> OpResult {
    let d = std::env::current_dir().map_err(|e| io_fault(&e, "uv_cwd", None))?;
    Ok(Data::Str(d.to_string_lossy().trim_start_matches(r"\\?\").to_string()))
}

fn proc_chdir(a: &[Data]) -> OpResult {
    let p = path_arg(a, 0)?;
    std::env::set_current_dir(p).map_err(|e| io_fault(&e, "chdir", Some(p)))?;
    Ok(Data::Undef)
}

fn proc_exit(a: &[Data]) -> OpResult {
    let code = match arg(a, 0) {
        Data::Num(n) => *n as i32,
        _ => 0,
    };
    let _ = std::io::stdout().flush();
    overture_rt::flush_out();
    crate::tier::shutdown();
    std::process::exit(code)
}

fn start() -> Instant {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    *START.get_or_init(Instant::now)
}

fn proc_hrtime(_: &[Data]) -> OpResult {
    Ok(Data::Num(start().elapsed().as_nanos() as f64 + 1e9))
}

fn proc_uptime(_: &[Data]) -> OpResult {
    Ok(Data::Num(start().elapsed().as_secs_f64()))
}

fn time_now(_: &[Data]) -> OpResult {
    Ok(Data::Num(ms(SystemTime::now())))
}

fn proc_pid(_: &[Data]) -> OpResult {
    Ok(Data::Num(std::process::id() as f64))
}

fn proc_exec_path(_: &[Data]) -> OpResult {
    let p = std::env::current_exe().map_err(|e| io_fault(&e, "uv_exepath", None))?;
    Ok(Data::Str(p.to_string_lossy().trim_start_matches(r"\\?\").to_string()))
}

#[cfg(windows)]
mod win {
    #[repr(C)]
    pub struct MemStatus {
        pub length: u32,
        pub load: u32,
        pub total_phys: u64,
        pub avail_phys: u64,
        pub total_page: u64,
        pub avail_page: u64,
        pub total_virt: u64,
        pub avail_virt: u64,
        pub avail_ext: u64,
    }

    #[repr(C)]
    pub struct ProcMem {
        pub cb: u32,
        pub page_faults: u32,
        pub peak_working: usize,
        pub working: usize,
        pub peak_paged: usize,
        pub paged: usize,
        pub peak_nonpaged: usize,
        pub nonpaged: usize,
        pub pagefile: usize,
        pub peak_pagefile: usize,
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct FileTime {
        pub lo: u32,
        pub hi: u32,
    }

    extern "system" {
        pub fn GlobalMemoryStatusEx(s: *mut MemStatus) -> i32;
        pub fn GetCurrentProcess() -> isize;
        pub fn K32GetProcessMemoryInfo(p: isize, c: *mut ProcMem, cb: u32) -> i32;
        pub fn GetTickCount64() -> u64;
        pub fn GetProcessTimes(p: isize, created: *mut FileTime, exited: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
    }
}

fn cpu_times() -> (f64, f64) {
    #[cfg(windows)]
    unsafe {
        let (mut c, mut e, mut k, mut u) = (win::FileTime::default(), win::FileTime::default(), win::FileTime::default(), win::FileTime::default());
        if win::GetProcessTimes(win::GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) != 0 {
            let us = |t: &win::FileTime| ((((t.hi as u64) << 32) | t.lo as u64) / 10) as f64;
            return (us(&u), us(&k));
        }
        (0.0, 0.0)
    }
    #[cfg(not(windows))]
    unsafe {
        extern "C" {
            fn getrusage(who: i32, usage: *mut [i64; 18]) -> i32;
        }
        let mut r = [0i64; 18];
        if getrusage(0, &mut r) == 0 {
            let us = |s: i64, u: i64| s as f64 * 1e6 + (u & 0xffff_ffff) as f64;
            return (us(r[0], r[1]), us(r[2], r[3]));
        }
        (0.0, 0.0)
    }
}

fn proc_cpu(_: &[Data]) -> OpResult {
    let (user, system) = cpu_times();
    Ok(Data::List(vec![Data::Num(user), Data::Num(system)]))
}

fn mem_totals() -> (f64, f64) {
    #[cfg(windows)]
    unsafe {
        let mut s: win::MemStatus = std::mem::zeroed();
        s.length = std::mem::size_of::<win::MemStatus>() as u32;
        if win::GlobalMemoryStatusEx(&mut s) != 0 {
            return (s.total_phys as f64, s.avail_phys as f64);
        }
        (0.0, 0.0)
    }
    #[cfg(not(windows))]
    {
        let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let find = |k: &str| text.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<f64>().ok()).map(|v| v * 1024.0).unwrap_or(0.0);
        (find("MemTotal:"), find("MemAvailable:"))
    }
}

fn rss() -> f64 {
    #[cfg(windows)]
    unsafe {
        let mut m: win::ProcMem = std::mem::zeroed();
        m.cb = std::mem::size_of::<win::ProcMem>() as u32;
        if win::K32GetProcessMemoryInfo(win::GetCurrentProcess(), &mut m, m.cb) != 0 {
            return m.working as f64;
        }
        0.0
    }
    #[cfg(not(windows))]
    {
        let text = fs::read_to_string("/proc/self/statm").unwrap_or_default();
        text.split_whitespace().nth(1).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) * 4096.0
    }
}

fn proc_memory(_: &[Data]) -> OpResult {
    let (used, total, external) = crate::gc::collect::heap_stats();
    Ok(Data::List(vec![Data::Num(rss()), Data::Num(used as f64), Data::Num(total as f64), Data::Num(external as f64)]))
}

fn os_info(_: &[Data]) -> OpResult {
    let (total, free) = mem_totals();
    let host = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).or_else(|_| fs::read_to_string("/etc/hostname").map(|s| s.trim().to_string())).unwrap_or_else(|_| "localhost".to_string());
    let home = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_default();
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    #[cfg(windows)]
    let uptime = unsafe { win::GetTickCount64() as f64 / 1000.0 };
    #[cfg(not(windows))]
    let uptime = fs::read_to_string("/proc/uptime").ok().and_then(|s| s.split_whitespace().next().and_then(|v| v.parse::<f64>().ok())).unwrap_or(0.0);
    let tmp = std::env::temp_dir().to_string_lossy().trim_end_matches(['\\', '/']).to_string();
    Ok(Data::Str(
        serde_json::json!({
            "platform": if cfg!(windows) { "win32" } else if cfg!(target_os = "macos") { "darwin" } else { "linux" },
            "arch": match std::env::consts::ARCH { "x86_64" => "x64", "aarch64" => "arm64", "x86" => "ia32", a => a },
            "hostname": host, "homedir": home, "username": user, "tmpdir": tmp, "cpus": cpus,
            "totalmem": total, "freemem": free, "uptime": uptime,
        })
        .to_string(),
    ))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn crypto_hash(a: &[Data]) -> OpResult {
    use sha2::Digest;
    let alg = arg(a, 0).str()?.to_lowercase().replace('-', "");
    let data = arg(a, 1).bytes()?;
    let out = match alg.as_str() {
        "md5" => md5::Md5::digest(&data).to_vec(),
        "sha1" => sha1::Sha1::digest(&data).to_vec(),
        "sha224" => sha2::Sha224::digest(&data).to_vec(),
        "sha256" => sha2::Sha256::digest(&data).to_vec(),
        "sha384" => sha2::Sha384::digest(&data).to_vec(),
        "sha512" => sha2::Sha512::digest(&data).to_vec(),
        other => return Err(Fault::new("ERR_CRYPTO_INVALID_DIGEST", format!("Digest method not supported: {other}"))),
    };
    Ok(Data::Bytes(out))
}

fn crypto_hmac(a: &[Data]) -> OpResult {
    use hmac::{Hmac, Mac};
    let alg = arg(a, 0).str()?.to_lowercase().replace('-', "");
    let key = arg(a, 1).bytes()?;
    let data = arg(a, 2).bytes()?;
    macro_rules! mac {
        ($h:ty) => {{
            let mut m = <Hmac<$h> as Mac>::new_from_slice(&key).map_err(|e| Fault::new("ERR_CRYPTO_INVALID_KEYLEN", e.to_string()))?;
            m.update(&data);
            m.finalize().into_bytes().to_vec()
        }};
    }
    let out = match alg.as_str() {
        "md5" => mac!(md5::Md5),
        "sha1" => mac!(sha1::Sha1),
        "sha256" => mac!(sha2::Sha256),
        "sha384" => mac!(sha2::Sha384),
        "sha512" => mac!(sha2::Sha512),
        other => return Err(Fault::new("ERR_CRYPTO_INVALID_DIGEST", format!("Invalid digest: {other}"))),
    };
    Ok(Data::Bytes(out))
}

fn crypto_random(a: &[Data]) -> OpResult {
    let n = arg(a, 0).num()? as usize;
    let mut b = vec![0u8; n];
    getrandom::fill(&mut b).map_err(|e| Fault::new("ERR_CRYPTO", e.to_string()))?;
    Ok(Data::Bytes(b))
}

fn text_hex(a: &[Data]) -> OpResult {
    Ok(Data::Str(hex(&arg(a, 0).bytes()?)))
}

fn text_utf8_encode(a: &[Data]) -> OpResult {
    Ok(Data::Bytes(arg(a, 0).str()?.as_bytes().to_vec()))
}

fn text_utf8_decode(a: &[Data]) -> OpResult {
    let b = arg(a, 0).bytes()?;
    let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).filter(|_| !arg(a, 1).bool()).unwrap_or(&b);
    Ok(Data::Str(String::from_utf8_lossy(b).to_string()))
}

fn child_spawn_sync(a: &[Data]) -> OpResult {
    use std::process::{Command, Stdio};
    let cmd = arg(a, 0).str()?;
    let args: Vec<String> = arg(a, 1).list()?.iter().filter_map(|d| d.str().ok().map(str::to_string)).collect();
    let opts: serde_json::Value = match arg(a, 2) {
        Data::Str(s) => serde_json::from_str(s).unwrap_or_default(),
        _ => serde_json::Value::Null,
    };
    let input = match arg(a, 3) {
        Data::Undef => None,
        d => Some(d.bytes()?),
    };
    let mut c = Command::new(cmd);
    c.args(&args);
    if let Some(cwd) = opts.get("cwd").and_then(|v| v.as_str()) {
        c.current_dir(cwd);
    }
    if let Some(env) = opts.get("env").and_then(|v| v.as_object()) {
        c.env_clear();
        for (k, v) in env {
            if let Some(s) = v.as_str() {
                c.env(k, s);
            }
        }
    }
    let inherit = |k: &str| opts.get(k).and_then(|v| v.as_str()) == Some("inherit");
    c.stdin(if input.is_some() { Stdio::piped() } else if inherit("stdin") { Stdio::inherit() } else { Stdio::null() });
    c.stdout(if inherit("stdout") { Stdio::inherit() } else { Stdio::piped() });
    c.stderr(if inherit("stderr") { Stdio::inherit() } else { Stdio::piped() });
    let mut child = match c.spawn() {
        Ok(c) => c,
        Err(e) => {
            let f = io_fault(&e, "spawnSync", Some(cmd));
            return Ok(Data::List(vec![Data::Undef, Data::Undef, Data::Undef, Data::Str(f.code), Data::Str(f.message)]));
        }
    };
    if let (Some(data), Some(mut stdin)) = (input, child.stdin.take()) {
        std::thread::spawn(move || {
            let _ = stdin.write_all(&data);
        });
    }
    let out = child.wait_with_output().map_err(|e| io_fault(&e, "spawnSync", Some(cmd)))?;
    Ok(Data::List(vec![
        match out.status.code() {
            Some(c) => Data::Num(c as f64),
            None => Data::Undef,
        },
        Data::Bytes(out.stdout),
        Data::Bytes(out.stderr),
        Data::Undef,
        Data::Undef,
    ]))
}

fn sleep_ms(a: &[Data]) -> OpResult {
    let n = arg(a, 0).num()?.max(0.0);
    std::thread::sleep(std::time::Duration::from_secs_f64(n / 1000.0));
    Ok(Data::Undef)
}

pub fn lookup(name: &str) -> Option<OpFn> {
    match crate::strip::getter("op", name) {
        Some(a) => Some(unsafe { std::mem::transmute::<usize, OpFn>(a) }),
        None => crate::features::op(name),
    }
}

#[allow(dead_code)]
fn gates() {
    gate_op!("op__fs_readFile", fs_read_file as OpFn);
    gate_op!("op__fs_writeFile", fs_write_file as OpFn);
    gate_op!("op__fs_stat", fs_stat as OpFn);
    gate_op!("op__fs_readdir", fs_readdir as OpFn);
    gate_op!("op__fs_mkdir", fs_mkdir as OpFn);
    gate_op!("op__fs_rm", fs_rm as OpFn);
    gate_op!("op__fs_rename", fs_rename as OpFn);
    gate_op!("op__fs_copyFile", fs_copy_file as OpFn);
    gate_op!("op__fs_exists", fs_exists as OpFn);
    gate_op!("op__fs_realpath", fs_realpath as OpFn);
    gate_op!("op__fs_readlink", fs_readlink as OpFn);
    gate_op!("op__fs_symlink", fs_symlink as OpFn);
    gate_op!("op__fs_chmod", fs_chmod as OpFn);
    gate_op!("op__fs_truncate", fs_truncate as OpFn);
    gate_op!("op__fs_utimes", fs_utimes as OpFn);
    gate_op!("op__fs_mkdtemp", fs_mkdtemp as OpFn);
    gate_op!("op__fs_open", fs_open as OpFn);
    gate_op!("op__fs_close", fs_close as OpFn);
    gate_op!("op__fs_read", fs_read as OpFn);
    gate_op!("op__fs_write", fs_write as OpFn);
    gate_op!("op__fs_fstat", fs_fstat as OpFn);
    gate_op!("op__fs_fsync", fs_fsync as OpFn);
    gate_op!("op__fs_ftruncate", fs_ftruncate as OpFn);
    gate_op!("op__io_stdout", io_stdout as OpFn);
    gate_op!("op__io_stderr", io_stderr as OpFn);
    gate_op!("op__io_flush", io_flush as OpFn);
    gate_op!("op__io_stdin", io_stdin as OpFn);
    gate_op!("op__io_isatty", io_isatty as OpFn);
    gate_op!("op__proc_argv", proc_argv as OpFn);
    gate_op!("op__proc_env", proc_env as OpFn);
    gate_op!("op__proc_setenv", proc_setenv as OpFn);
    gate_op!("op__proc_cwd", proc_cwd as OpFn);
    gate_op!("op__proc_chdir", proc_chdir as OpFn);
    gate_op!("op__proc_exit", proc_exit as OpFn);
    gate_op!("op__proc_hrtime", proc_hrtime as OpFn);
    gate_op!("op__proc_uptime", proc_uptime as OpFn);
    gate_op!("op__proc_cpu", proc_cpu as OpFn);
    gate_op!("op__proc_pid", proc_pid as OpFn);
    gate_op!("op__proc_execPath", proc_exec_path as OpFn);
    gate_op!("op__proc_memory", proc_memory as OpFn);
    gate_op!("op__time_now", time_now as OpFn);
    gate_op!("op__os_info", os_info as OpFn);
    gate_op!("op__crypto_hash", crypto_hash as OpFn);
    gate_op!("op__crypto_hmac", crypto_hmac as OpFn);
    gate_op!("op__crypto_random", crypto_random as OpFn);
    gate_op!("op__text_hex", text_hex as OpFn);
    gate_op!("op__text_latin1", super::bytes::latin1 as OpFn);
    gate_op!("op__buf_indexOf", super::bytes::index_of as OpFn);
    gate_op!("op__text_utf8encode", text_utf8_encode as OpFn);
    gate_op!("op__text_utf8decode", text_utf8_decode as OpFn);
    gate_op!("op__child_spawnSync", child_spawn_sync as OpFn);
    gate_op!("op__sleep", sleep_ms as OpFn);
    gate_op!("op__child_spawn", super::child::spawn as OpFn);
    gate_op!("op__child_read", super::child::read as OpFn);
    gate_op!("op__child_write", super::child::write as OpFn);
    gate_op!("op__child_closeStdin", super::child::close_stdin as OpFn);
    gate_op!("op__child_wait", super::child::wait as OpFn);
    gate_op!("op__child_kill", super::child::kill as OpFn);
    gate_op!("op__net_lookup", super::net::lookup as OpFn);
    gate_op!("op__net_connect", super::net::connect as OpFn);
    gate_op!("op__net_listen", super::net::listen as OpFn);
    gate_op!("op__net_accept", super::net::accept as OpFn);
    gate_op!("op__net_read", super::net::read as OpFn);
    gate_op!("op__net_tryAccept", super::net::try_accept as OpFn);
    gate_op!("op__net_write", super::net::write as OpFn);
    gate_op!("op__net_shutdown", super::net::shutdown as OpFn);
    gate_op!("op__net_close", super::net::close as OpFn);
    gate_op!("op__net_setNoDelay", super::net::set_nodelay as OpFn);
    gate_op!("op__net_setKeepAlive", super::net::set_keepalive as OpFn);
    gate_op!("op__net_udpBind", super::net::udp_bind as OpFn);
    gate_op!("op__net_udpSend", super::net::udp_send as OpFn);
    gate_op!("op__net_udpRecv", super::net::udp_recv as OpFn);
    gate_op!("op__net_udpClose", super::net::udp_close as OpFn);
}

#[cfg(feature = "compress")]
fn zlib_fault(e: std::io::Error) -> Fault {
    Fault { kind: 0, code: "Z_DATA_ERROR".into(), message: e.to_string(), syscall: String::new(), path: None, errno: -3 }
}

#[cfg(feature = "compress")]
pub fn zlib_run(a: &[Data]) -> OpResult {
    use flate2::read::{DeflateDecoder, GzDecoder, MultiGzDecoder, ZlibDecoder};
    use flate2::write::{DeflateEncoder, GzEncoder, ZlibEncoder};
    use flate2::Compression;
    let mode = arg(a, 0).str()?;
    let data = arg(a, 1).bytes()?;
    let level = match arg(a, 2) {
        Data::Num(n) if *n >= 0.0 => (*n as u32).min(9),
        _ => 6,
    };
    let c = Compression::new(level);
    let mut out = Vec::new();
    match mode {
        "deflate" => {
            let mut e = ZlibEncoder::new(&mut out, c);
            e.write_all(&data).map_err(zlib_fault)?;
            e.finish().map_err(zlib_fault)?;
        }
        "deflateRaw" => {
            let mut e = DeflateEncoder::new(&mut out, c);
            e.write_all(&data).map_err(zlib_fault)?;
            e.finish().map_err(zlib_fault)?;
        }
        "gzip" => {
            let mut e = GzEncoder::new(&mut out, c);
            e.write_all(&data).map_err(zlib_fault)?;
            e.finish().map_err(zlib_fault)?;
        }
        "inflate" => {
            ZlibDecoder::new(&data[..]).read_to_end(&mut out).map_err(zlib_fault)?;
        }
        "inflateRaw" => {
            DeflateDecoder::new(&data[..]).read_to_end(&mut out).map_err(zlib_fault)?;
        }
        "gunzip" => {
            MultiGzDecoder::new(&data[..]).read_to_end(&mut out).map_err(zlib_fault)?;
        }
        "unzip" => {
            if data.starts_with(&[0x1f, 0x8b]) {
                GzDecoder::new(&data[..]).read_to_end(&mut out).map_err(zlib_fault)?;
            } else {
                ZlibDecoder::new(&data[..]).read_to_end(&mut out).map_err(zlib_fault)?;
            }
        }
        "brotliCompress" => {
            let params = brotli::enc::BrotliEncoderParams { quality: (level as i32).clamp(0, 11), ..Default::default() };
            let mut r = &data[..];
            brotli::BrotliCompress(&mut r, &mut out, &params).map_err(zlib_fault)?;
        }
        "brotliDecompress" => {
            let mut r = &data[..];
            brotli::BrotliDecompress(&mut r, &mut out).map_err(zlib_fault)?;
        }
        other => return Err(Fault::type_error(format!("unknown zlib mode {other}"))),
    }
    Ok(Data::Bytes(out))
}

#[cfg(feature = "compress")]
pub fn zlib_crc32(a: &[Data]) -> OpResult {
    let data = arg(a, 0).bytes()?;
    let init = match arg(a, 1) {
        Data::Num(n) => *n as u32,
        _ => 0,
    };
    let mut h = flate2::Crc::new();
    h.update(&data);
    let _ = init;
    Ok(Data::Num(h.sum() as f64))
}

#[cfg(feature = "password")]
pub fn password_hash(a: &[Data]) -> OpResult {
    use argon2::password_hash::{PasswordHasher, SaltString};
    let alg = arg(a, 0).str()?;
    let pw = arg(a, 1).bytes()?;
    let p1 = match arg(a, 2) {
        Data::Num(n) => *n as u32,
        _ => 0,
    };
    let p2 = match arg(a, 3) {
        Data::Num(n) => *n as u32,
        _ => 0,
    };
    if alg == "bcrypt" {
        let cost = if p1 == 0 { 10 } else { p1 };
        let h = bcrypt::hash_with_result(&pw, cost).map_err(|e| Fault::new("ERR_PASSWORD", e.to_string()))?;
        return Ok(Data::Str(h.format_for_version(bcrypt::Version::TwoB)));
    }
    let algorithm = match alg {
        "argon2i" => argon2::Algorithm::Argon2i,
        "argon2d" => argon2::Algorithm::Argon2d,
        _ => argon2::Algorithm::Argon2id,
    };
    let mem = if p1 == 0 { 65536 } else { p1 };
    let time = if p2 == 0 { 2 } else { p2 };
    let params = argon2::Params::new(mem, time, 1, None).map_err(|e| Fault::new("ERR_PASSWORD", e.to_string()))?;
    let ctx = argon2::Argon2::new(algorithm, argon2::Version::V0x13, params);
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|e| Fault::new("ERR_PASSWORD", e.to_string()))?;
    let salt = SaltString::encode_b64(&salt).map_err(|e| Fault::new("ERR_PASSWORD", e.to_string()))?;
    let h = ctx.hash_password(&pw, &salt).map_err(|e| Fault::new("ERR_PASSWORD", e.to_string()))?;
    Ok(Data::Str(h.to_string()))
}

#[cfg(feature = "password")]
pub fn password_verify(a: &[Data]) -> OpResult {
    use argon2::password_hash::{PasswordHash, PasswordVerifier};
    let pw = arg(a, 0).bytes()?;
    let hash = arg(a, 1).str()?;
    if hash.starts_with("$2") {
        return Ok(Data::Bool(bcrypt::verify(&pw, hash).unwrap_or(false)));
    }
    let Ok(parsed) = PasswordHash::new(hash) else {
        return Err(Fault::new("ERR_PASSWORD", "invalid password hash"));
    };
    Ok(Data::Bool(argon2::Argon2::default().verify_password(&pw, &parsed).is_ok()))
}

fn disabled(what: &str) -> Fault {
    Fault::new("ERR_FEATURE_DISABLED", format!("{what} support is not linked into this build"))
}

#[cfg(not(feature = "compress"))]
pub fn zlib_run(_: &[Data]) -> OpResult {
    Err(disabled("zlib"))
}

#[cfg(not(feature = "compress"))]
pub fn zlib_crc32(_: &[Data]) -> OpResult {
    Err(disabled("zlib"))
}

#[cfg(not(feature = "password"))]
pub fn password_hash(_: &[Data]) -> OpResult {
    Err(disabled("password hashing"))
}

#[cfg(not(feature = "password"))]
pub fn password_verify(_: &[Data]) -> OpResult {
    Err(disabled("password hashing"))
}

#[cfg(not(feature = "sqlite"))]
pub fn sqlite_unavailable(_: &[Data]) -> OpResult {
    Err(disabled("SQLite"))
}

#[cfg(not(feature = "bundler"))]
pub fn bundler_unavailable(_: &[Data]) -> OpResult {
    Err(disabled("bundler and transpiler"))
}

#[cfg(not(feature = "pubcrypto"))]
pub fn pubcrypto_unavailable(_: &[Data]) -> OpResult {
    Err(disabled("cipher and public-key crypto"))
}
