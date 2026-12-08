use super::ops::io_fault;
use super::{Data, Fault, OpResult};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

struct Proc {
    child: Mutex<Child>,
    stdin: Mutex<Option<ChildStdin>>,
    stdout: Mutex<Option<ChildStdout>>,
    stderr: Mutex<Option<ChildStderr>>,
    pid: u32,
}

static PROCS: Mutex<Option<HashMap<u32, Arc<Proc>>>> = Mutex::new(None);
static NEXT: AtomicU32 = AtomicU32::new(1);

fn table<R>(f: impl FnOnce(&mut HashMap<u32, Arc<Proc>>) -> R) -> R {
    let mut g = PROCS.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(HashMap::new))
}

fn arg(a: &[Data], i: usize) -> &Data {
    a.get(i).unwrap_or(&Data::Undef)
}

fn proc(a: &[Data], what: &str) -> Result<Arc<Proc>, Fault> {
    let id = arg(a, 0).num()? as u32;
    table(|t| t.get(&id).cloned()).ok_or_else(|| Fault::new("ESRCH", format!("no such process ({what})")))
}

pub fn spawn(a: &[Data]) -> OpResult {
    let cmd = arg(a, 0).str()?;
    let args: Vec<String> = arg(a, 1).list()?.iter().filter_map(|d| d.str().ok().map(str::to_string)).collect();
    let opts: serde_json::Value = match arg(a, 2) {
        Data::Str(s) => serde_json::from_str(s).unwrap_or_default(),
        _ => serde_json::Value::Null,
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
    let mode = |k: &str| opts.get(k).and_then(|v| v.as_str()).unwrap_or("pipe").to_string();
    let io = |m: &str, input: bool| match m {
        "inherit" => Stdio::inherit(),
        "ignore" | "null" => Stdio::null(),
        _ => {
            let _ = input;
            Stdio::piped()
        }
    };
    c.stdin(io(&mode("stdin"), true));
    c.stdout(io(&mode("stdout"), false));
    c.stderr(io(&mode("stderr"), false));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if opts.get("windowsHide").and_then(|v| v.as_bool()).unwrap_or(false) {
            c.creation_flags(0x0800_0000);
        }
    }
    let mut child = match c.spawn() {
        Ok(c) => c,
        Err(e) => {
            let f = io_fault(&e, "spawn", Some(cmd));
            return Ok(Data::List(vec![Data::Undef, Data::Str(f.code), Data::Str(f.message)]));
        }
    };
    let pid = child.id();
    let p = Proc {
        stdin: Mutex::new(child.stdin.take()),
        stdout: Mutex::new(child.stdout.take()),
        stderr: Mutex::new(child.stderr.take()),
        child: Mutex::new(child),
        pid,
    };
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    table(|t| t.insert(id, Arc::new(p)));
    Ok(Data::List(vec![Data::Num(id as f64), Data::Num(pid as f64)]))
}

pub fn read(a: &[Data]) -> OpResult {
    let p = proc(a, "read")?;
    let which = arg(a, 1).str()?.to_string();
    let max = match arg(a, 2) {
        Data::Num(n) => (*n as usize).clamp(1, 1 << 20),
        _ => 65536,
    };
    let mut buf = vec![0u8; max];
    let n = if which == "stdout" {
        let mut g = p.stdout.lock().unwrap_or_else(|e| e.into_inner());
        match g.as_mut() {
            Some(s) => s.read(&mut buf).map_err(|e| io_fault(&e, "read", None))?,
            None => 0,
        }
    } else {
        let mut g = p.stderr.lock().unwrap_or_else(|e| e.into_inner());
        match g.as_mut() {
            Some(s) => s.read(&mut buf).map_err(|e| io_fault(&e, "read", None))?,
            None => 0,
        }
    };
    buf.truncate(n);
    Ok(Data::Bytes(buf))
}

pub fn write(a: &[Data]) -> OpResult {
    let p = proc(a, "write")?;
    let data = arg(a, 1).bytes()?;
    let mut g = p.stdin.lock().unwrap_or_else(|e| e.into_inner());
    match g.as_mut() {
        Some(s) => {
            s.write_all(&data).map_err(|e| io_fault(&e, "write", None))?;
            let _ = s.flush();
            Ok(Data::Num(data.len() as f64))
        }
        None => Err(Fault::new("EPIPE", "write after end")),
    }
}

pub fn close_stdin(a: &[Data]) -> OpResult {
    let p = proc(a, "stdin")?;
    p.stdin.lock().unwrap_or_else(|e| e.into_inner()).take();
    Ok(Data::Undef)
}

pub fn wait(a: &[Data]) -> OpResult {
    let p = proc(a, "wait")?;
    let status = loop {
        let r = p.child.lock().unwrap_or_else(|e| e.into_inner()).try_wait();
        match r {
            Ok(Some(s)) => break s,
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(2)),
            Err(e) => return Err(io_fault(&e, "wait", None)),
        }
    };
    let id = arg(a, 0).num()? as u32;
    table(|t| t.remove(&id));
    Ok(Data::List(vec![
        match status.code() {
            Some(c) => Data::Num(c as f64),
            None => Data::Undef,
        },
        Data::Undef,
    ]))
}

pub fn kill(a: &[Data]) -> OpResult {
    let p = proc(a, "kill")?;
    let _ = p.child.lock().unwrap_or_else(|e| e.into_inner()).kill();
    Ok(Data::Bool(true))
}

pub fn pid(a: &[Data]) -> OpResult {
    let p = proc(a, "pid")?;
    Ok(Data::Num(p.pid as f64))
}
