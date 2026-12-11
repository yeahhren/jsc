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
use overture_air::fx::HashMap;
use std::panic::AssertUnwindSafe;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const AGE_PER_MS: u64 = 64;
const MAX_RETRY: u32 = 2;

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
}

enum Work {
    Quick(Vec<Attempt>),
    Ssa(Vec<Attempt>),
    Land(Attempt, usize, u32),
}

enum Output {
    Quick(usize),
    Ssa(usize),
    Land(usize, usize),
}

struct Job {
    id: u64,
    code: usize,
    osr_pc: Option<usize>,
    gen: u32,
    cancel: Arc<AtomicBool>,
    heat: Arc<AtomicU32>,
    born: Instant,
    name: String,
    work: Work,
}

struct Done {
    id: u64,
    code: usize,
    osr_pc: Option<usize>,
    gen: u32,
    fb: Option<Arc<Feedback>>,
    result: std::result::Result<Output, String>,
    born: Instant,
    ssa: bool,
}

struct Flight {
    heat: Arc<AtomicU32>,
    jobs: Vec<(u64, Arc<AtomicBool>)>,
}

struct QState {
    jobs: Vec<Job>,
    closed: bool,
}

struct Queue {
    st: Mutex<QState>,
    cv: Condvar,
}

fn score(osr: bool, heat: u32, age: Duration, id: u64) -> (bool, u64, std::cmp::Reverse<u64>) {
    (osr, heat as u64 + age.as_millis() as u64 * AGE_PER_MS, std::cmp::Reverse(id))
}

impl Queue {
    fn new() -> Self {
        Queue { st: Mutex::new(QState { jobs: Vec::new(), closed: false }), cv: Condvar::new() }
    }

    fn push(&self, j: Job) -> bool {
        let Ok(mut st) = self.st.lock() else { return false };
        if st.closed {
            return false;
        }
        st.jobs.push(j);
        self.cv.notify_one();
        true
    }

    fn best(jobs: &[Job], now: Instant) -> Option<usize> {
        (0..jobs.len()).max_by_key(|&i| {
            let j = &jobs[i];
            score(j.osr_pc.is_some(), j.heat.load(Ordering::Relaxed), now.saturating_duration_since(j.born), j.id)
        })
    }

    fn pop(&self) -> Option<Job> {
        let mut st = self.st.lock().ok()?;
        loop {
            if st.closed {
                return None;
            }
            st.jobs.retain(|j| !j.cancel.load(Ordering::Acquire));
            if let Some(i) = Self::best(&st.jobs, Instant::now()) {
                return Some(st.jobs.swap_remove(i));
            }
            st = self.cv.wait(st).ok()?;
        }
    }

    fn close(&self) {
        if let Ok(mut st) = self.st.lock() {
            st.closed = true;
            for j in st.jobs.iter() {
                j.cancel.store(true, Ordering::Release);
            }
            st.jobs.clear();
        }
        self.cv.notify_all();
    }
}

struct Main {
    pending: Pending,
    index: HashMap<usize, usize>,
    keep: Vec<Rc<FuncCode>>,
    queue: Option<Arc<Queue>>,
    rx: Option<Receiver<Done>>,
    workers: Vec<JoinHandle<()>>,
    flights: HashMap<usize, Flight>,
    next_id: u64,
    closed: bool,
    retries: HashMap<usize, u32>,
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
    flags.set("enable_probestack", "true")?;
    flags.set("probestack_strategy", "inline")?;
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

    fn build(&mut self, fc: &FuncCode, sites: &SiteAddrs, mode: crate::Mode, owner: usize) -> Result<usize> {
        if overture_base::options().jit_backend == "b3" {
            return build_b3(fc, sites, mode, owner);
        }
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
        if let Some(unit) = crate::pcmap::take(id) {
            overture_engine::stackmap::register_at(start, unit.size, owner as *const FuncCode, fc as *const FuncCode, osr, overture_engine::stackmap::Table::Owned(unit.rows));
        }
        Ok(start)
    }

    fn attempt(&mut self, a: Attempt, owner: usize) -> Result<usize> {
        let mode = match a.osr {
            Some((pc, map)) => crate::Mode::Osr { pc, map },
            None => crate::Mode::Fast,
        };
        let fc = unsafe { &*(a.fc as *const FuncCode) };
        let r = overture_base::crash::guarded(AssertUnwindSafe(|| self.build(fc, &a.sites, mode, owner)));
        match r {
            Ok(r) => r,
            Err(_) => {
                self.ctx = self.module.make_context();
                self.fbc = FunctionBuilderContext::new();
                Err(anyhow!("codegen panicked"))
            }
        }
    }

    fn run_ssa(&mut self, attempts: Vec<Attempt>, owner: usize, cancel: &AtomicBool) -> (std::result::Result<Output, String>, Option<Arc<Feedback>>) {
        let mut last = String::from("no attempt");
        for a in attempts {
            if cancel.load(Ordering::Acquire) {
                return (Err("cancelled".to_string()), None);
            }
            let fc = unsafe { &*(a.fc as *const FuncCode) };
            let r = overture_base::crash::guarded(AssertUnwindSafe(|| {
                let mut j = crate::ssa::Jit { module: &mut self.module, ctx: &mut self.ctx, fbc: &mut self.fbc, helpers: &self.helpers, cc: self.cc, frontend: self.frontend, counter: &mut self.counter };
                crate::ssa::compile_jit(&mut j, fc, &a.sites, owner, None, None, 0)
            }));
            match r {
                Ok(Ok(f)) => return (Ok(Output::Ssa(f)), Some(a.sites.fb.clone())),
                Ok(Err(e)) => last = e.to_string(),
                Err(_) => {
                    self.ctx = self.module.make_context();
                    self.fbc = FunctionBuilderContext::new();
                    last = "ssa codegen panicked".to_string();
                }
            }
        }
        (Err(last), None)
    }

    fn ssa_osr(&mut self, a: &Attempt, owner: usize) -> Option<usize> {
        let Some((pc, remap)) = a.osr.as_ref() else { return None };
        let fc = unsafe { &*(a.fc as *const FuncCode) };
        if !crate::ssa::wanted(fc) || !overture_base::options().ssa_osr {
            return None;
        }
        let pc = *pc;
        let r = overture_base::crash::guarded(AssertUnwindSafe(|| {
            let mut j = crate::ssa::Jit { module: &mut self.module, ctx: &mut self.ctx, fbc: &mut self.fbc, helpers: &self.helpers, cc: self.cc, frontend: self.frontend, counter: &mut self.counter };
            crate::ssa::compile_jit(&mut j, fc, &a.sites, owner, Some(pc), remap.as_ref(), 0)
        }));
        match r {
            Ok(Ok(f)) => Some(f),
            Ok(Err(e)) => {
                if verbose() {
                    overture_base::log::debug("tier", format_args!("ssa: osr of {} stays on quick code: {e}", fc.name.to_string()));
                }
                None
            }
            Err(_) => {
                self.ctx = self.module.make_context();
                self.fbc = FunctionBuilderContext::new();
                None
            }
        }
    }

    fn run_land(&mut self, a: Attempt, owner: usize, cell: usize, pc: u32) -> (std::result::Result<Output, String>, Option<Arc<Feedback>>) {
        let fc = unsafe { &*(a.fc as *const FuncCode) };
        let r = overture_base::crash::guarded(AssertUnwindSafe(|| {
            let mut j = crate::ssa::Jit { module: &mut self.module, ctx: &mut self.ctx, fbc: &mut self.fbc, helpers: &self.helpers, cc: self.cc, frontend: self.frontend, counter: &mut self.counter };
            crate::ssa::compile_jit(&mut j, fc, &a.sites, owner, Some(pc as usize), None, cell)
        }));
        match r {
            Ok(Ok(f)) => (Ok(Output::Land(f, cell)), None),
            Ok(Err(e)) => (Err(e.to_string()), None),
            Err(_) => {
                self.ctx = self.module.make_context();
                self.fbc = FunctionBuilderContext::new();
                (Err("ssa codegen panicked".to_string()), None)
            }
        }
    }

    fn run(&mut self, attempts: Vec<Attempt>, owner: usize, cancel: &AtomicBool) -> (std::result::Result<Output, String>, Option<Arc<Feedback>>) {
        if attempts.first().is_some_and(|a| a.osr.is_some()) {
            for a in attempts.iter().take(1) {
                if let Some(f) = self.ssa_osr(a, owner) {
                    return (Ok(Output::Quick(f)), Some(a.sites.fb.clone()));
                }
            }
        }
        let mut last = String::from("no attempt");
        for a in attempts {
            if cancel.load(Ordering::Acquire) {
                return (Err("cancelled".to_string()), None);
            }
            let fb = a.sites.fb.clone();
            match self.attempt(a, owner) {
                Ok(f) => return (Ok(Output::Quick(f)), Some(fb)),
                Err(e) => last = e.to_string(),
            }
        }
        (Err(last), None)
    }
}

fn build_b3(fc: &FuncCode, sites: &SiteAddrs, mode: crate::Mode, owner: usize) -> Result<usize> {
    use crate::b3emit::backend::Target;
    use crate::b3emit::define as b3;
    let osr = matches!(mode, crate::Mode::Osr { .. });
    let m = match mode {
        crate::Mode::Fast => b3::Mode::Fast,
        crate::Mode::Osr { pc, map } => b3::Mode::Osr { pc, map },
        crate::Mode::Landing { pcs, cell } => b3::Mode::Landing { pcs, cell },
        _ => return Err(anyhow!("mode not supported by the b3 tier")),
    };
    let wrapped = b3::Sites::Addrs(sites);
    let built = b3::define(Target::Jit, fc, Some(&wrapped), &[], m)?.ok_or_else(|| anyhow!("not definable"))?;
    let code = b3::compile_jit(built)?;
    if crate::pcmap::enabled() {
        let rows = code.rows.iter().map(|(off, pc)| overture_engine::stackmap::Row { off: *off, pc: *pc }).collect();
        overture_engine::stackmap::register_at(code.start, code.size, owner as *const FuncCode, fc as *const FuncCode, osr, overture_engine::stackmap::Table::Owned(rows));
    }
    if verbose() {
        overture_base::log::debug("tier", format_args!("b3 define {}: {} bytes", fc.name.to_string(), code.size));
    }
    Ok(code.start)
}

fn worker_loop(q: Arc<Queue>, tx: Sender<Done>) {
    overture_engine::tier::worker_started();
    let mut w = Worker::new().ok();
    while let Some(job) = q.pop() {
        let t0 = Instant::now();
        let Job { id, code, osr_pc, gen, cancel, born, name, work, .. } = job;
        let ssa = matches!(work, Work::Ssa(_));
        let (result, fb) = match (&mut w, work) {
            (Some(w), Work::Quick(attempts)) => w.run(attempts, code, &cancel),
            (Some(w), Work::Ssa(attempts)) => w.run_ssa(attempts, code, &cancel),
            (Some(w), Work::Land(a, cell, pc)) => w.run_land(a, code, cell, pc),
            (None, _) => (Err("tier init failed".to_string()), None),
        };
        if verbose() {
            let (wait, took) = (t0.saturating_duration_since(born), t0.elapsed());
            match (&result, osr_pc) {
                (Ok(_), Some(pc)) => overture_base::log::debug("tier", format_args!("tier: osr unit for {name} at {pc} in {took:?} after {wait:?} queued")),
                (Ok(_), None) => overture_base::log::debug("tier", format_args!("tier: compiled {name} in {took:?} after {wait:?} queued")),
                (Err(e), _) => overture_base::log::debug("tier", format_args!("tier: compile of {name} failed: {e}")),
            }
        }
        if tx.send(Done { id, code, osr_pc, gen, fb, result, born, ssa }).is_err() {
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
            accs: HashMap::default(),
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
            let code = if overture_base::options().opt_call_link {
                match overture_engine::call_link::hottest(c) {
                    Some(x) => x,
                    None => continue,
                }
            } else {
                c.code
            };
            if let Some(&ci) = self.index.get(&code) {
                v.push((pc, ci));
            }
        }
        v
    }

    fn accessors(&self, i: usize) -> Vec<(usize, usize)> {
        let code = &self.pending.codes[i];
        let row = &self.pending.rows[i];
        let mut v = Vec::new();
        if row.props == 0 || !overture_base::options().opt_poly_inline {
            return v;
        }
        let mut rank = 0;
        for (pc, op) in code.ops.iter().enumerate() {
            if !op.prop_site() {
                continue;
            }
            let addr = row.props + rank * crate::PROP_STRIDE;
            rank += 1;
            let set = match op {
                Op::GetProp(_) => false,
                Op::SetProp(_) => true,
                _ => continue,
            };
            let ents = unsafe { overture_engine::poly_ic::accessor_ents(&*(addr as *const overture_engine::fast_ic::PropCache), set, false) };
            let Some(first) = ents.first() else { continue };
            if let Some(&ci) = self.index.get(&first.code) {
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
                op if op.prop_site() => p += 1,
                _ => {}
            }
        }
        (cv, gv, pv)
    }

    fn plan_fb(&mut self, i: usize, osr: Option<usize>) -> Option<(Rc<FuncCode>, SiteAddrs, Option<(usize, emit::OsrMap)>)> {
        if !overture_base::options().tier_fb_inline {
            return None;
        }
        let chosen = self.chosen(i);
        let accs = self.accessors(i);
        if chosen.is_empty() && accs.is_empty() {
            return None;
        }
        let ex = crate::inline::expand_fb(&self.pending.codes, i, &chosen, &accs, &self.pending.targets[i])?;
        let code = Rc::new(ex.code);
        let mut pre: HashMap<usize, (Vec<usize>, Vec<usize>, Vec<usize>)> = HashMap::default();
        let (mut calls, mut globals, mut props) = (Vec::new(), Vec::new(), Vec::new());
        let (mut kc, mut kg, mut kp) = (Vec::new(), Vec::new(), Vec::new());
        let mut prop_at: HashMap<usize, usize> = HashMap::default();
        for (n, op) in code.ops.iter().enumerate() {
            let kind = match op {
                Op::Call(_) => 0,
                Op::GetGlobal(_) => 1,
                op if op.prop_site() => 2,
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
            if addr.is_some() {
                [&mut kc, &mut kg, &mut kp][kind].push(a);
                if kind == 2 {
                    prop_at.insert(n, a);
                }
            }
            [&mut calls, &mut globals, &mut props][kind].push(a);
        }
        let fb = self.snapshot(&kc, &kg, &kp, i);
        let mut acc_map = HashMap::default();
        for (n, op) in code.ops.iter().enumerate() {
            let Op::GuardAcc(t, s) = op else { continue };
            let set = matches!(code.ops.get(*s as usize), Some(Op::SetProp(_)));
            let want = &*self.pending.codes[ex.targets[*t as usize]] as *const FuncCode as usize;
            let ents: Vec<_> = match prop_at.get(&(*s as usize)) {
                Some(&a) => unsafe { overture_engine::poly_ic::accessor_ents(&*(a as *const overture_engine::fast_ic::PropCache), set, true) }.into_iter().filter(|e| e.code == want).collect(),
                None => Vec::new(),
            };
            acc_map.insert(n, ents);
        }
        let sites = SiteAddrs {
            calls,
            globals,
            props,
            codes: ex.targets.iter().map(|t| &*self.pending.codes[*t] as *const FuncCode as usize).collect(),
            code_ptr: Some(&*code as *const FuncCode as usize),
            hints: ex.origin.iter().map(|o| o.map(|(f, pc)| self.hint_at(f, pc)).unwrap_or(0)).collect(),
            fb,
            flag: overture_engine::gc::pin(Box::new(0u64)) as usize,
            accs: acc_map,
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
                        if p.in_mem(l) {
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
        Some((code, sites, map))
    }

    fn spawn(&mut self) -> bool {
        if self.closed {
            return false;
        }
        if self.queue.is_some() {
            return true;
        }
        let _ = crate::layout();
        let q = Arc::new(Queue::new());
        let (dtx, drx) = channel::<Done>();
        let want = threads();
        for k in 0..want {
            let (q, d) = (q.clone(), dtx.clone());
            if let Ok(h) = std::thread::Builder::new().name(format!("overture-tier-{k}")).stack_size(64 << 20).spawn(move || worker_loop(q, d)) {
                self.workers.push(h);
            }
        }
        if self.workers.is_empty() {
            return false;
        }
        self.queue = Some(q);
        self.rx = Some(drx);
        true
    }

    fn cancel(&mut self, code: usize) {
        if let Some(f) = self.flights.remove(&code) {
            for (_, c) in f.jobs {
                c.store(true, Ordering::Release);
            }
        }
    }

    fn shutdown(&mut self) -> Vec<JoinHandle<()>> {
        self.closed = true;
        if let Some(q) = self.queue.take() {
            q.close();
        }
        let codes: Vec<usize> = self.flights.keys().copied().collect();
        for c in codes {
            self.cancel(c);
        }
        std::mem::take(&mut self.workers)
    }

    fn submit(&mut self, code: *const FuncCode, osr_pc: Option<usize>) -> bool {
        self.submit_as(code, osr_pc, false)
    }

    fn submit_as(&mut self, code: *const FuncCode, osr_pc: Option<usize>, ssa: bool) -> bool {
        let Some(&i) = self.index.get(&(code as usize)) else { return false };
        let Some(q) = self.queue.clone() else { return false };
        let mut attempts = Vec::new();
        let co = overture_engine::coro::resumable(&self.pending.codes[i]);
        if let Some((fc, sites, map)) = if co { None } else { self.plan_fb(i, osr_pc) } {
            let osr = match (osr_pc, map) {
                (Some(_), Some((pc, m))) => Some((pc, Some(m))),
                _ => None,
            };
            attempts.push(Attempt { fc: Rc::as_ptr(&fc) as usize, sites, osr });
        }
        attempts.push(Attempt { fc: code as usize, sites: self.addrs(i), osr: osr_pc.map(|pc| (pc, None)) });
        let id = self.next_id;
        self.next_id += 1;
        let gen = unsafe { overture_engine::tier::gen_of(code) };
        let cancel = Arc::new(AtomicBool::new(false));
        let flight = self.flights.entry(code as usize).or_insert_with(|| Flight { heat: Arc::new(AtomicU32::new(overture_engine::tier::threshold() as u32)), jobs: Vec::new() });
        flight.jobs.push((id, cancel.clone()));
        let heat = flight.heat.clone();
        let name = if verbose() { self.pending.codes[i].name.to_string() } else { String::new() };
        let ok = q.push(Job { id, code: code as usize, osr_pc, gen, cancel, heat, born: Instant::now(), name, work: if ssa { Work::Ssa(attempts) } else { Work::Quick(attempts) } });
        if !ok {
            self.retire(code as usize, id);
        }
        ok
    }

    fn retire(&mut self, code: usize, id: u64) {
        if let Some(f) = self.flights.get_mut(&code) {
            f.jobs.retain(|(j, _)| *j != id);
            if f.jobs.is_empty() {
                self.flights.remove(&code);
            }
        }
    }

    fn retry(&mut self, code: usize, osr: bool) -> bool {
        let n = self.retries.entry(code).or_insert(0);
        if *n >= MAX_RETRY {
            return false;
        }
        *n += 1;
        let k = *n;
        if verbose() {
            overture_base::log::debug("tier", format_args!("tier: feedback changed for {code:#x}, retry {k}{}", if osr { " osr" } else { "" }));
        }
        let c = code as *const FuncCode;
        if osr {
            unsafe { overture_engine::tier::retry_osr(c) };
        } else {
            self.cancel(code);
            unsafe { overture_engine::tier::requeue(c, overture_engine::tier::threshold().saturating_mul(1 << k)) };
        }
        true
    }

    fn heat(&self, code: usize, n: u32) {
        if let Some(f) = self.flights.get(&code) {
            let _ = f.heat.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |h| Some(h.saturating_add(n)));
        }
    }

    fn finish(&mut self, d: Done) {
        self.retire(d.code, d.id);
        let code = d.code as *const FuncCode;
        if let (Ok(Output::Land(f, cell)), Some(pc)) = (&d.result, d.osr_pc) {
            let ocb = crate::ssa::reopt::take_ocb(*f);
            crate::ssa::land::install_entry(*cell, pc as u32, *f, ocb);
            return;
        }
        if d.gen != unsafe { overture_engine::tier::gen_of(code) } {
            if verbose() {
                overture_base::log::debug("tier", format_args!("tier: dropped stale result for {:#x}", d.code));
            }
            return;
        }
        if let (Ok(_), Some(fb)) = (&d.result, &d.fb) {
            if !unsafe { fb.holds() } && self.retry(d.code, d.osr_pc.is_some()) {
                return;
            }
        }
        if verbose() && d.result.is_ok() {
            overture_base::log::debug("tier", format_args!("tier: installed {:#x}{} {:?} after submit", d.code, if d.osr_pc.is_some() { " osr" } else { "" }, d.born.elapsed()));
        }
        match (d.result, d.osr_pc) {
            (Ok(Output::Land(..)), _) => {}
            (Ok(Output::Quick(f) | Output::Ssa(f)), Some(pc)) => {
                crate::ssa::reopt::set_optimization_threshold_based_on_compilation_result(d.code, Some(f), true);
                unsafe { overture_engine::tier::install_osr(code, f, pc as u32) }
            }
            (Ok(Output::Quick(f)), None) => {
                let calls = self.all_call_caches();
                let llint = unsafe { (*code).fast.get().map(|p| p as usize).unwrap_or(0) };
                unsafe { overture_engine::tier::install(code, std::mem::transmute::<usize, FastFn>(f), &calls) };
                if crate::ssa::wanted(unsafe { &*code }) {
                    crate::ssa::reopt::did_install_baseline(d.code, llint, f);
                    self.submit_as(code, None, true);
                }
            }
            (Ok(Output::Ssa(f)), None) => {
                let calls = self.all_call_caches();
                unsafe { overture_engine::tier::install(code, std::mem::transmute::<usize, FastFn>(f), &calls) };
                crate::ssa::reopt::set_optimization_threshold_based_on_compilation_result(d.code, Some(f), false);
            }
            (Err(_), Some(_)) => {}
            (Err(e), None) if d.ssa => {
                if verbose() {
                    overture_base::log::debug("tier", format_args!("ssa: {:#x} stays on quick code: {e}", d.code));
                }
                crate::ssa::reopt::set_optimization_threshold_based_on_compilation_result(d.code, None, false);
                if let Some(quick) = crate::ssa::reopt::rewarming(d.code) {
                    crate::ssa::reopt::end_rewarming(d.code);
                    let calls = self.all_call_caches();
                    unsafe { overture_engine::tier::install(code, std::mem::transmute::<usize, FastFn>(quick), &calls) };
                }
            }
            (Err(_), None) => overture_engine::tier::mark_failed(code),
        }
    }
}

fn threads() -> usize {
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2);
    overture_base::options().tier_threads.unwrap_or_else(|| cores.saturating_sub(1).clamp(1, 4))
}

fn heat(code: *const FuncCode, n: u32) {
    MAIN.with(|m| {
        if let Ok(g) = m.try_borrow() {
            if let Some(main) = g.as_ref() {
                main.heat(code as usize, n);
            }
        }
    });
}

fn shutdown() {
    let handles = MAIN.with(|m| match m.try_borrow_mut() {
        Ok(mut g) => g.as_mut().map(|main| main.shutdown()).unwrap_or_default(),
        Err(_) => Vec::new(),
    });
    drop(handles);
}

pub fn invalidate(code: *const FuncCode) {
    unsafe { overture_engine::tier::bump_gen(code) };
    MAIN.with(|m| {
        if let Ok(mut g) = m.try_borrow_mut() {
            if let Some(main) = g.as_mut() {
                main.cancel(code as usize);
            }
        }
    });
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
        if normal && crate::ssa::reopt::rewarming(code as usize).is_some() {
            match crate::ssa::reopt::check_if_optimization_threshold_reached(code as usize) {
                Ok(()) => ok = main.submit_as(code, None, true),
                Err(count) => unsafe {
                    if let Some(h) = overture_engine::tier::hot_of(code) {
                        h.state = overture_engine::tier::STATE_COUNTING;
                        h.count = count;
                    }
                },
            }
        } else if normal {
            ok = main.submit(code, None);
        }
        if !ok {
            overture_engine::tier::mark_failed(code);
        }
    });
}

struct Lazy(Worker);

unsafe impl Send for Lazy {}

static LAZY: Mutex<Option<Lazy>> = Mutex::new(None);

pub fn compile_landing(c: &crate::ssa::land::Cell) -> Option<usize> {
    let mut g = LAZY.lock().unwrap_or_else(|e| e.into_inner());
    let a = c.addr.load(Ordering::Acquire);
    if a != 0 {
        return Some(a);
    }
    if g.is_none() {
        *g = Some(Lazy(Worker::new().ok()?));
    }
    let w = &mut g.as_mut()?.0;
    let t0 = Instant::now();
    let fc = unsafe { &*(c.fc as *const FuncCode) };
    let pcs = crate::ssa::land::wanted_pcs(c);
    let n = pcs.len();
    let r = overture_base::crash::guarded(AssertUnwindSafe(|| {
        let mut j = crate::ssa::Jit { module: &mut w.module, ctx: &mut w.ctx, fbc: &mut w.fbc, helpers: &w.helpers, cc: w.cc, frontend: w.frontend, counter: &mut w.counter };
        crate::ssa::place_landing(&mut j, fc, &c.sites, c.owner, pcs.clone(), c as *const crate::ssa::land::Cell as usize)
    }));
    let addr = match r {
        Ok(Ok(a)) => a,
        _ => {
            w.ctx = w.module.make_context();
            w.fbc = FunctionBuilderContext::new();
            return None;
        }
    };
    crate::ssa::land::publish(c, pcs, addr);
    if verbose() {
        overture_base::log::debug("tier", format_args!("ssa: landing for {} ({n} entries) in {:?}", fc.name.to_string(), t0.elapsed()));
    }
    Some(addr)
}

pub fn request_land_entry(cell: usize, owner: usize, pc: u32) -> bool {
    MAIN.with(|m| {
        let Ok(mut g) = m.try_borrow_mut() else { return false };
        let Some(main) = g.as_mut() else { return false };
        if !main.spawn() {
            return false;
        }
        let Some(q) = main.queue.clone() else { return false };
        let c = unsafe { &*(cell as *const crate::ssa::land::Cell) };
        let code = owner as *const FuncCode;
        let id = main.next_id;
        main.next_id += 1;
        let gen = unsafe { overture_engine::tier::gen_of(code) };
        let cancel = Arc::new(AtomicBool::new(false));
        let flight = main.flights.entry(owner).or_insert_with(|| Flight { heat: Arc::new(AtomicU32::new(overture_engine::tier::threshold() as u32)), jobs: Vec::new() });
        flight.jobs.push((id, cancel.clone()));
        let heat = flight.heat.clone();
        let name = if verbose() { c.key.fc.to_string() } else { String::new() };
        let a = Attempt { fc: c.fc, sites: c.sites.clone(), osr: Some((pc as usize, None)) };
        let ok = q.push(Job { id, code: owner, osr_pc: Some(pc as usize), gen, cancel, heat, born: Instant::now(), name, work: Work::Land(a, cell, pc) });
        if !ok {
            main.retire(owner, id);
        }
        ok
    })
}

pub fn reinstall_baseline(code: *const FuncCode, from: usize, llint: usize, quick: usize, count: i32) -> bool {
    MAIN.with(|m| {
        let Ok(g) = m.try_borrow() else { return false };
        let Some(main) = g.as_ref() else { return false };
        let calls = main.all_call_caches();
        unsafe { overture_engine::tier::uninstall(code, from, llint, quick, count, &calls) }
    })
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
    let mut index = HashMap::default();
    for (i, c) in codes.iter().enumerate() {
        index.insert(&**c as *const FuncCode as usize, i);
    }
    overture_engine::tier::set_hook(hook);
    overture_engine::tier::set_drain(drain);
    overture_engine::tier::set_heat(heat);
    overture_engine::tier::set_shutdown(shutdown);
    overture_engine::watch::set_invalidate(invalidate);
    overture_engine::tier::attach_hot(root, &hots);
    MAIN.with(|m| {
        let mut main = Main { pending: Pending { codes, rows, targets: tg }, index, keep: Vec::new(), queue: None, rx: None, workers: Vec::new(), flights: HashMap::default(), next_id: 0, closed: false, retries: HashMap::default() };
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
    crate::regex::install();
    overture_engine::features::register_tier("jit", start);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(id: u64, osr: bool, heat: u32, age_ms: u64) -> Job {
        Job {
            id,
            code: 0,
            osr_pc: if osr { Some(0) } else { None },
            gen: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            heat: Arc::new(AtomicU32::new(heat)),
            born: Instant::now() - Duration::from_millis(age_ms),
            name: String::new(),
            work: Work::Quick(Vec::new()),
        }
    }

    fn order(q: &Queue, n: usize) -> Vec<u64> {
        (0..n).map(|_| q.pop().unwrap().id).collect()
    }

    #[test]
    fn osr_jobs_come_first() {
        let q = Queue::new();
        q.push(job(0, false, 1_000_000, 0));
        q.push(job(1, true, 1, 0));
        assert_eq!(order(&q, 2), vec![1, 0]);
    }

    #[test]
    fn hotter_jobs_come_first() {
        let q = Queue::new();
        q.push(job(0, false, 10, 0));
        q.push(job(1, false, 50_000, 0));
        q.push(job(2, false, 600, 0));
        assert_eq!(order(&q, 3), vec![1, 2, 0]);
    }

    #[test]
    fn heat_bumps_while_queued_reorder() {
        let q = Queue::new();
        let a = job(0, false, 300, 0);
        let b = job(1, false, 300, 0);
        let hb = b.heat.clone();
        q.push(a);
        q.push(b);
        hb.fetch_add(512, Ordering::Relaxed);
        assert_eq!(order(&q, 2), vec![1, 0]);
    }

    #[test]
    fn old_jobs_age_past_hot_ones() {
        let q = Queue::new();
        q.push(job(0, false, 2_000, 0));
        q.push(job(1, false, 0, 1_000));
        assert_eq!(order(&q, 2), vec![1, 0]);
    }

    #[test]
    fn ties_are_fifo() {
        let q = Queue::new();
        let born = Instant::now();
        for id in [3, 1, 2] {
            let mut j = job(id, false, 7, 0);
            j.born = born;
            q.push(j);
        }
        assert_eq!(order(&q, 3), vec![1, 2, 3]);
    }

    #[test]
    fn cancelled_jobs_are_skipped() {
        let q = Queue::new();
        let a = job(0, false, 9_000, 0);
        a.cancel.store(true, Ordering::Release);
        q.push(a);
        q.push(job(1, false, 1, 0));
        assert_eq!(order(&q, 1), vec![1]);
    }

    #[test]
    fn closed_queue_wakes_and_refuses() {
        let q = Arc::new(Queue::new());
        let q2 = q.clone();
        let h = std::thread::spawn(move || q2.pop().map(|j| j.id));
        q.close();
        assert_eq!(h.join().unwrap(), None);
        assert!(!q.push(job(5, false, 1, 0)));
        assert!(q.pop().is_none());
    }

    fn prop_cache(shape: usize, kind: u32, idx: u32) -> usize {
        Box::into_raw(Box::new(overture_engine::fast_ic::PropCache { shape, to: 0, holder: 0, hshape: 0, h2shape: 0, idx, kind, h2: 0, chain: 0, poly: 0, wset: 0 })) as usize
    }

    fn set_prop(a: usize, shape: usize, kind: u32, idx: u32) {
        let c = unsafe { &mut *(a as *mut overture_engine::fast_ic::PropCache) };
        c.shape = shape;
        c.kind = kind;
        c.idx = idx;
    }

    #[test]
    fn feedback_holds_until_a_used_site_changes() {
        let (a, b) = (prop_cache(0x1000, 1, 2), prop_cache(0x2000, 1, 0));
        let fb = unsafe { Feedback::capture(&[], &[], &[a, b], Vec::new()) };
        assert_eq!(fb.prop(a).shape, 0x1000);
        set_prop(b, 0x3000, 1, 4);
        assert!(unsafe { fb.holds() });
        set_prop(a, 0x1000, 1, 2);
        assert!(unsafe { fb.holds() });
        set_prop(a, 0x4000, 1, 2);
        assert!(!unsafe { fb.holds() });
        set_prop(a, 0, 0, 0);
        assert!(unsafe { fb.holds() });
    }

    #[test]
    fn empty_snapshots_hold() {
        let a = prop_cache(0, 0, 0);
        let fb = unsafe { Feedback::capture(&[], &[], &[a], Vec::new()) };
        assert_eq!(fb.prop(a).kind, 0);
        set_prop(a, 0x5000, 3, 1);
        assert!(unsafe { fb.holds() });
        let s = crate::CallSnap { nobj: 7, intr: 1, ..Default::default() };
        assert!(s.same(&crate::CallSnap::default()));
        assert!(s.same(&crate::CallSnap { nobj: 7, intr: 1, ..Default::default() }));
        assert!(!s.same(&crate::CallSnap { nobj: 9, intr: 1, ..Default::default() }));
        assert!(crate::CallSnap::default().same(&crate::CallSnap { nobj: 9, intr: 2, ..Default::default() }));
    }

    #[test]
    fn workers_share_one_queue() {
        let q = Arc::new(Queue::new());
        let (tx, rx) = channel::<u64>();
        let hs: Vec<_> = (0..4)
            .map(|_| {
                let (q, tx) = (q.clone(), tx.clone());
                std::thread::spawn(move || {
                    while let Some(j) = q.pop() {
                        tx.send(j.id).unwrap();
                    }
                })
            })
            .collect();
        for id in 0..200 {
            q.push(job(id, id % 7 == 0, (id * 37 % 101) as u32, 0));
        }
        let mut got: Vec<u64> = (0..200).map(|_| rx.recv().unwrap()).collect();
        q.close();
        for h in hs {
            h.join().unwrap();
        }
        got.sort();
        assert_eq!(got, (0..200).collect::<Vec<_>>());
    }
}
