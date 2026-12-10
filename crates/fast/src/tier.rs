use crate::{emit, Feedback, SiteAddrs, Sites};
use anyhow::{anyhow, Result};
use cranelift_codegen::isa::{CallConv, OwnedTargetIsa, TargetFrontendConfig};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::Context;
use cranelift_frontend::FunctionBuilderContext;
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{default_libcall_names, FuncId, Linkage, Module};
use overture_engine::bytecode::{FuncCode, Op};
use overture_engine::fast::{CallCache, FastFn};
use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{channel, Receiver, Sender};

struct Row {
    calls: usize,
    globals: usize,
    props: usize,
    prof: usize,
}

struct Pending {
    codes: Vec<Rc<FuncCode>>,
    rows: Vec<Row>,
    targets: Vec<Vec<usize>>,
}

struct Attempt {
    fc: usize,
    sites: SiteAddrs,
    osr: Option<(usize, Option<emit::OsrMap>)>,
    outer: Option<Vec<u32>>,
}

struct Job {
    code: usize,
    osr_pc: Option<usize>,
    attempts: Vec<Attempt>,
}

struct Done {
    code: usize,
    osr_pc: Option<usize>,
    result: std::result::Result<usize, String>,
}

struct Main {
    pending: Pending,
    index: HashMap<usize, usize>,
    keep: Vec<Rc<FuncCode>>,
    tx: Option<Sender<Job>>,
    rx: Option<Receiver<Done>>,
}

struct Worker {
    module: JITModule,
    helpers: HashMap<&'static str, FuncId>,
    cc: CallConv,
    frontend: TargetFrontendConfig,
    ctx: Context,
    fbc: FunctionBuilderContext,
    counter: usize,
    _isa: OwnedTargetIsa,
}

thread_local! {
    static MAIN: RefCell<Option<Main>> = const { RefCell::new(None) };
}

fn verbose() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| overture_base::log::enabled(overture_base::log::Level::Debug, "tier"))
}

fn make_isa() -> Result<OwnedTargetIsa> {
    let mut flags = settings::builder();
    let opt = overture_base::options().tier_opt.clone();
    flags.set("opt_level", &opt)?;
    flags.set("is_pic", "false")?;
    flags.set("enable_verifier", "false")?;
    flags.set("preserve_frame_pointers", if overture_base::options().stack_frames { "true" } else { "false" })?;
    let ra = overture_base::options().tier_regalloc.clone();
    flags.set("regalloc_algorithm", &ra)?;
    let flags = settings::Flags::new(flags);
    let b = cranelift_native::builder().map_err(|e| anyhow!("host not supported: {e}"))?;
    Ok(b.finish(flags)?)
}

impl Worker {
    fn new() -> Result<Self> {
        let isa = make_isa()?;
        let mut jb = JITBuilder::with_isa(isa.clone(), default_libcall_names());
        for (name, addr) in overture_engine::aot::helper_symbols() {
            jb.symbol(name, addr as *const u8);
        }
        let mut module = JITModule::new(jb);
        let cc = isa.default_call_conv();
        let frontend = isa.frontend_config();
        let helpers = crate::declare_helpers(&mut module, cc)?;
        let ctx = module.make_context();
        Ok(Worker { module, helpers, cc, frontend, ctx, fbc: FunctionBuilderContext::new(), counter: 0, _isa: isa })
    }

    fn build(&mut self, fc: &FuncCode, sites: &SiteAddrs, mode: crate::Mode, owner: usize, outer: Option<&[u32]>) -> Result<usize> {
        self.counter += 1;
        let osr = matches!(mode, crate::Mode::Osr { .. });
        let sig = match &mode {
            crate::Mode::Osr { .. } => emit::osr_sig(self.cc),
            _ => emit::fast_sig(self.cc),
        };
        let id = self.module.declare_function(&format!("ov_t2_{}", self.counter), Linkage::Local, &sig)?;
        let wrapped = Sites::Addrs(sites);
        let ok = crate::define(&mut self.module, &mut self.ctx, &mut self.fbc, id, &self.helpers, fc, self.cc, self.frontend, Some(&wrapped), &[], mode)?;
        if !ok {
            return Err(anyhow!("not definable"));
        }
        self.module.finalize_definitions()?;
        let start = self.module.get_finalized_function(id) as usize;
        if let Some(mut unit) = crate::pcmap::take(id) {
            if let Some(outer) = outer {
                for r in unit.rows.iter_mut() {
                    r.pc = outer.get(r.pc as usize).copied().unwrap_or(r.pc);
                }
            }
            overture_engine::stackmap::register(start, unit.size, owner as *const FuncCode, osr, overture_engine::stackmap::Table::Owned(unit.rows));
        }
        Ok(start)
    }

    fn attempt(&mut self, a: Attempt, owner: usize) -> Result<usize> {
        let mode = match a.osr {
            Some((pc, map)) => crate::Mode::Osr { pc, map },
            None => crate::Mode::Fast,
        };
        let fc = unsafe { &*(a.fc as *const FuncCode) };
        let r = overture_base::crash::guarded(AssertUnwindSafe(|| self.build(fc, &a.sites, mode, owner, a.outer.as_deref())));
        match r {
            Ok(r) => r,
            Err(_) => {
                self.ctx = self.module.make_context();
                self.fbc = FunctionBuilderContext::new();
                Err(anyhow!("codegen panicked"))
            }
        }
    }

    fn run(&mut self, job: Job) -> std::result::Result<usize, String> {
        let mut last = String::from("no attempt");
        for a in job.attempts {
            match self.attempt(a, job.code) {
                Ok(f) => return Ok(f),
                Err(e) => last = e.to_string(),
            }
        }
        Err(last)
    }
}

fn worker_loop(rx: std::sync::Arc<std::sync::Mutex<Receiver<Job>>>, tx: Sender<Done>) {
    let mut w = Worker::new().ok();
    loop {
        let job = match rx.lock() {
            Ok(g) => match g.recv() {
                Ok(j) => j,
                Err(_) => return,
            },
            Err(_) => return,
        };
        let t0 = std::time::Instant::now();
        let (code, osr_pc) = (job.code, job.osr_pc);
        let result = match &mut w {
            Some(w) => w.run(job),
            None => Err("tier init failed".to_string()),
        };
        if verbose() {
            let name = unsafe { (*(code as *const FuncCode)).name.to_string() };
            match (&result, osr_pc) {
                (Ok(_), Some(pc)) => overture_base::log::debug("tier", format_args!("tier: osr unit for {name} at {pc} in {:?}", t0.elapsed())),
                (Ok(_), None) => overture_base::log::debug("tier", format_args!("tier: compiled {name} in {:?}", t0.elapsed())),
                (Err(e), _) => overture_base::log::debug("tier", format_args!("tier: compile of {name} failed: {e}")),
            }
        }
        if tx.send(Done { code, osr_pc, result }).is_err() {
            return;
        }
        overture_engine::tier::signal_ready();
    }
}

impl Main {
    fn addrs(&self, i: usize) -> SiteAddrs {
        let code = &self.pending.codes[i];
        let row = &self.pending.rows[i];
        let (c, g, p) = crate::site_counts(code);
        let list = |base: usize, n: usize, stride: usize| -> Vec<usize> { if base == 0 { Vec::new() } else { (0..n).map(|k| base + k * stride).collect() } };
        let (calls, globals, props) = (list(row.calls, c, crate::CALL_STRIDE), list(row.globals, g, crate::GLOBAL_STRIDE), list(row.props, p, crate::PROP_STRIDE));
        let fb = self.snapshot(&calls, &globals, &props, i);
        SiteAddrs {
            calls,
            globals,
            props,
            codes: self.pending.targets[i].iter().map(|t| &*self.pending.codes[*t] as *const FuncCode as usize).collect(),
            code_ptr: None,
            hints: self.hints_of(i),
            fb,
            flag: overture_engine::gc::pin(Box::new(0u64)) as usize,
        }
    }

    fn prof_of(&self, f: usize) -> Vec<u8> {
        let p = self.pending.rows[f].prof;
        if p == 0 {
            return Vec::new();
        }
        unsafe { std::slice::from_raw_parts(p as *const u8, self.pending.codes[f].ops.len() * 2).to_vec() }
    }

    fn snapshot(&self, calls: &[usize], globals: &[usize], props: &[usize], f: usize) -> Arc<Feedback> {
        Arc::new(unsafe { Feedback::capture(calls, globals, props, self.prof_of(f)) })
    }

    fn hint_at(&self, f: usize, pc: usize) -> u8 {
        let p = self.pending.rows[f].prof;
        if p == 0 {
            return 0;
        }
        let (exec, slow) = unsafe { (*((p + pc * 2) as *const u8), *((p + pc * 2 + 1) as *const u8)) };
        if slow != 0 {
            crate::plan::HINT_OTHER
        } else if exec != 0 {
            crate::plan::HINT_NUM
        } else {
            0
        }
    }

    fn hints_of(&self, i: usize) -> Vec<u8> {
        let v: Vec<u8> = (0..self.pending.codes[i].ops.len()).map(|pc| self.hint_at(i, pc)).collect();
        if overture_base::log::enabled(overture_base::log::Level::Debug, "hints") {
            let p = self.pending.rows[i].prof;
            let raw = self.prof_of(i);
            overture_base::log::debug("tier", format_args!("hints fn#{i} prof={p:#x} hints={v:?} raw={raw:?}"));
        }
        v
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

    fn chosen(&self, i: usize) -> Vec<(usize, usize)> {
        let code = &self.pending.codes[i];
        let row = &self.pending.rows[i];
        let mut v = Vec::new();
        if row.calls == 0 {
            return v;
        }
        let mut rank = 0;
        for (pc, op) in code.ops.iter().enumerate() {
            if !matches!(op, Op::Call(_)) {
                continue;
            }
            let c = unsafe { &*((row.calls + rank * crate::CALL_STRIDE) as *const CallCache) };
            rank += 1;
            if c.obj == 0 || c.code == 0 || c.intr != 0 {
                continue;
            }
            if let Some(&ci) = self.index.get(&c.code) {
                v.push((pc, ci));
            }
        }
        v
    }

    fn prefix(&self, f: usize) -> (Vec<usize>, Vec<usize>, Vec<usize>) {
        let code = &self.pending.codes[f];
        let (mut c, mut g, mut p) = (0, 0, 0);
        let (mut cv, mut gv, mut pv) = (Vec::new(), Vec::new(), Vec::new());
        for op in &code.ops {
            cv.push(c);
            gv.push(g);
            pv.push(p);
            match op {
                Op::Call(_) => c += 1,
                Op::GetGlobal(_) => g += 1,
                Op::GetProp(_) | Op::SetProp(_) | Op::InitProp(_) => p += 1,
                _ => {}
            }
        }
        (cv, gv, pv)
    }

    fn plan_fb(&mut self, i: usize, osr: Option<usize>) -> Option<(Rc<FuncCode>, SiteAddrs, Option<(usize, emit::OsrMap)>, Vec<u32>)> {
        if !overture_base::options().tier_fb_inline {
            return None;
        }
        let chosen = self.chosen(i);
        if chosen.is_empty() {
            return None;
        }
        let ex = crate::inline::expand_fb(&self.pending.codes, i, &chosen, &self.pending.targets[i])?;
        let code = Rc::new(ex.code);
        let mut pre: HashMap<usize, (Vec<usize>, Vec<usize>, Vec<usize>)> = HashMap::new();
        let (mut calls, mut globals, mut props) = (Vec::new(), Vec::new(), Vec::new());
        for (n, op) in code.ops.iter().enumerate() {
            let kind = match op {
                Op::Call(_) => 0,
                Op::GetGlobal(_) => 1,
                Op::GetProp(_) | Op::SetProp(_) | Op::InitProp(_) => 2,
                _ => continue,
            };
            let mut addr = None;
            if let Some((f, pc)) = ex.origin[n] {
                let row = &self.pending.rows[f];
                let base = [row.calls, row.globals, row.props][kind];
                if base != 0 {
                    if !pre.contains_key(&f) {
                        let p = self.prefix(f);
                        pre.insert(f, p);
                    }
                    let p = &pre[&f];
                    let r = [&p.0, &p.1, &p.2][kind][pc];
                    addr = Some(base + r * [crate::CALL_STRIDE, crate::GLOBAL_STRIDE, crate::PROP_STRIDE][kind]);
                }
            }
            let a = addr.unwrap_or_else(|| match kind {
                0 => overture_engine::fast::new_call_cache(),
                1 => overture_engine::fast::new_global_cache(),
                _ => overture_engine::fast_ic::new_prop_cache() as usize,
            });
            [&mut calls, &mut globals, &mut props][kind].push(a);
        }
        let fb = self.snapshot(&calls, &globals, &props, i);
        let sites = SiteAddrs {
            calls,
            globals,
            props,
            codes: ex.targets.iter().map(|t| &*self.pending.codes[*t] as *const FuncCode as usize).collect(),
            code_ptr: Some(&*code as *const FuncCode as usize),
            hints: ex.origin.iter().map(|o| o.map(|(f, pc)| self.hint_at(f, pc)).unwrap_or(0)).collect(),
            fb,
            flag: overture_engine::gc::pin(Box::new(0u64)) as usize,
        };
        let map = match osr {
            None => None,
            Some(pc) => {
                let old = crate::plan::build(&self.pending.codes[i])?;
                let new = crate::plan::build(&code)?;
                let mem_idx = |p: &crate::plan::Plan| -> (Vec<Option<usize>>, usize) {
                    let mut v = vec![None; p.locals.len()];
                    let mut n = 0;
                    for l in 0..p.locals.len() {
                        if !p.num_class[l] && !p.env_mode {
                            v[l] = Some(n);
                            n += 1;
                        }
                    }
                    (v, n)
                };
                let (om, on) = mem_idx(&old);
                let (nm, nn) = mem_idx(&new);
                let mut map = emit::OsrMap { mem: Vec::new(), num: Vec::new() };
                let mut k = 0;
                for (l, info) in old.locals.iter().enumerate() {
                    let nsid = if info.sid == crate::plan::FN_SID { info.sid } else { ex.newpc[info.sid] };
                    let nb = *new.base.get(&nsid)?;
                    let nl = nb + info.slot as usize;
                    let ni = new.locals.get(nl)?;
                    if ni.sid != nsid || ni.slot != info.slot || new.num_class[nl] != old.num_class[l] {
                        return None;
                    }
                    if old.num_class[l] {
                        map.num.push((k, nl));
                        k += 1;
                    } else {
                        map.mem.push((om[l]?, nm[nl]?));
                    }
                }
                let d = old.depth[pc];
                if d < 0 {
                    return None;
                }
                for s in 0..d as usize {
                    map.mem.push((on + s, nn + s));
                }
                Some((ex.newpc[pc], map))
            }
        };
        self.keep.push(code.clone());
        let mut last = 0u32;
        let outer: Vec<u32> = ex
            .origin
            .iter()
            .map(|o| {
                if let Some((f, pc)) = o {
                    if *f == i {
                        last = *pc as u32;
                    }
                }
                last
            })
            .collect();
        Some((code, sites, map, outer))
    }

    fn spawn(&mut self) -> bool {
        if self.tx.is_some() {
            return true;
        }
        let _ = crate::layout();
        let (jtx, jrx) = channel::<Job>();
        let (dtx, drx) = channel::<Done>();
        let jrx = std::sync::Arc::new(std::sync::Mutex::new(jrx));
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2);
        let want = overture_base::options().tier_threads.unwrap_or_else(|| cores.saturating_sub(1).clamp(1, 2));
        let mut started = 0;
        for k in 0..want {
            let (r, d) = (jrx.clone(), dtx.clone());
            if std::thread::Builder::new().name(format!("overture-tier-{k}")).stack_size(64 << 20).spawn(move || worker_loop(r, d)).is_ok() {
                started += 1;
            }
        }
        if started == 0 {
            return false;
        }
        self.tx = Some(jtx);
        self.rx = Some(drx);
        true
    }

    fn submit(&mut self, code: *const FuncCode, osr_pc: Option<usize>) -> bool {
        let Some(&i) = self.index.get(&(code as usize)) else { return false };
        let mut attempts = Vec::new();
        if let Some((fc, sites, map, outer)) = self.plan_fb(i, osr_pc) {
            let osr = match (osr_pc, map) {
                (Some(_), Some((pc, m))) => Some((pc, Some(m))),
                _ => None,
            };
            attempts.push(Attempt { fc: Rc::as_ptr(&fc) as usize, sites, osr, outer: Some(outer) });
        }
        attempts.push(Attempt { fc: code as usize, sites: self.addrs(i), osr: osr_pc.map(|pc| (pc, None)), outer: None });
        match &self.tx {
            Some(tx) => tx.send(Job { code: code as usize, osr_pc, attempts }).is_ok(),
            None => false,
        }
    }

    fn finish(&mut self, d: Done) {
        let code = d.code as *const FuncCode;
        match (d.result, d.osr_pc) {
            (Ok(f), Some(pc)) => unsafe { overture_engine::tier::install_osr(code, f, pc as u32) },
            (Ok(f), None) => {
                let calls = self.all_call_caches();
                unsafe { overture_engine::tier::install(code, std::mem::transmute::<usize, FastFn>(f), &calls) };
            }
            (Err(_), Some(_)) => {}
            (Err(_), None) => overture_engine::tier::mark_failed(code),
        }
    }
}

fn drain() {
    MAIN.with(|m| {
        let Ok(mut g) = m.try_borrow_mut() else { return };
        let Some(main) = g.as_mut() else { return };
        let done: Vec<Done> = match &main.rx {
            Some(rx) => rx.try_iter().collect(),
            None => return,
        };
        for d in done {
            main.finish(d);
        }
    });
}

fn hook(code: *const FuncCode, pc: i32, normal: bool) {
    MAIN.with(|m| {
        let Ok(mut g) = m.try_borrow_mut() else {
            overture_engine::tier::mark_failed(code);
            return;
        };
        let Some(main) = g.as_mut() else {
            overture_engine::tier::mark_failed(code);
            return;
        };
        if !main.spawn() {
            overture_engine::tier::mark_failed(code);
            return;
        }
        let mut ok = true;
        if pc >= 0 {
            main.submit(code, Some(pc as usize));
        }
        if normal {
            ok = main.submit(code, None);
        }
        if !ok {
            overture_engine::tier::mark_failed(code);
        }
    });
}

pub unsafe fn init(root: &Rc<FuncCode>, site_table: *const usize, targets: &[u8]) {
    let codes = overture_engine::aot::flatten(root);
    let n = codes.len();
    let cols = crate::SITE_COLS;
    let table = std::slice::from_raw_parts(site_table, n * cols);
    let rows: Vec<Row> = (0..n).map(|i| Row { calls: table[i * cols], globals: table[i * cols + 1], props: table[i * cols + 2], prof: table[i * cols + 4] }).collect();
    let hots: Vec<usize> = (0..n).map(|i| table[i * cols + 3]).collect();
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
    let mut index = HashMap::new();
    for (i, c) in codes.iter().enumerate() {
        index.insert(&**c as *const FuncCode as usize, i);
    }
    overture_engine::tier::set_hook(hook);
    overture_engine::tier::set_drain(drain);
    overture_engine::tier::attach_hot(root, &hots);
    MAIN.with(|m| {
        let mut main = Main { pending: Pending { codes, rows, targets: tg }, index, keep: Vec::new(), tx: None, rx: None };
        if overture_engine::tier::enabled() {
            main.spawn();
        }
        *m.borrow_mut() = Some(main);
    });
}

fn start(root: &Rc<FuncCode>, site_table: *const usize, targets: &[u8]) {
    unsafe { init(root, site_table, targets) }
}

#[no_mangle]
pub extern "C" fn ov_feature_jit() {
    overture_engine::features::register_tier("jit", start);
}
