use std::sync::OnceLock;

pub trait OptType: Sized {
    const NAME: &'static str;
    fn parse(v: &str) -> Result<Self, String>;
    fn show(&self) -> String;
}

impl OptType for bool {
    const NAME: &'static str = "bool";
    fn parse(v: &str) -> Result<bool, String> {
        match v {
            "" | "1" | "true" | "on" | "yes" => Ok(true),
            "0" | "false" | "off" | "no" => Ok(false),
            _ => Err(format!("expected on/off, got `{v}`")),
        }
    }
    fn show(&self) -> String {
        if *self { "on" } else { "off" }.to_string()
    }
}

impl OptType for usize {
    const NAME: &'static str = "number";
    fn parse(v: &str) -> Result<usize, String> {
        v.parse().map_err(|_| format!("expected a whole number, got `{v}`"))
    }
    fn show(&self) -> String {
        if *self == usize::MAX { "unlimited".to_string() } else { self.to_string() }
    }
}

impl OptType for Option<usize> {
    const NAME: &'static str = "number";
    fn parse(v: &str) -> Result<Option<usize>, String> {
        if v == "auto" || v.is_empty() {
            return Ok(None);
        }
        v.parse().map(Some).map_err(|_| format!("expected a whole number or `auto`, got `{v}`"))
    }
    fn show(&self) -> String {
        self.map_or("auto".to_string(), |n| n.to_string())
    }
}

impl OptType for String {
    const NAME: &'static str = "text";
    fn parse(v: &str) -> Result<String, String> {
        Ok(v.to_string())
    }
    fn show(&self) -> String {
        self.clone()
    }
}

impl OptType for Option<String> {
    const NAME: &'static str = "text";
    fn parse(v: &str) -> Result<Option<String>, String> {
        Ok(if v.is_empty() || v == "none" { None } else { Some(v.to_string()) })
    }
    fn show(&self) -> String {
        self.clone().unwrap_or_else(|| "none".to_string())
    }
}

impl OptType for Vec<String> {
    const NAME: &'static str = "list";
    fn parse(v: &str) -> Result<Vec<String>, String> {
        Ok(v.split([';', '|', '+']).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect())
    }
    fn show(&self) -> String {
        if self.is_empty() { "none".to_string() } else { self.join("+") }
    }
}

pub struct Entry {
    pub key: &'static str,
    pub ty: &'static str,
    pub doc: &'static str,
    pub set: fn(&mut Options, &str) -> Result<(), String>,
    pub get: fn(&Options) -> String,
}

macro_rules! define_options {
    ($($field:ident : $ty:ty = $def:expr, $key:literal, $doc:literal;)*) => {
        #[derive(Clone, Debug)]
        pub struct Options {
            $(pub $field: $ty,)*
        }

        impl Default for Options {
            fn default() -> Options {
                Options { $($field: $def,)* }
            }
        }

        pub static ENTRIES: &[Entry] = &[
            $(Entry {
                key: $key,
                ty: <$ty as OptType>::NAME,
                doc: $doc,
                set: |o, v| {
                    o.$field = <$ty as OptType>::parse(v)?;
                    Ok(())
                },
                get: |o| <$ty as OptType>::show(&o.$field),
            },)*
        ];
    };
}

define_options! {
    gc_enabled: bool = true, "gc.enabled", "Run the garbage collector";
    gc_nursery_mb: usize = 24, "gc.nursery-mb", "Largest young generation size in MiB";
    gc_min_mb: usize = 32, "gc.min-mb", "Heap size in MiB before the first full collection";
    gc_nursery_min_mb: usize = 4, "gc.nursery-min-mb", "Smallest nursery in MiB; the nursery grows toward gc.nursery-mb while collection time is high";
    gc_prefault_mb: usize = 2, "gc.prefault-mb", "Heap MiB faulted in on a background thread ahead of allocation (0 disables)";
    gc_threads: usize = 0, "gc.threads", "Garbage collector worker threads (0 picks from the CPU count, at most 8)";
    gc_verify: bool = false, "gc.verify", "Check heap invariants after every collection (slow)";
    gc_verify_tick: bool = false, "gc.verify-tick", "Check heap invariants on every allocation tick (very slow)";

    lang_tail_calls: bool = false, "lang.tail-calls", "Proper tail calls in strict code (the interpreter runs them, the native tier cannot yet)";

    tier_enabled: bool = true, "tier.enabled", "Recompile hot functions while the program runs";
    tier_hot: usize = 300, "tier.hot", "Calls or loop iterations before a function is considered hot";
    tier_threads: Option<usize> = None, "tier.threads", "Background compiler threads";
    tier_big_ops: usize = 400, "tier.big-ops", "Bytecode length from which tier compiles run one at a time to bound compile memory (0 runs every compile in parallel)";
    tier_opt: String = "speed".to_string(), "tier.opt", "Optimization level of the hot-code compiler (none, speed, speed_and_size)";
    tier_regalloc: String = "backtracking".to_string(), "tier.regalloc", "Register allocator of the hot-code compiler (backtracking, single_pass)";
    regex_jit: bool = true, "regex.jit", "Compile hot regular expressions to native code";
    regex_jit_hot: usize = 8, "regex.jit-hot", "Executions of a regular expression before it is compiled to native code";
    regex_jit_work: usize = 2048, "regex.jit-work", "Interpreter steps per program instruction a regular expression must spend before it is compiled to native code";
    tier_fb_inline: bool = true, "tier.fallback-inline", "Inline calls to fallback functions in hot code";
    tier_max_insts: usize = 20000, "tier.max-insts", "Largest hot-code unit in IR instructions. Bigger units are retried without fallback inlining, then left on quick code";

    ssa_enabled: bool = false, "ssa.enabled", "Compile hot functions with the SSA optimising tier";
    ssa_backend: String = "b3".to_string(), "ssa.backend", "Code generator of the SSA optimising tier (b3)";
    ssa_hot: usize = 0, "ssa.hot", "Extra calls before the SSA tier replaces quick hot code (0 compiles SSA at the first hot-code compile)";
    ssa_force_exit: usize = 0, "ssa.force-exit", "Leave SSA code for the generic landing at every Nth check (testing)";
    ssa_verify: bool = false, "ssa.verify", "Verify the SSA graph after every pass";
    ssa_dump: Vec<String> = Vec::new(), "ssa.dump", "Print the SSA graph after these passes (all, build, rc and so on, separated by +)";
    ssa_off: Vec<String> = Vec::new(), "ssa.off", "SSA passes to skip (separated by +)";
    ssa_only: Vec<String> = Vec::new(), "ssa.only", "Compile only these functions with the SSA tier (names separated by +)";
    ssa_gvn: bool = true, "ssa.gvn", "Value-number pure nodes and heap checks and loads across dominating blocks in the ssa tier, then drop dead ones";
    ssa_preheader: bool = true, "ssa.preheader", "Give every ssa loop a single preheader block so invariant phis, checks and loads can leave the loop";
    ssa_licm: bool = true, "ssa.licm", "Hoist loop-invariant checks and loads in the ssa tier";
    ssa_osr: bool = true, "ssa.osr", "Enter the ssa tier at hot loop headers";
    r6_osr_exits: bool = false, "r6.osr-exits", "Turn R6 tier guards into B3 checks that leave through an OSR exit to the generic landing";
    r6_check_arith: bool = false, "r6.check-arith", "Use B3 CheckAdd, CheckSub and CheckMul for int32 arithmetic in the R6 tier (needs r6.osr-exits)";
    r6_ic_patchpoints: bool = false, "r6.ic-patchpoints", "Emit property get and put inline caches as B3 terminal patchpoints with out-of-line slow paths and exception successors";
    r6_cold_top: bool = true, "r6.cold-top", "Build the top-level script with compact generic paths outside its loops and skip inlining at its run-once call sites";
    tier_cold_split: bool = true, "tier.cold-split", "Emit blocks whose inline caches never ran as compact code when a hot unit is over the value budget";
    r6_max_values: usize = 60000, "r6.max-values", "Largest R6 procedure in values before it is re-emitted with compact paths outside loops, then fully compact";
    r6_frame_regs: bool = true, "r6.frame-regs", "Keep R6 tier frame cells in registers and write the frame only around helper calls, inline caches and exits";
    r6_forin_enum: bool = true, "r6.forin-enum", "Start for-in loops over plain objects from the property name enumerator cached on the shape, end them inline and read o[k] by the enumerator slot";
    r6_trust_types: bool = true, "r6.trust-types", "Skip R6 tier type guards the static plan or predictor marks as certain (a wrong prediction gives a wrong result instead of a bail)";
    r6_exit_count_for_flag: usize = 16, "r6.exit-flag", "Exits through one R6 OSR exit before the function is sent to its generic path on entry";
    ssa_dfg_int_range: bool = false, "ssa.dfg-int-range", "Run the ported DFG integer range optimization on the ssa graph";
    ssa_dfg_constant_folding: bool = true, "ssa.dfg-fold", "Run the ported DFG abstract-interpreter constant folding on the ssa graph";
    ssa_dfg_fold_branches: bool = true, "ssa.dfg-fold-branches", "Let DFG constant folding prove branch directions, skip infeasible edges and drop the dead side";
    ssa_dfg_cfg_simplification: bool = true, "ssa.dfg-cfg", "Run the ported DFG CFG simplification (merge straight-line blocks, turn same-target branches into jumps)";
    ssa_dfg_strength_reduction: bool = true, "ssa.dfg-strength", "Run the ported DFG strength reduction (arithmetic identities, reciprocal division, negated branches)";
    ssa_dfg_int_check_combining: bool = true, "ssa.dfg-int-check-combining", "Drop int add and sub range checks implied by an earlier dominating check on the same value with a wider constant";
    ssa_dfg_backwards_propagation: bool = true, "ssa.dfg-backwards-propagation", "Drop the negative-zero exit of int mul when no use can observe negative zero";
    ssa_dfg_licm: bool = true, "ssa.dfg-licm", "Use the ported DFG LICM (nested loops, pure arithmetic, clobberize heaps) instead of the ssa licm";
    ssa_dfg_cse: bool = true, "ssa.dfg-cse", "Use the ported DFG global CSE with clobberize heaps instead of the ssa gvn";
    ssa_dfg_sink: bool = false, "ssa.dfg-sink", "Run the ported DFG object allocation sinking (scalar-replace object, array and closure allocations, materialise them where they escape and at exits)";
    ssa_dfg_type_check_hoisting: bool = false, "ssa.dfg-type-check-hoisting", "Hoist loop-header shape checks on loop phis to the loop entry edges when every back edge already carries a checked value";
    ssa_int: bool = true, "ssa.int", "Speculate integral add, sub and mul in the ssa tier and keep integral values in integer registers";
    ssa_live: bool = true, "ssa.live", "Drop locals that are dead in bytecode from ssa phis and exit states";
    ssa_unreached: bool = true, "ssa.unreached", "Exit and reprofile at call sites that never ran when entering the ssa tier via osr";
    ssa_osr_exit_count_for_reoptimization: usize = 100, "ssa.reopt-exits", "Exits of ssa code before it is thrown away and recompiled, doubled per earlier recompile";
    ssa_osr_exit_count_for_reoptimization_from_loop: usize = 5, "ssa.reopt-exits-loop", "Exits of ssa code that is stuck in a loop before it is recompiled, doubled per earlier recompile";
    ssa_reoptimization_retry_counter_max: usize = 18, "ssa.reopt-retry-max", "Most recompiles counted for the exponential back-off of ssa thresholds";
    ssa_threshold_for_optimize_after_warm_up: usize = 1000, "ssa.warm-up", "Calls and loop ticks of quick code before an ssa recompile";
    ssa_threshold_for_optimize_after_long_warm_up: usize = 1000, "ssa.long-warm-up", "Calls and loop ticks after an ssa exit before a loop counts as stuck";
    ssa_threshold_for_optimize_soon: usize = 1000, "ssa.soon", "Calls and loop ticks before an ssa compile that was asked for soon";
    ssa_max_counts_between_checkpoints: usize = 1000, "ssa.checkpoint", "Most calls and loop ticks between two ssa threshold checks";
    ssa_loop_tick: usize = 100, "ssa.loop-tick", "Count added to the ssa recompile counter per 1024 loop iterations of landing code";
    ssa_high_cost_bytecode: usize = 10000, "ssa.high-cost", "Bytecode length from which ssa threshold checks are spaced further apart";
    ssa_spec: bool = true, "ssa.spec", "Let the ssa tier speculate on profile hints";
    ssa_landing_test: bool = false, "ssa.landing-test", "Run hot functions through the generic landing entry instead of quick code (testing)";

    opt_dce: bool = true, "opt.dce", "Remove unused top-level declarations from bundled modules";
    opt_adce: bool = false, "opt.adce", "Also remove exports no importer uses, across the whole module graph (assumes bundled modules are never looked up at run time, and implied by build.aot)";
    opt_adce_runtime: bool = true, "opt.adce-runtime", "Link only the built-ins and runtime modules the program can reach (off when the program uses eval, new Function or a with statement, unless built with --aot or runtime.eval=off)";
    opt_inline: bool = true, "opt.inline", "Inline small functions";
    opt_selfhost: bool = false, "opt.selfhost", "Compile self-hosted built-ins (Array callback methods) into the program";
    opt_tni: bool = true, "opt.tni", "Call typed native entries of known built-ins directly from compiled code";
    opt_escape: bool = true, "opt.escape-analysis", "Remove allocations that never escape";
    opt_hof: bool = true, "opt.hof", "Inline map/filter/reduce and friends into loops";
    opt_hof_kernels: bool = true, "opt.hof-kernels", "Run numeric map/filter callbacks as vector kernels";
    opt_vectorize: bool = true, "opt.vectorize", "Run simple numeric loops as vector kernels";
    opt_guard_memo: bool = true, "opt.guard-memo", "Cache array length guards across loop iterations";
    opt_object_memo: bool = true, "opt.object-memo", "Cache object shape guards across loop iterations";
    opt_inline_alloc: bool = true, "opt.inline-alloc", "Allocate objects inline in native code";
    opt_lazy_env: bool = true, "opt.lazy-env", "Allocate closure environments only when a capturing closure is created";
    opt_forof_pair: bool = true, "opt.forof-pair", "Step Map and Set entries for-of loops with [k, v] bindings without allocating pairs";
    opt_reg_scopes: bool = true, "opt.reg-scopes", "Keep block scopes without closures in registers inside functions that use environments";
    opt_field_cache: bool = true, "opt.field-cache", "Cache field slot lookups across loop iterations";
    opt_integral_index: bool = true, "opt.integral-index", "Skip exactness checks for provably integer indexes";
    opt_int_typing: bool = false, "opt.int-typing", "Keep provably integer locals in integer registers";
    opt_int_useful: bool = true, "opt.int-useful", "Only keep locals in integer registers when they feed indexes, bitwise ops, remainders or array stores";
    opt_live_bails: bool = true, "opt.live-bails", "Only carry locals that are still live into the fallback code at speculation exits";
    opt_elem_cond: bool = true, "opt.elem-cond", "Test array elements used as conditions without boxing them";
    opt_int_elems: bool = true, "opt.int-elems", "Speculate that locals assigned from array elements hold integers when integer typing is on";
    opt_lto: Option<String> = None, "opt.lto", "Whole-program mode override (off, thin, aggressive)";
    opt_typed_elems: bool = true, "opt.typed-elems", "Inline typed-array element reads and writes";
    opt_predict: bool = true, "opt.predict", "Use the ahead-of-time type and shape predictor";
    opt_poly_inline: bool = true, "opt.poly-inline", "Probe polymorphic property caches and call accessors inline in native code";
    opt_access_cases: bool = true, "opt.access-cases", "Compile property sites with a few cached shapes as an inline shape switch of access cases (own, prototype, getter, miss, has) taken from tier-up feedback";
    opt_instanceof_inline: bool = true, "opt.instanceof-inline", "Answer instanceof inline by checking the cached constructor and walking the prototype chain in native code";
    opt_arg_elim: bool = true, "opt.arg-elim", "Read non-escaping arguments and rest parameters from the frame and forward them to calls without allocating";
    opt_call_link: bool = true, "opt.call-link", "Call any closure of a compiled function directly from call sites";
    opt_facts: bool = true, "opt.facts", "Run the whole-program fact analysis (call graph, argument and return types, constant bindings)";
    opt_fast: bool = true, "opt.fast", "Use the native code tier";
    opt_fast_max: usize = usize::MAX, "opt.fast-max", "Compile at most this many functions natively";
    opt_fast_skip: Vec<String> = Vec::new(), "opt.fast-skip", "Functions to leave out of the native tier (names separated by +)";

    stack_frames: bool = true, "stack.frames", "Keep frame pointers and position tables in compiled code so Error.stack lists the call chain";

    debug_verify: bool = false, "debug.verify", "Verify bytecode after compilation";
    debug_dump: Vec<String> = Vec::new(), "debug.dump", "Print compiler stages: ops, ir, asm (separated by +)";
    debug_leak_check: bool = false, "debug.leak-check", "Report objects still alive at exit";
    debug_profile: bool = false, "debug.profile", "Sample the program and print a profile at exit";
    debug_profile_callers: bool = false, "debug.profile-callers", "Attribute profile samples to callers";
    debug_profile_tier: bool = false, "debug.profile-tier", "Sample the background compiler threads instead of the main thread";
    debug_profile_chain: Option<String> = None, "debug.profile-chain", "Print the call chains of samples whose leaf function name contains this text";
    debug_profile_dump: Option<String> = None, "debug.profile-dump", "Write raw profile data with this path prefix";
    debug_link: bool = false, "debug.link-symbols", "Keep debug symbols in the linked executable";

    log_filter: String = "warn".to_string(), "log.filter", "Log levels, e.g. `info` or `warn,tier=debug,gc=trace`";
    log_format: String = "pretty".to_string(), "log.format", "Log format: pretty or json";
    log_color: String = "auto".to_string(), "log.color", "Colored output: auto, always or never";

    crash_report: Option<String> = None, "crash.report", "Write a full crash report to this path (`auto` picks a name)";
    crash_backtrace: bool = false, "crash.backtrace", "Print a backtrace in crash output (reports always include one)";
    crash_trace: bool = false, "crash.trace", "Install the native fault handler that prints a trace on access violations";

    build_rt_lib: Option<String> = None, "build.rt-lib", "Path to the typed runtime library";
    build_dynrt_lib: Option<String> = None, "build.dynrt-lib", "Path to the dynamic runtime library";
    build_compact: String = "deps".to_string(), "build.compact", "Functions compiled to compact native code that calls shared helpers instead of inline fast paths: none, deps (dependency packages and built-in modules) or all";
    build_compact_opt: bool = false, "build.compact-opt", "Run the optimizing code generator passes on compact functions";
    build_merge_returns: bool = true, "build.merge-returns", "Share one function epilogue between all returns of compact functions";
    build_near_calls: bool = true, "build.near-calls", "Call runtime helpers with direct relative calls in built executables";
    build_egraph: bool = true, "build.egraph", "Rewrite pure integer arithmetic with equality saturation in the B3 backend at optimization level 2 and above";
    build_aot: bool = false, "build.aot", "Ahead-of-time only: no eval or new Function and no in-process native tier (same as runtime.eval=off and runtime.jit=off)";

    runtime_features: Vec<String> = Vec::new(), "runtime.features", "Runtime modules to link even when the program does not use them (tls, sqlite, compress, password, pubcrypto, ffi, wasm, bundler, intl or ui, separated by +)";
    runtime_eval: bool = true, "runtime.eval", "Link the JavaScript front end so eval, new Function and runtime module loading work";
    runtime_jit: bool = true, "runtime.jit", "Link the in-process native tier that recompiles hot functions";
}

impl Options {
    pub fn set(&mut self, key: &str, val: &str) -> Result<(), String> {
        let (key, val) = if let Some(k) = key.strip_prefix("no-") { (k, "off") } else { (key, val) };
        match ENTRIES.iter().find(|e| e.key == key) {
            Some(e) => (e.set)(self, val).map_err(|m| format!("{key}: {m}")),
            None => Err(unknown(key)),
        }
    }

    pub fn apply(&mut self, list: &str) -> Result<(), String> {
        for part in list.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            match part.split_once('=') {
                Some((k, v)) => self.set(k.trim(), v.trim())?,
                None => self.set(part, "")?,
            }
        }
        Ok(())
    }

    pub fn value(&self, key: &str) -> Option<String> {
        ENTRIES.iter().find(|e| e.key == key).map(|e| (e.get)(self))
    }

    pub fn dumps(&self, what: &str) -> bool {
        self.debug_dump.iter().any(|d| d == what)
    }

    pub fn baked(&self) -> String {
        let d = Options::default();
        ENTRIES
            .iter()
            .filter(|e| (e.get)(self) != (e.get)(&d) && !e.key.starts_with("build."))
            .map(|e| {
                let v = (e.get)(self);
                format!("{}={}", e.key, if v == "unlimited" { usize::MAX.to_string() } else { v })
            })
            .collect::<Vec<_>>()
            .join(",")
    }
}

fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i];
        for j in 1..=b.len() {
            let c = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur.push((prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + c));
        }
        prev = cur;
    }
    prev[b.len()]
}

pub fn unknown(key: &str) -> String {
    let best = ENTRIES.iter().map(|e| (distance(key, e.key), e.key)).min();
    match best {
        Some((d, k)) if d <= 3 || k.contains(key) => format!("unknown option `{key}`, did you mean `{k}`?"),
        _ => format!("unknown option `{key}`"),
    }
}

static OPTIONS: OnceLock<Options> = OnceLock::new();

pub fn init(o: Options) -> bool {
    OPTIONS.set(o).is_ok()
}

pub fn get() -> &'static Options {
    OPTIONS.get_or_init(|| {
        let mut o = Options::default();
        if let Ok(v) = std::env::var("OVERTURE_OPTIONS") {
            if let Err(e) = o.apply(&v) {
                eprintln!("overture: ignoring OVERTURE_OPTIONS: {e}");
            }
        }
        o
    })
}
