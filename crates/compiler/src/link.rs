use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Runtime {
    Typed,
    Dynamic,
    DynamicIntl,
    Lean,
    LeanIntl,
}

impl Runtime {
    pub fn full(self) -> Runtime {
        match self {
            Runtime::Lean => Runtime::Dynamic,
            Runtime::LeanIntl => Runtime::DynamicIntl,
            r => r,
        }
    }

    fn lib_name(self) -> &'static str {
        match (self, cfg!(windows)) {
            (Runtime::Typed, true) => "overture_rt.lib",
            (Runtime::Typed, false) => "liboverture_rt.a",
            (Runtime::Dynamic, true) => "overture_dynrt.lib",
            (Runtime::Dynamic, false) => "liboverture_dynrt.a",
            (Runtime::DynamicIntl, true) => "overture_dynrt-intl.lib",
            (Runtime::DynamicIntl, false) => "liboverture_dynrt-intl.a",
            (Runtime::Lean, true) => "overture_dynrt-lean.lib",
            (Runtime::Lean, false) => "liboverture_dynrt-lean.a",
            (Runtime::LeanIntl, true) => "overture_dynrt-lean-intl.lib",
            (Runtime::LeanIntl, false) => "liboverture_dynrt-lean-intl.a",
        }
    }

    fn configured(self) -> Option<&'static String> {
        let o = overture_base::options();
        match self {
            Runtime::Typed => o.build_rt_lib.as_ref(),
            Runtime::Dynamic => o.build_dynrt_lib.as_ref(),
            Runtime::DynamicIntl => o.build_dynrt_intl_lib.as_ref(),
            Runtime::Lean | Runtime::LeanIntl => None,
        }
    }
}

pub fn find_runtime_lib() -> Result<PathBuf> {
    find_lib(Runtime::Typed)
}

pub fn find_lib(rt: Runtime) -> Result<PathBuf> {
    if let Some(p) = rt.configured() {
        return Ok(PathBuf::from(p));
    }
    let name = rt.lib_name();
    if let Ok(exe) = std::env::current_exe() {
        let mut dir = exe.parent().map(|p| p.to_path_buf());
        for _ in 0..3 {
            if let Some(d) = &dir {
                let cand = d.join(name);
                if cand.exists() {
                    return Ok(cand);
                }

                let cand = d.join("deps").join(name);
                if cand.exists() {
                    return Ok(cand);
                }
            }
            dir = dir.and_then(|d| d.parent().map(|p| p.to_path_buf()));
        }
    }
    bail!("cannot find the runtime library `{name}`; build it with `cargo build -p overture-rt --release` or set build.rt-lib in overture.toml")
}

pub fn link_executable(obj: &[u8], out: &Path, target: Option<&str>) -> Result<PathBuf> {
    link_with(obj, out, target, Runtime::Typed)
}

pub fn link_with(obj: &[u8], out: &Path, target: Option<&str>, runtime: Runtime) -> Result<PathBuf> {
    if let Some(t) = target {
        if t != target_lexicon::Triple::host().to_string() {
            bail!("cross-linking for `{t}` is not wired up: use `--emit obj` and link with your platform toolchain (Xcode / NDK)");
        }
    }
    let rt = find_lib(runtime).or_else(|e| if runtime.full() as u8 != runtime as u8 { find_lib(runtime.full()) } else { Err(e) })?;
    let obj_path = out.with_extension(if cfg!(windows) { "obj" } else { "o" });
    std::fs::write(&obj_path, obj)?;
    let exe = if cfg!(windows) && out.extension().is_none() { out.with_extension("exe") } else { out.to_path_buf() };

    if cfg!(windows) {
        let triple = if cfg!(target_arch = "aarch64") { "aarch64-pc-windows-msvc" } else { "x86_64-pc-windows-msvc" };
        let linker = cc::windows_registry::find(triple, "link.exe")
            .ok_or_else(|| anyhow!("MSVC link.exe not found (install the Visual Studio C++ build tools)"))?;
        let mut cmd = linker;
        cmd.arg("/nologo")
            .arg(format!("/OUT:{}", exe.display()))
            .arg("/SUBSYSTEM:CONSOLE")
            .arg("/OPT:REF")
            .arg("/OPT:ICF")
            .args(if overture_base::options().debug_link { vec!["/DEBUG"] } else { vec![] })
            .arg(&obj_path)
            .arg(&rt)
            .args([
                "msvcrt.lib",
                "vcruntime.lib",
                "ucrt.lib",
                "kernel32.lib",
                "ntdll.lib",
                "userenv.lib",
                "ws2_32.lib",
                "advapi32.lib",
                "bcrypt.lib",
                "dbghelp.lib",
            ]);
        let o = cmd.output()?;
        if !o.status.success() {
            bail!("link.exe failed:\n{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        }
    } else {
        let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
        let o =
            Command::new(cc).arg(&obj_path).arg(&rt).arg("-o").arg(&exe).args(["-lpthread", "-ldl", "-lm"]).output()?;
        if !o.status.success() {
            bail!("linker failed:\n{}", String::from_utf8_lossy(&o.stderr));
        }
    }
    let _ = std::fs::remove_file(&obj_path);
    Ok(exe)
}
