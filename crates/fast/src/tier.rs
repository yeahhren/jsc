use crate::{emit, SiteAddrs, Sites};
use anyhow::{anyhow, Result};
use cranelift_codegen::isa::{CallConv, OwnedTargetIsa, TargetFrontendConfig};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::Context;
use cranelift_frontend::FunctionBuilderContext;
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{default_libcall_names, FuncId, Linkage, Module};
use jsc_engine::bytecode::FuncCode;
use jsc_engine::fast::{CallCache, FastFn};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

struct Row {
    calls: usize,
    globals: usize,
    props: usize,
}

struct Pending {
    codes: Vec<Rc<FuncCode>>,
    rows: Vec<Row>,
    targets: Vec<Vec<usize>>,
}

struct Manager {
    module: JITModule,
    helpers: HashMap<&'static str, FuncId>,
    cc: CallConv,
    frontend: TargetFrontendConfig,
    ctx: Context,
    fbc: FunctionBuilderContext,
    counter: usize,
    index: HashMap<usize, usize>,
    pending: Pending,
    _isa: OwnedTargetIsa,
}

thread_local! {
    static STATE: RefCell<Option<Pending>> = const { RefCell::new(None) };
    static MANAGER: RefCell<Option<Manager>> = const { RefCell::new(None) };
}

fn make_isa() -> Result<OwnedTargetIsa> {
    let mut flags = settings::builder();
    flags.set("opt_level", "speed")?;
    flags.set("is_pic", "false")?;
    flags.set("enable_verifier", "false")?;
    flags.set("preserve_frame_pointers", "false")?;
    flags.set("regalloc_algorithm", "backtracking")?;
    let flags = settings::Flags::new(flags);
    let b = cranelift_native::builder().map_err(|e| anyhow!("host not supported: {e}"))?;
    Ok(b.finish(flags)?)
}

impl Manager {
    fn new(pending: Pending) -> Result<Self> {
        let isa = make_isa()?;
        let mut jb = JITBuilder::with_isa(isa.clone(), default_libcall_names());
        for (name, addr) in jsc_engine::aot::helper_symbols() {
            jb.symbol(name, addr as *const u8);
        }
        let mut module = JITModule::new(jb);
        let cc = isa.default_call_conv();
        let frontend = isa.frontend_config();
        let helpers = crate::declare_helpers(&mut module, cc)?;
        let mut index = HashMap::new();
        for (i, c) in pending.codes.iter().enumerate() {
            index.insert(&**c as *const FuncCode as usize, i);
        }
        let ctx = module.make_context();
        Ok(Manager { module, helpers, cc, frontend, ctx, fbc: FunctionBuilderContext::new(), counter: 0, index, pending, _isa: isa })
    }

    fn addrs(&self, i: usize) -> SiteAddrs {
        let code = &self.pending.codes[i];
        let row = &self.pending.rows[i];
        let (c, g, p) = crate::site_counts(code);
        let list = |base: usize, n: usize, stride: usize| -> Vec<usize> { if base == 0 { Vec::new() } else { (0..n).map(|k| base + k * stride).collect() } };
        SiteAddrs {
            calls: list(row.calls, c, crate::CALL_STRIDE),
            globals: list(row.globals, g, crate::GLOBAL_STRIDE),
            props: list(row.props, p, crate::PROP_STRIDE),
            codes: self.pending.targets[i].iter().map(|t| &*self.pending.codes[*t] as *const FuncCode as usize).collect(),
        }
    }

    fn all_call_caches(&self) -> Vec<*mut CallCache> {
        let mut v = Vec::new();
        for i in 0..self.pending.codes.len() {
            let row = &self.pending.rows[i];
            if row.calls == 0 {
                continue;
            }
            let (c, _, _) = crate::site_counts(&self.pending.codes[i]);
            for k in 0..c {
                v.push((row.calls + k * crate::CALL_STRIDE) as *mut CallCache);
            }
        }
        v
    }

    fn compile(&mut self, code: *const FuncCode, osr: Option<usize>) -> Result<usize> {
        let i = *self.index.get(&(code as usize)).ok_or_else(|| anyhow!("unknown function"))?;
        let fc = self.pending.codes[i].clone();
        let sites = self.addrs(i);
        self.counter += 1;
        let (sig, mode) = match osr {
            Some(pc) => (emit::osr_sig(self.cc), crate::Mode::Osr { pc }),
            None => (emit::fast_sig(self.cc), crate::Mode::Fast),
        };
        let id = self.module.declare_function(&format!("jsc_t2_{}", self.counter), Linkage::Local, &sig)?;
        let wrapped = Sites::Addrs(&sites);
        let ok = crate::define(&mut self.module, &mut self.ctx, &mut self.fbc, id, &self.helpers, &fc, self.cc, self.frontend, Some(&wrapped), &[], mode)?;
        if !ok {
            return Err(anyhow!("not definable"));
        }
        self.module.finalize_definitions()?;
        Ok(self.module.get_finalized_function(id) as usize)
    }
}

fn hook(code: *const FuncCode, pc: i32, normal: bool) {
    let verbose = std::env::var_os("JSC_TIER_LOG").is_some();
    MANAGER.with(|m| {
        let mut slot = m.borrow_mut();
        if slot.is_none() {
            let Some(p) = STATE.with(|s| s.borrow_mut().take()) else {
                jsc_engine::tier::mark_failed(code);
                return;
            };
            match Manager::new(p) {
                Ok(mgr) => *slot = Some(mgr),
                Err(e) => {
                    if verbose {
                        eprintln!("tier: init failed: {e}");
                    }
                    jsc_engine::tier::mark_failed(code);
                    return;
                }
            }
        }
        let mgr = slot.as_mut().unwrap();
        let name = unsafe { (*code).name.to_string() };
        if normal {
            let t0 = std::time::Instant::now();
            match mgr.compile(code, None) {
                Ok(f) => {
                    let calls = mgr.all_call_caches();
                    unsafe { jsc_engine::tier::install(code, std::mem::transmute::<usize, FastFn>(f), &calls) };
                    if verbose {
                        eprintln!("tier: compiled {name} in {:?}", t0.elapsed());
                    }
                }
                Err(e) => {
                    if verbose {
                        eprintln!("tier: compile of {name} failed: {e}");
                    }
                    jsc_engine::tier::mark_failed(code);
                    return;
                }
            }
        }
        if pc >= 0 {
            let t0 = std::time::Instant::now();
            match mgr.compile(code, Some(pc as usize)) {
                Ok(f) => {
                    unsafe { jsc_engine::tier::install_osr(code, f, pc as u32) };
                    if verbose {
                        eprintln!("tier: osr unit for {name} at {pc} in {:?}", t0.elapsed());
                    }
                }
                Err(e) => {
                    if verbose {
                        eprintln!("tier: osr compile of {name} failed: {e}");
                    }
                }
            }
        }
    });
}

pub unsafe fn init(root: &Rc<FuncCode>, site_table: *const usize, targets: &[u8]) {
    let codes = jsc_engine::aot::flatten(root);
    let n = codes.len();
    let table = std::slice::from_raw_parts(site_table, n * 4);
    let rows: Vec<Row> = (0..n).map(|i| Row { calls: table[i * 4], globals: table[i * 4 + 1], props: table[i * 4 + 2] }).collect();
    let hots: Vec<usize> = (0..n).map(|i| table[i * 4 + 3]).collect();
    let mut tg: Vec<Vec<usize>> = Vec::with_capacity(n);
    let mut at = 0usize;
    let rd = |at: usize| u32::from_le_bytes([targets[at], targets[at + 1], targets[at + 2], targets[at + 3]]) as usize;
    for _ in 0..n {
        let k = rd(at);
        at += 4;
        let mut v = Vec::with_capacity(k);
        for _ in 0..k {
            v.push(rd(at));
            at += 4;
        }
        tg.push(v);
    }
    jsc_engine::tier::set_hook(hook);
    jsc_engine::tier::attach_hot(root, &hots);
    STATE.with(|s| *s.borrow_mut() = Some(Pending { codes, rows, targets: tg }));
}
