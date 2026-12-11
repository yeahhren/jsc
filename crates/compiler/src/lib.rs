pub mod bc;
pub mod codegen;
pub mod dynbuild;
pub mod strip;
pub use overture_fast as fast;
pub mod jit;
pub mod link;
pub mod lower;
pub mod mir;
pub mod obj;
pub mod opt;
pub mod rtabi;
pub mod types;

use anyhow::{anyhow, Result};
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct CompileOptions {
    pub optimize: bool,
    pub inline: bool,
    pub rc_opts: bool,
    pub target: Option<String>,
    pub native_cpu: bool,
    pub parallel: bool,
    pub verify: bool,
    pub lto: fast::inline::Lto,
    pub modules: Vec<String>,
    pub builtins: Option<Vec<String>>,
    pub removed_builtins: String,
}

impl Default for CompileOptions {
    fn default() -> Self {
        CompileOptions {
            optimize: true,
            inline: true,
            rc_opts: true,
            target: None,
            native_cpu: false,
            parallel: true,
            verify: false,
            lto: fast::inline::Lto::Thin,
            modules: Vec::new(),
            builtins: None,
            removed_builtins: String::new(),
        }
    }
}

#[derive(Default, Debug, Clone)]
pub struct Timings {
    pub parse: Duration,
    pub lower: Duration,
    pub optimize: Duration,
    pub codegen: Duration,
    pub link: Duration,
}

impl Timings {
    pub fn total(&self) -> Duration {
        self.parse + self.lower + self.optimize + self.codegen + self.link
    }
}

pub struct Frontend {
    pub module: mir::Module,
    pub timings: Timings,
}

pub fn frontend(source: &str, filename: &str, opts: &CompileOptions) -> Result<Frontend> {
    use oxc_allocator::Allocator;
    use oxc_parser::Parser;
    use oxc_span::SourceType;

    let mut t = Timings::default();
    let t0 = Instant::now();
    let alloc = Allocator::default();
    let st = SourceType::from_path(Path::new(filename)).unwrap_or_else(|_| SourceType::ts());
    let ret = Parser::new(&alloc, source, st).parse();
    if ret.fatal_error || ret.diagnostics.has_errors() {
        let mut msg = String::new();
        for d in ret.diagnostics.iter() {
            msg.push_str(&format!("{filename}: syntax error: {d}\n"));
        }
        return Err(anyhow!("{}", msg.trim_end()));
    }
    t.parse = t0.elapsed();

    let t1 = Instant::now();
    let lw = lower::Lowerer::new(source);
    let lowerer_src = source;
    let module = match lw.lower_program(&ret.program) {
        Ok(m) => m,
        Err(d) => {
            let (line, col) = line_col(lowerer_src, d.pos);
            return Err(anyhow!("{filename}:{line}:{col}: error: {}", d.msg));
        }
    };
    t.lower = t1.elapsed();

    let t2 = Instant::now();
    let mut module = module;
    let cfg = opt::OptConfig {
        inline: opts.optimize && opts.inline,
        inline_threshold: 60,
        rc_opts: opts.optimize && opts.rc_opts,
    };
    opt::optimize_module(&mut module, &cfg);
    t.optimize = t2.elapsed();
    Ok(Frontend { module, timings: t })
}

fn line_col(src: &str, pos: u32) -> (usize, usize) {
    let pos = (pos as usize).min(src.len());
    let before = &src.as_bytes()[..pos];
    let line = before.iter().filter(|b| **b == b'\n').count() + 1;
    let col = match before.iter().rposition(|b| *b == b'\n') {
        Some(i) => pos - i,
        None => pos + 1,
    };
    (line, col)
}

pub fn compile_object(m: &mir::Module, opts: &CompileOptions) -> Result<Vec<u8>> {
    use std::str::FromStr;
    let triple = match &opts.target {
        Some(t) => target_lexicon::Triple::from_str(t).map_err(|e| anyhow!("bad target triple {t}: {e}"))?,
        None => target_lexicon::Triple::host(),
    };
    let (format, arch) = obj::format_for(&triple)?;
    let mut object = obj::Object::new(arch);
    let env = codegen::env_object(m, &mut object);
    for (fid, c) in codegen::compile_all(&env, None, opts.parallel)? {
        if let codegen::Compiled::Object(code) = c {
            object.add_b3(&env.funcs[fid as usize], code)?;
        }
    }
    object.add_b3("main", codegen::emit_c_main(&env)?)?;
    object.write(format)
}

pub struct BuildReport {
    pub timings: Timings,
    pub object_bytes: usize,
    pub exe: std::path::PathBuf,
}

pub fn build_executable(src: &Path, out: &Path, opts: &CompileOptions) -> Result<BuildReport> {
    let text = std::fs::read_to_string(src).map_err(|e| anyhow!("cannot read {}: {e}", src.display()))?;
    let fe = frontend(&text, &src.to_string_lossy(), opts)?;
    let mut t = fe.timings.clone();
    let t3 = Instant::now();
    let obj = compile_object(&fe.module, opts)?;
    t.codegen = t3.elapsed();
    let t4 = Instant::now();
    let exe = link::link_executable(&obj, out, opts.target.as_deref())?;
    t.link = t4.elapsed();
    Ok(BuildReport { timings: t, object_bytes: obj.len(), exe })
}

pub use overture_bundler as bundler;
