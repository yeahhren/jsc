use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Runtime {
    Typed,
    Dynamic,
}

impl Runtime {
    fn lib_name(self) -> &'static str {
        match (self, cfg!(windows)) {
            (Runtime::Typed, true) => "overture_rt.lib",
            (Runtime::Typed, false) => "liboverture_rt.a",
            (Runtime::Dynamic, true) => "overture_dynrt.lib",
            (Runtime::Dynamic, false) => "liboverture_dynrt.a",
        }
    }

    fn configured(self) -> Option<&'static String> {
        let o = overture_base::options();
        match self {
            Runtime::Typed => o.build_rt_lib.as_ref(),
            Runtime::Dynamic => o.build_dynrt_lib.as_ref(),
        }
    }
}

pub fn module_available(module: &str) -> bool {
    match find_lib(Runtime::Dynamic) {
        Ok(p) => archive_has(&p, &format!("ov_feature_{module}")),
        Err(_) => true,
    }
}

fn archive_has(path: &Path, symbol: &str) -> bool {
    match std::fs::read(path) {
        Ok(bytes) => bytes.windows(symbol.len()).any(|w| w == symbol.as_bytes()),
        Err(_) => true,
    }
}

fn skia_libs(rt: &Path) -> Result<Vec<PathBuf>> {
    let (a, b) = if cfg!(windows) { ("skia.lib", "skia-bindings.lib") } else { ("libskia.a", "libskia-bindings.a") };
    let dir = rt.parent().ok_or_else(|| anyhow!("runtime library has no directory"))?;
    let mut roots = vec![dir.to_path_buf()];
    if let Ok(rd) = std::fs::read_dir(dir.join("build")) {
        let mut found: Vec<(std::time::SystemTime, PathBuf)> = rd
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("skia-bindings-"))
            .map(|e| e.path().join("out").join("skia"))
            .filter(|p| p.join(a).is_file() && p.join(b).is_file())
            .map(|p| (std::fs::metadata(p.join(a)).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), p))
            .collect();
        found.sort_by(|x, y| y.0.cmp(&x.0));
        roots.extend(found.into_iter().map(|(_, p)| p));
    }
    for r in roots {
        if r.join(a).is_file() && r.join(b).is_file() {
            return Ok(vec![r.join(b), r.join(a)]);
        }
    }
    bail!("the UI module needs {a} and {b} next to the runtime library {}", rt.display())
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
    bail!("cannot find the runtime library `{name}` (build it with `cargo build -p overture-rt --release` or set build.rt-lib in overture.toml)")
}

pub fn link_executable(obj: &[u8], out: &Path, target: Option<&str>) -> Result<PathBuf> {
    link_with(obj, out, target, Runtime::Typed, &[])
}

pub fn link_with(obj: &[u8], out: &Path, target: Option<&str>, runtime: Runtime, modules: &[String]) -> Result<PathBuf> {
    link_with_extra(obj, &[], out, target, runtime, modules)
}

pub fn link_with_extra(obj: &[u8], extra: &[Vec<u8>], out: &Path, target: Option<&str>, runtime: Runtime, modules: &[String]) -> Result<PathBuf> {
    if let Some(t) = target {
        if t != target_lexicon::Triple::host().to_string() {
            bail!("cross-linking for `{t}` is not wired up: use `--emit obj` and link with your platform toolchain (Xcode / NDK)");
        }
    }
    let rt = find_lib(runtime)?;
    for m in modules {
        if !archive_has(&rt, &format!("ov_feature_{m}")) {
            bail!("the runtime library {} was built without the `{m}` module, rebuild it with scripts/build-runtimes.sh on a platform that supports it", rt.display());
        }
    }
    let ui = modules.iter().any(|m| m == "ui");
    let obj_path = out.with_extension(if cfg!(windows) { "obj" } else { "o" });
    std::fs::write(&obj_path, obj)?;
    let mut extra_paths = Vec::with_capacity(extra.len());
    for (k, e) in extra.iter().enumerate() {
        let p = out.with_extension(if cfg!(windows) { format!("{k}.obj") } else { format!("{k}.o") });
        std::fs::write(&p, e)?;
        extra_paths.push(p);
    }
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
            .args(if overture_base::options().debug_link { vec!["/DEBUG", "/MAP"] } else { vec![] })
            .arg(&obj_path)
            .args(&extra_paths)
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
                "synchronization.lib",
            ]);
        if ui {
            cmd.args(skia_libs(&rt)?);
            cmd.args(["user32.lib", "gdi32.lib", "shell32.lib", "ole32.lib", "oleaut32.lib", "comdlg32.lib", "imm32.lib", "dwmapi.lib", "uxtheme.lib", "winmm.lib", "opengl32.lib", "shlwapi.lib", "version.lib", "setupapi.lib", "propsys.lib"]);
        }
        let o = cmd.output()?;
        if !o.status.success() {
            bail!("link.exe failed:\n{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        }
    } else {
        let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
        let mut cmd = Command::new(cc);
        cmd.arg(&obj_path).args(&extra_paths).arg(&rt).arg("-o").arg(&exe).args(["-lpthread", "-ldl", "-lm"]);
        cmd.arg(if cfg!(target_os = "macos") { "-Wl,-dead_strip" } else { "-Wl,--gc-sections" });
        if ui {
            cmd.args(skia_libs(&rt)?);
            if cfg!(target_os = "macos") {
                for f in ["Cocoa", "AppKit", "Foundation", "CoreGraphics", "CoreText", "CoreFoundation", "QuartzCore", "Metal", "IOKit", "Carbon", "ApplicationServices", "CoreServices", "Security"] {
                    cmd.args(["-framework", f]);
                }
                cmd.arg("-lobjc");
            } else {
                cmd.args(["-lfontconfig", "-lfreetype", "-lstdc++"]);
            }
        }
        let o = cmd.output()?;
        if !o.status.success() {
            bail!("linker failed:\n{}", String::from_utf8_lossy(&o.stderr));
        }
    }
    if !overture_base::options().debug_link {
        let _ = std::fs::remove_file(&obj_path);
        for p in &extra_paths {
            let _ = std::fs::remove_file(p);
        }
    }
    Ok(exe)
}
