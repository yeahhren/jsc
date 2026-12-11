// Ported from JavaScriptCore bytecode/CodeBlock.cpp, bytecode/ExecutionCounter.cpp, dfg/DFGOSRExitCompilerCommon.cpp and dfg/DFGOperations.cpp, BSD-2-Clause, Copyright Apple Inc.
use super::exit_profile::{exit_kind_may_jettison, ExitKind, ExitProfile, ExitingInlineKind, ExitingJitType, FrequentExitSite};
use overture_engine::bytecode::FuncCode;
use overture_air::fx::HashMap;
use std::sync::Mutex;

#[derive(Clone, Copy)]
pub struct ExecutionCounter {
    counter: i32,
    total_count: f32,
    active_threshold: i32,
}

fn maximum_execution_counts_between_checkpoints(bytecode_cost: usize) -> i32 {
    let o = overture_base::options();
    let threshold = o.ssa_max_counts_between_checkpoints as i32;
    if bytecode_cost as i32 >= o.ssa_high_cost_bytecode as i32 {
        let factor = optimization_threshold_scaling_factor(bytecode_cost).sqrt().max(1.0);
        return (threshold as f64 * factor) as i32;
    }
    threshold
}

impl ExecutionCounter {
    pub fn new() -> ExecutionCounter {
        ExecutionCounter { counter: 0, total_count: 0.0, active_threshold: 0 }
    }

    pub fn force_slow_path_concurrently(&mut self) {
        self.counter = 0;
    }

    pub fn check_if_threshold_crossed_and_set(&mut self, cost: usize) -> bool {
        if self.has_crossed_threshold(cost) {
            return true;
        }
        if self.set_threshold(cost) {
            return true;
        }
        false
    }

    pub fn set_new_threshold(&mut self, threshold: i32, cost: usize) {
        self.reset();
        self.active_threshold = threshold;
        self.set_threshold(cost);
    }

    pub fn defer_indefinitely(&mut self) {
        self.total_count = 0.0;
        self.active_threshold = i32::MAX;
        self.counter = i32::MIN;
    }

    pub fn count(&self) -> f64 {
        self.total_count as f64 + self.counter as f64
    }

    pub fn clipped_threshold(cost: usize, threshold: f64) -> f64 {
        let max_threshold = maximum_execution_counts_between_checkpoints(cost) as f64;
        if threshold > max_threshold {
            max_threshold
        } else {
            threshold
        }
    }

    fn has_crossed_threshold(&self, cost: usize) -> bool {
        let modified_threshold = self.active_threshold as f64;
        let actual_count = self.total_count as f64 + self.counter as f64;
        let desired_count = modified_threshold - (self.active_threshold.min(maximum_execution_counts_between_checkpoints(cost)) as f64) / 2.0;
        actual_count >= desired_count
    }

    fn set_threshold(&mut self, cost: usize) -> bool {
        if self.active_threshold == i32::MAX {
            self.defer_indefinitely();
            return false;
        }
        let true_total_count = self.count();
        let mut threshold = self.active_threshold as f64;
        threshold -= true_total_count;
        if threshold <= 0.0 {
            self.counter = 0;
            self.total_count = true_total_count as f32;
            return true;
        }
        threshold = Self::clipped_threshold(cost, threshold);
        self.counter = -threshold as i32;
        self.total_count = (true_total_count + threshold) as f32;
        false
    }

    fn reset(&mut self) {
        self.counter = 0;
        self.total_count = 0.0;
        self.active_threshold = 0;
    }

    pub fn counter(&self) -> i32 {
        self.counter
    }

    pub fn add(&mut self, n: i32) {
        self.counter = self.counter.saturating_add(n);
    }
}

impl Default for ExecutionCounter {
    fn default() -> Self {
        Self::new()
    }
}

pub fn optimization_threshold_scaling_factor(bytecode_cost: usize) -> f64 {
    let a = 0.061504;
    let b = 1.02406;
    let c = 0.0;
    let d = 0.825914;
    let bytecode_cost = bytecode_cost.max(1) as f64;
    d + a * (bytecode_cost + b).sqrt() + c * bytecode_cost
}

fn clip_threshold(threshold: f64) -> i32 {
    if threshold < 1.0 {
        return 1;
    }
    if threshold > i32::MAX as f64 {
        return i32::MAX;
    }
    threshold as i32
}

pub struct OsrExit {
    pub pc: u32,
    pub kind: ExitKind,
    taken: bool,
}

pub struct OptimizedCodeBlock {
    pub owner: usize,
    pub osr: bool,
    pub land: Option<(usize, u32)>,
    osr_exit_counter: u32,
    exits: Vec<OsrExit>,
    jettisoned: bool,
}

impl OptimizedCodeBlock {
    pub fn create(owner: usize, osr: bool, land: Option<(usize, u32)>) -> *mut OptimizedCodeBlock {
        Box::into_raw(Box::new(OptimizedCodeBlock { owner, osr, land, osr_exit_counter: 0, exits: Vec::new(), jettisoned: false }))
    }

    pub fn set_exits(&mut self, exits: Vec<(u32, ExitKind)>) {
        self.exits = exits.into_iter().map(|(pc, kind)| OsrExit { pc, kind, taken: false }).collect();
    }

    fn adjusted_exit_count_threshold(&self, desired_threshold: u32, retry: u32) -> u32 {
        let mut result = desired_threshold;
        for _ in 0..retry {
            let new_result = result.wrapping_shl(1);
            if new_result < result {
                return u32::MAX;
            }
            result = new_result;
        }
        result
    }

    fn exit_count_threshold_for_reoptimization(&self, retry: u32) -> u32 {
        self.adjusted_exit_count_threshold(overture_base::options().ssa_osr_exit_count_for_reoptimization as u32, retry)
    }

    fn exit_count_threshold_for_reoptimization_from_loop(&self, retry: u32) -> u32 {
        self.adjusted_exit_count_threshold(overture_base::options().ssa_osr_exit_count_for_reoptimization_from_loop as u32, retry)
    }

    fn should_reoptimize_now(&self, retry: u32) -> bool {
        self.osr_exit_counter >= self.exit_count_threshold_for_reoptimization(retry)
    }

    fn should_reoptimize_from_loop_now(&self, retry: u32) -> bool {
        self.osr_exit_counter >= self.exit_count_threshold_for_reoptimization_from_loop(retry)
    }

    fn tally_frequent_exit_sites(&self) {
        for exit in self.exits.iter().filter(|e| e.taken) {
            if !exit_kind_may_jettison(exit.kind) {
                continue;
            }
            let jit_type = if self.osr { ExitingJitType::ExitFromFtl } else { ExitingJitType::ExitFromDfg };
            ExitProfile::add(self.owner, FrequentExitSite::new(exit.pc, exit.kind, jit_type, ExitingInlineKind::ExitFromNotInlined));
        }
    }
}

#[derive(Default)]
struct BaselineCodeBlock {
    reoptimization_retry_counter: u32,
    execute_counter: ExecutionCounter,
    bytecode_cost: usize,
    llint: usize,
    quick: usize,
    replacement: usize,
    replacement_entry: usize,
    rewarming: bool,
}

impl BaselineCodeBlock {
    fn reoptimization_retry_counter(&self) -> u32 {
        self.reoptimization_retry_counter
    }

    fn count_reoptimization(&mut self) {
        self.reoptimization_retry_counter += 1;
        let max = overture_base::options().ssa_reoptimization_retry_counter_max as u32;
        if self.reoptimization_retry_counter > max {
            self.reoptimization_retry_counter = max;
        }
    }

    fn adjusted_counter_value(&self, desired_threshold: i32) -> i32 {
        clip_threshold(desired_threshold as f64 * optimization_threshold_scaling_factor(self.bytecode_cost) * (1u64 << self.reoptimization_retry_counter().min(40)) as f64)
    }

    fn check_if_optimization_threshold_reached(&mut self) -> bool {
        let cost = self.bytecode_cost;
        self.execute_counter.check_if_threshold_crossed_and_set(cost)
    }

    fn optimize_next_invocation(&mut self) {
        let cost = self.bytecode_cost;
        self.execute_counter.set_new_threshold(0, cost);
    }

    fn dont_optimize_anytime_soon(&mut self) {
        self.execute_counter.defer_indefinitely();
    }

    fn optimize_after_warm_up(&mut self) {
        let cost = self.bytecode_cost;
        let t = self.adjusted_counter_value(overture_base::options().ssa_threshold_for_optimize_after_warm_up as i32);
        self.execute_counter.set_new_threshold(t, cost);
    }

    fn optimize_after_long_warm_up(&mut self) {
        let cost = self.bytecode_cost;
        let t = self.adjusted_counter_value(overture_base::options().ssa_threshold_for_optimize_after_long_warm_up as i32);
        self.execute_counter.set_new_threshold(t, cost);
    }

    #[allow(dead_code)]
    fn optimize_soon(&mut self) {
        let cost = self.bytecode_cost;
        let t = self.adjusted_counter_value(overture_base::options().ssa_threshold_for_optimize_soon as i32);
        self.execute_counter.set_new_threshold(t, cost);
    }

    fn hot_count(&self) -> i32 {
        (-(self.execute_counter.counter() as i64)).clamp(1, i32::MAX as i64) as i32
    }
}

static BASELINES: Mutex<Option<HashMap<usize, BaselineCodeBlock>>> = Mutex::new(None);
static ENTRIES: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);

fn with_baseline<R>(owner: usize, f: impl FnOnce(&mut BaselineCodeBlock) -> R) -> R {
    let mut g = BASELINES.lock().unwrap_or_else(|e| e.into_inner());
    let b = g.get_or_insert_with(HashMap::default).entry(owner).or_insert_with(|| BaselineCodeBlock {
        bytecode_cost: unsafe { (*(owner as *const FuncCode)).ops.len() },
        ..Default::default()
    });
    f(b)
}

fn verbose() -> bool {
    overture_base::log::enabled(overture_base::log::Level::Debug, "ssa")
}

fn name_of(owner: usize) -> String {
    unsafe { (*(owner as *const FuncCode)).name.to_string() }
}

pub fn did_compile(entry: usize, ocb: *mut OptimizedCodeBlock) {
    ENTRIES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::default).insert(entry, ocb as usize);
}

pub fn take_ocb(entry: usize) -> usize {
    ENTRIES.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.remove(&entry)).unwrap_or(0)
}

pub fn did_install_baseline(owner: usize, llint: usize, quick: usize) {
    with_baseline(owner, |b| {
        if b.llint == 0 {
            b.llint = llint;
        }
        b.quick = quick;
    });
}

pub fn set_optimization_threshold_based_on_compilation_result(owner: usize, entry: Option<usize>, osr: bool) {
    let ocb = entry.map(take_ocb).unwrap_or(0);
    if osr {
        return;
    }
    with_baseline(owner, |b| match entry {
        Some(e) => {
            b.replacement = ocb;
            b.replacement_entry = e;
            b.rewarming = false;
            b.optimize_next_invocation();
        }
        None => {
            b.dont_optimize_anytime_soon();
        }
    });
}

pub fn rewarming(owner: usize) -> Option<usize> {
    let g = BASELINES.lock().unwrap_or_else(|e| e.into_inner());
    g.as_ref().and_then(|m| m.get(&owner)).filter(|b| b.rewarming).map(|b| b.quick)
}

pub fn end_rewarming(owner: usize) {
    with_baseline(owner, |b| b.rewarming = false);
}

pub fn check_if_optimization_threshold_reached(owner: usize) -> Result<(), i32> {
    with_baseline(owner, |b| {
        let consumed = b.execute_counter.counter();
        if consumed < 0 {
            b.execute_counter.add(-consumed);
        }
        if b.check_if_optimization_threshold_reached() {
            Ok(())
        } else {
            Err(b.hot_count())
        }
    })
}

pub fn baseline_loop_tick(owner: usize, entry: usize) {
    let tick = overture_base::options().ssa_loop_tick as i32;
    let victim = with_baseline(owner, |b| {
        b.execute_counter.add(tick);
        let retry = b.reoptimization_retry_counter();
        [b.replacement, entry].into_iter().find(|&r| r != 0 && unsafe { !(*(r as *const OptimizedCodeBlock)).jettisoned && (*(r as *const OptimizedCodeBlock)).should_reoptimize_from_loop_now(retry) })
    });
    if let Some(v) = victim {
        jettison(unsafe { &mut *(v as *mut OptimizedCodeBlock) });
    }
}

pub unsafe extern "C" fn ov_ssa_exit(ocb: *mut OptimizedCodeBlock, index: u32) {
    let ocb = &mut *ocb;
    let Some(exit) = ocb.exits.get_mut(index as usize) else { return };
    let first = !exit.taken;
    exit.taken = true;
    let (pc, kind) = (exit.pc, exit.kind);
    if verbose() && first {
        overture_base::log::debug("ssa", format_args!("exit {} at pc {pc} kind {kind:?} osr={}", name_of(ocb.owner), ocb.osr));
    }
    if kind == ExitKind::InadequateCoverage {
        ExitProfile::add(ocb.owner, FrequentExitSite::new(pc, kind, if ocb.osr { ExitingJitType::ExitFromFtl } else { ExitingJitType::ExitFromDfg }, ExitingInlineKind::ExitFromNotInlined));
        if ocb.osr && !ocb.jettisoned {
            ocb.jettisoned = true;
            reset_osr_entry(ocb);
        }
        return;
    }
    handle_exit_counts(ocb, kind);
}

fn handle_exit_counts(ocb: &mut OptimizedCodeBlock, kind: ExitKind) {
    if !exit_kind_may_jettison(kind) || ocb.jettisoned {
        return;
    }
    ocb.osr_exit_counter += 1;
    let owner = ocb.owner;
    let reoptimize_now = with_baseline(owner, |b| {
        if b.execute_counter.counter() >= 0 {
            return true;
        }
        let threshold = ocb.exit_count_threshold_for_reoptimization(b.reoptimization_retry_counter());
        if ocb.osr_exit_counter <= threshold {
            let active_threshold = b.adjusted_counter_value(overture_base::options().ssa_threshold_for_optimize_after_long_warm_up as i32);
            let target_value = active_threshold;
            let clipped_value = ExecutionCounter::clipped_threshold(b.bytecode_cost, target_value as f64) as i32;
            b.execute_counter.counter = -clipped_value;
            b.execute_counter.active_threshold = active_threshold;
            b.execute_counter.total_count = clipped_value as f32;
            return false;
        }
        true
    });
    if reoptimize_now {
        operation_trigger_reoptimization_now(ocb);
    }
}

fn operation_trigger_reoptimization_now(ocb: &mut OptimizedCodeBlock) {
    let owner = ocb.owner;
    let me = ocb as *mut OptimizedCodeBlock as usize;
    let go = with_baseline(owner, |b| {
        if !ocb.osr && b.replacement != me {
            return false;
        }
        let retry = b.reoptimization_retry_counter();
        let did_exit_a_bunch = ocb.should_reoptimize_now(retry);
        let did_get_stuck_in_loop = b.check_if_optimization_threshold_reached() && ocb.should_reoptimize_from_loop_now(retry);
        if !did_exit_a_bunch && !did_get_stuck_in_loop {
            b.optimize_after_long_warm_up();
            return false;
        }
        true
    });
    if go {
        jettison(ocb);
    }
}

fn reset_osr_entry(ocb: &OptimizedCodeBlock) {
    if let Some((cell, pc)) = ocb.land {
        super::land::clear_entry(cell, pc);
        return;
    }
    unsafe {
        if let Some(h) = overture_engine::tier::hot_of(ocb.owner as *const FuncCode) {
            h.osr_fn = 0;
            h.osr_tried = 0;
        }
    }
}

fn jettison(ocb: &mut OptimizedCodeBlock) {
    ocb.jettisoned = true;
    let owner = ocb.owner;
    let me = ocb as *mut OptimizedCodeBlock as usize;
    if verbose() {
        overture_base::log::debug("ssa", format_args!("jettison {} after {} exits osr={}", name_of(owner), ocb.osr_exit_counter, ocb.osr));
    }
    let plan = with_baseline(owner, |b| {
        b.count_reoptimization();
        if b.replacement == me {
            b.replacement = 0;
            b.optimize_after_warm_up();
            Some((b.replacement_entry, b.llint, b.quick, b.hot_count()))
        } else {
            None
        }
    });
    ocb.tally_frequent_exit_sites();
    let code = owner as *const FuncCode;
    match plan {
        None => reset_osr_entry(ocb),
        Some((entry, llint, quick, count)) => {
            if llint != 0 && quick != 0 && crate::tier::reinstall_baseline(code, entry, llint, quick, count) {
                with_baseline(owner, |b| b.rewarming = true);
                return;
            }
            unsafe {
                let Some(h) = overture_engine::tier::hot_of(code) else { return };
                h.state = overture_engine::tier::STATE_COUNTING;
                overture_engine::tier::fire(code, -1);
            }
        }
    }
}

