use super::plan::{resolve, Plan, FN_SID};
use crate::b3emit::cl::ir::condcodes::{FloatCC, IntCC};
use crate::b3emit::cl::ir::{
    self, types, AbiParam, FuncRef, InstBuilder, MemFlagsData, Signature, StackSlot, StackSlotData, StackSlotKind,
    TrapCode, Value,
};
use crate::b3emit::cl::isa::CallConv;
use crate::b3emit::cl::frontend::{FunctionBuilder, Variable};
use overture_engine::bytecode::{FuncCode, Op};
use std::collections::HashMap;

mod alloc;
mod envalloc;
pub(crate) mod heap;
mod args;
mod calls;
mod cmp;
mod gbind;
mod ic;
mod poly;
mod int;
mod tni;
mod hoist;
mod exits;
mod ic_patch;
pub mod osr_exit;
pub mod cl;
pub mod define;
pub mod backend;
pub mod rt;
pub mod unwind;

const TRUSTED: MemFlagsData = MemFlagsData::trusted();
const VSZ: i32 = 8;

pub fn fast_sig(cc: CallConv) -> Signature {
    let mut s = Signature::new(cc);
    s.params.push(AbiParam::new(types::I64));
    s.params.push(AbiParam::new(types::I64));
    s.params.push(AbiParam::new(types::I64));
    s.params.push(AbiParam::new(types::I32));
    s.params.push(AbiParam::new(types::I64));
    s.returns.push(AbiParam::new(types::I32));
    s
}

pub fn nfast_sig(cc: CallConv) -> Signature {
    let mut s = fast_sig(cc);
    s.params.push(AbiParam::new(types::I64));
    s
}

pub fn osr_sig(cc: CallConv) -> Signature {
    let mut s = fast_sig(cc);
    s.params.push(AbiParam::new(types::I64));
    s.params.push(AbiParam::new(types::I64));
    s
}

pub fn landing_sig(cc: CallConv) -> Signature {
    let mut s = osr_sig(cc);
    s.params.push(AbiParam::new(types::I32));
    s
}

pub fn num_sig(cc: CallConv, k: usize) -> Signature {
    let mut s = Signature::new(cc);
    for _ in 0..4 {
        s.params.push(AbiParam::new(types::I64));
    }
    for _ in 0..k {
        s.params.push(AbiParam::new(types::F64));
    }
    s.returns.push(AbiParam::new(types::F64));
    s
}

pub fn pure_sig(cc: CallConv, k: usize) -> Signature {
    let mut s = Signature::new(cc);
    s.params.push(AbiParam::new(types::I64));
    for _ in 0..k {
        s.params.push(AbiParam::new(types::F64));
    }
    s.returns.push(AbiParam::new(types::F64));
    s
}

#[derive(Clone, Copy)]
enum Opd {
    Num(Value),
    Int(Value),
    Bool(Value),
    Mem,
    Ref(usize, Value),
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Exp,
    And,
    Or,
    Xor,
    Shl,
    Shr,
    UShr,
}

impl Kind {
    fn code(self) -> i64 {
        match self {
            Kind::Add => 0,
            Kind::Sub => 1,
            Kind::Mul => 2,
            Kind::Div => 3,
            Kind::Mod => 4,
            Kind::Exp => 5,
            Kind::And => 6,
            Kind::Or => 7,
            Kind::Xor => 8,
            Kind::Shl => 9,
            Kind::Shr => 10,
            Kind::UShr => 11,
        }
    }
    fn is_bit(self) -> bool {
        matches!(self, Kind::And | Kind::Or | Kind::Xor | Kind::Shl | Kind::Shr | Kind::UShr)
    }
    fn has_fast(self) -> bool {
        !matches!(self, Kind::Exp)
    }
}

pub struct Emitter<'a, 'b> {
    pub b: FunctionBuilder<'b>,
    pub code: &'a FuncCode,
    pub plan: &'a Plan,
    pub hrefs: HashMap<&'static str, FuncRef>,
    vm: Value,
    ctx: Value,
    args: Value,
    argc: Value,
    out: Value,
    ss: StackSlot,
    mem_of: Vec<Option<usize>>,
    var_of: Vec<Option<Variable>>,
    stack_base: usize,
    exc_idx: usize,
    total: usize,
    budget: Variable,
    ctx_ss: StackSlot,
    cc: CallConv,
    blocks: HashMap<usize, ir::Block>,
    unwind: ir::Block,
    unwind_exit: ir::Block,
    pads: Vec<(usize, ir::Block)>,
    stack: Vec<Opd>,
    terminated: bool,
    gen_ss: Option<StackSlot>,
    call_sites: Option<Pool>,
    global_sites: Option<Pool>,
    prop_sites: Option<Pool>,
    hot_site: Option<ir::GlobalValue>,
    prof_site: Option<ir::GlobalValue>,
    inline_codes: Option<Vec<usize>>,
    fb: Option<std::sync::Arc<crate::Feedback>>,
    accs: HashMap<usize, Vec<overture_engine::poly_ic::AccEnt>>,
    pub tier2: bool,
    pub compact: bool,
    pub compact_mask: Option<Vec<bool>>,
    undef: Option<Value>,
    pub trace_pcs: bool,
    pred: Option<std::rc::Rc<crate::predict::FnPred>>,
    shape_tab: Option<ir::GlobalValue>,
    osr_pc: Option<usize>,
    osr_frame: Value,
    osr_xfer: Value,
    osr_ss: Option<StackSlot>,
    osr_list: Vec<usize>,
    known: HashMap<usize, (u64, Value)>,
    wchk: std::collections::HashSet<usize>,
    fwd: HashMap<(usize, u32), Fwd>,
    tdz_ok: std::collections::HashSet<usize>,
    clean: std::collections::HashSet<usize>,
    pub(super) hof_skip: Option<u32>,
    skip_to: Option<usize>,
    fused_join: Option<usize>,
    math_fused: Option<usize>,
    cold: u32,
    env_ovr: Option<Value>,
    ovr_vars: HashMap<u32, Variable>,
    hold_slots: HashMap<u32, StackSlot>,
    ctx_code: Option<usize>,
    osr_map: Option<OsrMap>,
    layout: Option<overture_engine::layout::Layout>,
    alloc: alloc::AllocState,
    skip: Option<usize>,
    env_mode: bool,
    cur_env: Variable,
    try_env: HashMap<usize, Variable>,
    synth: Option<Op>,
    landing: Option<Vec<usize>>,
    land_cell: Option<usize>,
    land_pc: Value,
    env_ss: StackSlot,
    spec: bool,
    var_g: Vec<Option<Variable>>,
    var_s: Vec<Option<Variable>>,
    ivar: Vec<Option<Variable>>,
    has_ints: bool,
    in_select: bool,
    gmap: HashMap<usize, ir::Block>,
    fmap: HashMap<usize, ir::Block>,
    fpads: HashMap<usize, (ir::Block, Vec<u64>)>,
    da: Vec<u64>,
    cur_pc: usize,
    memo: HashMap<(u8, usize), Site>,
    flag_site: Option<ir::GlobalValue>,
    bails: usize,
    inline_refs: Vec<FuncRef>,
    lenmemo: HashMap<usize, (Variable, Variable)>,
    objmemo: HashMap<usize, ObjMemo>,
    cgmemo: HashMap<(usize, u32), Variable>,
    mathmemo: HashMap<(u64, u32, u64), Variable>,
    elmemo: HashMap<usize, (Variable, Variable)>,
    pmemo: HashMap<usize, (Variable, Variable, Variable)>,
    hmemo: HashMap<(usize, u32), hoist::HasMemo>,
    loop_latch: HashMap<usize, usize>,
    elem_ref: Option<usize>,
    memo_ready: std::collections::HashSet<usize>,
    math_shapes: Vec<u64>,
    fcache: HashMap<(usize, Vec<u16>), FieldMemo>,
    evc: HashMap<(u32, u32, u32), (Variable, Variable, Variable)>,
    evkey: Option<(u32, u32, u32)>,
    undef_at: Option<usize>,
    cur_ref: Option<usize>,
    num_arity: Option<usize>,
    num_params: Vec<Value>,
    args_ss: Option<StackSlot>,
    argelim: Option<crate::argelim::ArgElim>,
    pure_self: Option<FuncRef>,
    pure_target: Option<FuncRef>,
    pure_fail: bool,
    tjoin: HashMap<usize, (ir::Block, Value, u8)>,
    jump_preds: Vec<u32>,
    jfwd: Vec<bool>,
    tgen: std::collections::HashSet<usize>,
    no_tjoin: bool,
    ret_idx: Option<usize>,
    resumable: bool,
    co: Option<Variable>,
    susp: Vec<usize>,
    tries: Vec<usize>,
    pads_done: Vec<(usize, ir::Block)>,
    gpads: Vec<(usize, ir::Block)>,
    dloop: HashMap<usize, ir::Block>,
    forin_vars: HashMap<usize, Variable>,
    co_spill: Vec<(usize, usize)>,
    exits: exits::ExitState,
}

#[derive(Clone, Copy)]
struct Fwd {
    shape: u64,
    x: Value,
    wok: bool,
}

#[derive(Clone, Copy)]
struct FieldMemo {
    valid: Variable,
    slot: Variable,
}

#[derive(Clone, Copy)]
struct ObjMemo {
    valid: Variable,
    vp: Variable,
    sh: Variable,
}

#[derive(Clone, Copy)]
pub(crate) enum Site {
    Gv(ir::GlobalValue),
    GvOff(ir::GlobalValue, i32),
    Addr(i64),
}

pub use crate::emit::OsrMap;

pub enum Pool {
    Packed(ir::GlobalValue, i32),
    Addrs(Vec<usize>),
}

impl Pool {
    fn at(&self, rank: usize, what: &str) -> Site {
        match self {
            Pool::Packed(gv, stride) => Site::GvOff(*gv, rank as i32 * *stride),
            Pool::Addrs(v) => Site::Addr(*v.get(rank).unwrap_or_else(|| panic!("{what} site data exhausted")) as i64),
        }
    }
}

impl<'a, 'b> Emitter<'a, 'b> {
    pub fn new(b: FunctionBuilder<'b>, code: &'a FuncCode, plan: &'a Plan, hrefs: HashMap<&'static str, FuncRef>) -> Self {
        let dummy = Value::from_u32(0);
        let mut mem_of = vec![None; plan.locals.len()];
        let mut nmem = 0;
        let resumable = crate::plan::resumable(code);
        let mut co_spill = Vec::new();
        if resumable && !plan.env_mode {
            for i in 0..plan.locals.len() {
                if plan.num_class[i] {
                    co_spill.push((i, i));
                } else {
                    mem_of[i] = Some(i);
                }
            }
            nmem = plan.locals.len();
        } else {
            for i in 0..plan.locals.len() {
                if plan.in_mem(i) {
                    mem_of[i] = Some(nmem);
                    nmem += 1;
                }
            }
        }
        let has_stash = resumable || code.ops.iter().any(|o| matches!(o, Op::StashRet | Op::UnstashRet));
        let ret_idx = has_stash.then_some(nmem + plan.max_depth + 1);
        let total = nmem + plan.max_depth + 1 + has_stash as usize;
        let mut b = b;
        let nxfer = plan.num_class.iter().filter(|c| **c).count();
        let ss = b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, ((total + nxfer) as u32) * VSZ as u32, 3));
        let ctx_ss = b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 48, 3));
        let unwind = b.create_block();
        b.set_cold_block(unwind);
        let budget = b.declare_var(types::I32);
        let cur_env = b.declare_var(types::I64);
        let env_ss = b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 16, 3));
        let gen_ss = if code.ops.iter().any(|o| crate::plan::generic_effect(o).is_some()) {
            Some(b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, overture_engine::fast::GEN_FRAME_SIZE as u32, 3)))
        } else {
            None
        };
        let osr_list: Vec<usize> = (0..plan.locals.len()).filter(|l| plan.num_class[*l]).collect();
        let has_loop = code.ops.iter().enumerate().any(|(pc, o)| matches!(o, Op::Jump(t) if *t as usize <= pc));
        let osr_ss = if has_loop {
            Some(b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, (osr_list.len().max(1) as u32) * 8, 3)))
        } else {
            None
        };
        Emitter {
            b,
            code,
            plan,
            hrefs,
            vm: dummy,
            ctx: dummy,
            args: dummy,
            argc: dummy,
            out: dummy,
            ss,
            mem_of,
            var_of: vec![None; plan.locals.len()],
            stack_base: nmem,
            exc_idx: nmem + plan.max_depth,
            total,
            budget,
            ctx_ss,
            cc: CallConv::SystemV,
            blocks: HashMap::new(),
            unwind,
            unwind_exit: unwind,
            pads: Vec::new(),
            stack: Vec::new(),
            terminated: false,
            gen_ss,
            call_sites: None,
            global_sites: None,
            prop_sites: None,
            hot_site: None,
            prof_site: None,
            inline_codes: None,
            fb: None,
            accs: HashMap::new(),
            tier2: false,
            compact: false,
            compact_mask: None,
            undef: None,
            trace_pcs: super::pcmap::enabled(),
            pred: None,
            shape_tab: None,
            osr_pc: None,
            osr_frame: dummy,
            osr_xfer: dummy,
            osr_ss,
            osr_list,
            known: HashMap::new(),
            wchk: std::collections::HashSet::new(),
            fwd: HashMap::new(),
            tdz_ok: std::collections::HashSet::new(),
            clean: std::collections::HashSet::new(),
            hof_skip: None,
            skip_to: None,
            fused_join: None,
            math_fused: None,
            cold: 0,
            env_ovr: None,
            ovr_vars: HashMap::new(),
            hold_slots: HashMap::new(),
            ctx_code: None,
            osr_map: None,
            layout: None,
            alloc: alloc::AllocState::default(),
            skip: None,
            env_mode: plan.env_mode,
            cur_env,
            try_env: HashMap::new(),
            synth: None,
            landing: None,
            land_cell: None,
            land_pc: dummy,
            env_ss,
            spec: false,
            var_g: Vec::new(),
            var_s: Vec::new(),
            ivar: Vec::new(),
            has_ints: false,
            in_select: false,
            gmap: HashMap::new(),
            fmap: HashMap::new(),
            fpads: HashMap::new(),
            da: Vec::new(),
            cur_pc: 0,
            memo: HashMap::new(),
            flag_site: None,
            bails: 0,
            inline_refs: Vec::new(),
            lenmemo: HashMap::new(),
            objmemo: HashMap::new(),
            cgmemo: HashMap::new(),
            mathmemo: HashMap::new(),
            elmemo: HashMap::new(),
            pmemo: HashMap::new(),
            hmemo: HashMap::new(),
            loop_latch: HashMap::new(),
            elem_ref: None,
            memo_ready: std::collections::HashSet::new(),
            math_shapes: Vec::new(),
            fcache: HashMap::new(),
            evc: HashMap::new(),
            evkey: None,
            undef_at: None,
            cur_ref: None,
            num_arity: None,
            num_params: Vec::new(),
            args_ss: None,
            argelim: None,
            pure_self: None,
            pure_target: None,
            pure_fail: false,
            tjoin: HashMap::new(),
            jump_preds: Vec::new(),
            jfwd: Vec::new(),
            tgen: Default::default(),
            no_tjoin: false,
            ret_idx,
            resumable,
            co: None,
            susp: Vec::new(),
            tries: Vec::new(),
            pads_done: Vec::new(),
            gpads: Vec::new(),
            dloop: HashMap::new(),
            forin_vars: HashMap::new(),
            co_spill,
            exits: exits::ExitState::default(),
        }
    }

    pub fn set_numeric(&mut self, k: usize) {
        self.num_arity = Some(k);
    }

    pub fn set_pure_self(&mut self, f: FuncRef) {
        self.pure_self = Some(f);
    }

    pub fn set_pure_target(&mut self, f: FuncRef) {
        self.pure_target = Some(f);
    }

    fn pure_trap_unless(&mut self, ok: Value) {
        self.b.trap_unless(ok, TrapCode::unwrap_user(4));
    }

    fn pure_f64(&mut self, i: usize) -> Value {
        match self.stack[i] {
            Opd::Num(x) => x,
            Opd::Mem => {
                let a = self.pos(i);
                let t = self.tag_eq(a, 3);
                self.pure_trap_unless(t);
                self.unbox_num(a)
            }
            _ => {
                self.pure_fail = true;
                self.b.ins().f64const(0.0)
            }
        }
    }

    fn pure_call(&mut self, argc: u32) {
        let n = self.stack.len();
        let base = n - (argc as usize + 2);
        let mut args = Vec::new();
        for i in base + 2..n {
            let x = self.pure_f64(i);
            args.push(x);
        }
        let Some(me) = self.pure_self else { return };
        let vm = self.vm;
        let sp = self.b.ins().get_stack_pointer(types::I64);
        let lim = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_STACK_LIMIT);
        let room = self.b.ins().icmp(IntCC::UnsignedGreaterThan, sp, lim);
        let go = self.blk();
        let ovf = self.blk();
        self.b.set_cold_block(ovf);
        self.b.ins().brif(room, go, &[], ovf, &[]);
        self.b.switch_to_block(ovf);
        let r = self.hrefs["ov_f_overflow"];
        self.b.ins().call(r, &[vm]);
        let z = self.b.ins().f64const(0.0);
        self.b.ins().return_(&[z]);
        self.b.switch_to_block(go);
        let mut cargs = vec![vm];
        cargs.extend(args);
        let c = self.b.ins().call(me, &cargs);
        let res = self.b.inst_results(c)[0];
        let fl = self.b.ins().load(types::I8, TRUSTED, vm, overture_engine::fast::VM_NFLAG);
        let prop = self.blk();
        let cont = self.blk();
        self.b.ins().brif(fl, prop, &[], cont, &[]);
        self.b.switch_to_block(prop);
        let z = self.b.ins().f64const(0.0);
        self.b.ins().return_(&[z]);
        self.b.switch_to_block(cont);
        self.stack.truncate(base);
        self.stack.push(Opd::Num(res));
    }

    fn emit_pure_dispatch(&mut self, target: FuncRef, fobj: Value) {
        let Some(l) = self.layout else { return };
        let Some(gpc) = self.code.ops.iter().position(|o| matches!(o, Op::GetGlobal(_))) else { return };
        let saved = self.cur_pc;
        self.cur_pc = gpc;
        let cache = self.site(false);
        self.cur_pc = saved;
        let vm = self.vm;
        let slot = self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::GC_SLOT);
        let nz = self.b.ins().icmp_imm(IntCC::NotEqual, slot, 0);
        let g = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_GLOBAL);
        let g = self.obj_ptr(g);
        let gg = self.b.ins().load(types::I32, TRUSTED, g, l.gen as i32);
        let cg = self.b.ins().load(types::I32, TRUSTED, cache, overture_engine::fast::GC_GEN);
        let e1 = self.b.ins().icmp(IntCC::Equal, gg, cg);
        let ep = self.b.ins().load(types::I32, TRUSTED, vm, overture_engine::fast::VM_EPOCH);
        let cep = self.b.ins().load(types::I32, TRUSTED, cache, overture_engine::fast::GC_EPOCH);
        let e2 = self.b.ins().icmp(IntCC::Equal, ep, cep);
        let rl = self.b.ins().load(types::I32, TRUSTED, vm, overture_engine::fast::VM_REALM);
        let crl = self.b.ins().load(types::I32, TRUSTED, cache, overture_engine::fast::GC_REALM);
        let e3 = self.b.ins().icmp(IntCC::Equal, rl, crl);
        let a1 = self.b.ins().band(e1, e2);
        let a2 = self.b.ins().band(a1, e3);
        let ok = self.b.ins().band(a2, nz);
        let c1 = self.blk();
        let reg = self.blk();
        self.b.ins().brif(ok, c1, &[], reg, &[]);
        self.b.switch_to_block(c1);
        let payload = self.b.ins().load(types::I64, TRUSTED, slot, 0);
        let ok2 = self.b.ins().icmp(IntCC::Equal, payload, fobj);
        let pb = self.blk();
        self.b.ins().brif(ok2, pb, &[], reg, &[]);
        self.b.switch_to_block(pb);
        let mut cargs = vec![vm];
        cargs.extend(self.num_params.iter().copied());
        let c = self.b.ins().call(target, &cargs);
        let r = self.b.inst_results(c)[0];
        self.b.ins().return_(&[r]);
        self.b.switch_to_block(reg);
    }

    pub fn run_pure(mut self, frontend: crate::b3emit::cl::isa::TargetFrontendConfig) -> bool {
        self.cc = frontend.default_call_conv;
        let n = self.code.ops.len();
        let entry = self.blk();
        self.b.append_block_params_for_function_params(entry);
        let mut smap = HashMap::new();
        for pc in 0..n {
            if self.plan.leaders[pc] && self.plan.depth[pc] >= 0 {
                let sb = self.blk();
                smap.insert(pc, sb);
            }
        }
        self.b.switch_to_block(entry);
        let p = self.b.block_params(entry).to_vec();
        self.vm = p[0];
        self.ctx = p[0];
        self.args = p[0];
        self.out = p[0];
        self.argc = self.iconst32(0);
        self.num_params = p[1..].to_vec();
        self.var_g = vec![None; self.plan.locals.len()];
        self.var_s = vec![None; self.plan.locals.len()];
        for i in 0..self.plan.locals.len() {
            if self.plan.num_class[i] || self.plan.spec_class[i] {
                let v = self.b.declare_var(types::F64);
                self.var_s[i] = Some(v);
                let z = self.b.ins().f64const(0.0);
                self.b.def_var(v, z);
            }
        }
        self.declare_ints();
        let bud = self.iconst32(1024);
        self.b.def_var(self.budget, bud);
        let zero_env = self.b.ins().iconst(types::I64, 0);
        self.b.def_var(self.cur_env, zero_env);
        let s0 = smap[&0];
        self.b.ins().jump(s0, &[]);
        self.terminated = true;
        self.spec = true;
        self.var_of = self.var_s.clone();
        self.blocks = smap;
        self.emit_body();
        self.b.switch_to_block(self.unwind_exit);
        self.b.ins().trap(TrapCode::unwrap_user(5));
        let pending: Vec<ir::Block> = self.gmap.values().copied().collect();
        for blk in pending {
            self.b.switch_to_block(blk);
            self.b.ins().trap(TrapCode::unwrap_user(6));
        }
        self.b.seal_all_blocks();
        self.b.finalize(frontend);
        !self.pure_fail
    }

    fn fill_args(&mut self) {
        for i in 0..self.num_params.len() {
            let a = self.b.ins().iadd_imm_s(self.args, (i as i64) * VSZ as i64);
            let x = self.num_params[i];
            self.box_num(a, x);
        }
    }

    pub fn set_inline_targets(&mut self, refs: Vec<FuncRef>) {
        self.inline_refs = refs;
    }

    fn spill_operand(&mut self, i: usize) {
        match self.stack[i] {
            Opd::Mem => {}
            Opd::Num(x) => {
                let a = self.pos(i);
                self.box_num(a, x);
            }
            Opd::Int(x) => {
                let a = self.pos(i);
                self.box_int(a, x);
            }
            Opd::Bool(x) => {
                let a = self.pos(i);
                self.store_bool(a, x);
            }
            Opd::Ref(_, src) => {
                let a = self.pos(i);
                self.copy_or_clone(a, src);
            }
        }
    }

    fn guard_call_prep(&mut self, argc: u32) -> Option<usize> {
        let base = self.stack.len() - (argc as usize + 2);
        let src = if let Opd::Ref(l, _) = self.stack[base] { Some(l) } else { None };
        if !matches!(self.stack[base], Opd::Ref(..)) {
            self.materialize(base);
        }
        self.materialize(base + 1);
        src
    }

    fn guard_call_ok(&mut self, tidx: u32, argc: u32, tgt: u32) -> (Value, Value) {
        let base = self.stack.len() - (argc as usize + 2);
        let a = self.operand_addr(base);
        let saved = self.cur_pc;
        self.cur_pc = tgt as usize;
        let cache = self.site(true);
        self.cur_pc = saved;
        let vm = self.vm;
        let tag = self.load_tag(a);
        let isobj = self.tag_cmp(tag, 7);
        let payload = self.b.ins().load(types::I64, TRUSTED, a, 0);
        let cobj = self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::CC_OBJ);
        let same = self.b.ins().icmp(IntCC::Equal, payload, cobj);
        let realm = self.b.ins().load(types::I32, TRUSTED, vm, overture_engine::fast::VM_REALM);
        let crealm = self.b.ins().load(types::I32, TRUSTED, cache, overture_engine::fast::CC_REALM);
        let sr = self.b.ins().icmp(IntCC::Equal, realm, crealm);
        let sf = if let Some(codes) = &self.inline_codes {
            let cc = self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::CC_CODE);
            let want = self.b.ins().iconst(types::I64, codes[tidx as usize] as i64);
            self.b.ins().icmp(IntCC::Equal, cc, want)
        } else {
            let ff = self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::CC_FF);
            let fref = self.inline_refs[tidx as usize];
            let want = self.b.ins().func_addr(types::I64, fref);
            self.b.ins().icmp(IntCC::Equal, ff, want)
        };
        let c1 = self.b.ins().band(isobj, same);
        let c2 = self.b.ins().band(sr, sf);
        (self.b.ins().band(c1, c2), cache)
    }

    fn guard_call_branch(&mut self, tidx: u32, argc: u32, tgt: u32, stub: ir::Block, fill: Option<ir::Block>) {
        let src = self.guard_call_prep(argc);
        let memo = if self.spec { src.and_then(|l| self.cgmemo.get(&(l, tidx)).copied()) } else { None };
        let cont = self.blk();
        if let Some(mv) = memo {
            let v = self.b.use_var(mv);
            let chk = self.blk();
            self.b.ins().brif(v, cont, &[], chk, &[]);
            self.b.switch_to_block(chk);
        }
        let (ok, cache) = self.guard_call_ok(tidx, argc, tgt);
        let pass = self.blk();
        let linked = self.inline_codes.is_some() && self.can_link();
        if linked {
            let other = self.blk();
            self.b.ins().brif(ok, pass, &[], other, &[]);
            self.b.switch_to_block(other);
            let base = self.stack.len() - (argc as usize + 2);
            let a = self.operand_addr(base);
            let want = self.inline_codes.as_ref().unwrap()[tidx as usize];
            let lp = self.guard_call_link(a, want, stub);
            let vh = self.blk();
            self.b.append_block_param(vh, types::I64);
            self.b.append_block_param(vh, types::I64);
            self.b.ins().jump(vh, &[lp.0.into(), lp.1.into()]);
            self.b.switch_to_block(pass);
            let ep = self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::CC_ENV);
            let callee = self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::CC_OBJ);
            self.b.ins().jump(vh, &[ep.into(), callee.into()]);
            self.b.switch_to_block(vh);
            let (ep, callee) = (self.b.block_params(vh)[0], self.b.block_params(vh)[1]);
            self.guard_call_env_at(tidx, ep, callee);
        } else {
            self.b.ins().brif(ok, pass, &[], stub, &[]);
        }
        if let Some(slow) = fill {
            let cur = self.b.current_block().unwrap();
            self.b.switch_to_block(stub);
            for i in 0..self.stack.len() {
                self.spill_operand(i);
            }
            self.b.ins().jump(slow, &[]);
            if linked {
                self.b.switch_to_block(cur);
            }
        }
        if !linked {
            self.b.switch_to_block(pass);
            self.guard_call_env(tidx, cache);
        }
        if let Some(mv) = memo {
            let one = self.b.ins().iconst(types::I8, 1);
            self.b.def_var(mv, one);
        }
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }

    fn guard_call_env(&mut self, tidx: u32, cache: Value) {
        if self.inline_codes.is_some() || self.code.ops.iter().any(|o| matches!(o, Op::GetVarEnv(t, ..) | Op::SetVarEnv(t, ..) if *t == tidx)) {
            let ep = self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::CC_ENV);
            let callee = self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::CC_OBJ);
            self.guard_call_env_at(tidx, ep, callee);
        }
    }

    fn guard_call_env_at(&mut self, tidx: u32, ep: Value, callee: Value) {
        let hold = self.hold_slot(tidx);
        let ha = self.b.ins().stack_addr(types::I64, hold, 0);
        self.b.ins().store(TRUSTED, callee, ha, 0);
        let v = self.ovr_var(tidx);
        self.b.def_var(v, ep);
        self.evc_kill_target(tidx);
    }

    fn emit_guard_call(&mut self, pc: usize, tidx: u32, argc: u32, tgt: u32) {
        if self.spec && self.try_guard_fuse(pc, tidx, argc, tgt) {
            return;
        }
        let stub = self.blk();
        let slow = self.target(tgt);
        self.guard_call_branch(tidx, argc, tgt, stub, Some(slow));
    }

    fn try_guard_fuse(&mut self, pc: usize, tidx: u32, argc: u32, tgt: u32) -> bool {
        let r = self.try_guard_fuse_inner(pc, tidx, argc, tgt);
        if overture_base::log::enabled(overture_base::log::Level::Debug, "emit") {
            overture_base::log::debug("emit", format_args!("guard fuse pc={pc} tgt={tgt} -> {r}"));
        }
        r
    }

    fn try_guard_fuse_inner(&mut self, pc: usize, tidx: u32, argc: u32, tgt: u32) -> bool {
        let g = tgt as usize;
        let code = self.code;
        let ops = &code.ops;
        if g < pc + 3 || g + 1 >= ops.len() {
            return false;
        }
        let Op::Call(cn) = ops[g] else { return false };
        let Op::Jump(j) = ops[g - 1] else { return false };
        let j = j as usize;
        if cn != argc || j != g + 1 || self.plan.depth[g] < 0 || self.plan.depth[j] < 0 || self.stack.len() < argc as usize + 2 {
            return false;
        }
        let base = self.stack.len() - (argc as usize + 2);
        if self.plan.depth[j] as usize != base + 1 || self.plan.depth[g] as usize != base + argc as usize + 2 {
            return false;
        }
        let refs = |l: usize| ops.iter().enumerate().filter(|(q, o)| self.plan.depth[*q] >= 0 && super::plan::target_of(o).is_some_and(|x| x as usize == l)).count();
        if refs(g) != 1 || refs(j) != 1 {
            return false;
        }
        for q in pc + 1..g {
            if self.plan.leaders[q] || self.plan.depth[q] < 0 {
                return false;
            }
            if q != g - 1 && (super::plan::target_of(&ops[q]).is_some() || matches!(ops[q], Op::Return | Op::Throw)) {
                return false;
            }
        }
        for i in 0..base {
            self.materialize_ref(i);
        }
        let stub = self.blk();
        self.guard_call_branch(tidx, argc, tgt, stub, None);
        let snap = self.stack.clone();
        if let Opd::Ref(..) = self.stack[base] {
            let z = self.b.ins().f64const(0.0);
            self.stack[base] = Opd::Num(z);
        }
        for q in pc + 1..g - 1 {
            if self.skip == Some(q) {
                self.skip = None;
                continue;
            }
            if let Some(t) = self.skip_to {
                if q == t {
                    self.skip_to = None;
                }
                continue;
            }
            if self.fused_join == Some(q) {
                self.fused_join = None;
            }
            self.cur_pc = q;
            self.op(q);
            self.track_da(q);
        }
        self.skip = None;
        self.skip_to = None;
        self.fused_join = None;
        self.norm(base);
        let join = self.blk();
        let typed = self.num_of(base);
        match typed {
            Some(x) => {
                self.b.append_block_param(join, types::F64);
                self.b.ins().jump(join, &[x.into()]);
            }
            None => {
                self.materialize(base);
                self.b.ins().jump(join, &[]);
            }
        }
        let below: Vec<Opd> = snap[..base].to_vec();
        self.b.switch_to_block(stub);
        self.stack = snap;
        self.cur_pc = g;
        self.op(g);
        self.track_da(g);
        self.skip = None;
        self.norm(base);
        if typed.is_some() {
            self.cur_pc = g;
            let x = self.guard_num_operand(base, j);
            self.b.ins().jump(join, &[x.into()]);
        } else {
            self.materialize(base);
            self.b.ins().jump(join, &[]);
        }
        self.b.switch_to_block(join);
        self.stack = below;
        if typed.is_some() {
            let p = self.b.block_params(join)[0];
            self.stack.push(Opd::Num(p));
        } else {
            self.stack.push(Opd::Mem);
        }
        self.known.clear();
        self.wchk.clear();
        self.fwd.clear();
        self.tdz_ok.clear();
        self.clean.clear();
        self.skip_to = Some(g);
        self.fused_join = Some(j);
        true
    }

    fn emit_guard_value(&mut self, is_fn: bool, arg: u32, tgt: u32) {
        let i = self.stack.len() - 1;
        self.materialize(i);
        let a = self.pos(i);
        let vm = self.vm;
        let ok = if is_fn {
            if let Some(codes) = &self.inline_codes {
                let want = self.b.ins().iconst(types::I64, codes[arg as usize] as i64);
                self.call("ov_f_guardcode", &[vm, a, want]).unwrap()
            } else {
                let fref = self.inline_refs[arg as usize];
                let want = self.b.ins().func_addr(types::I64, fref);
                self.call("ov_f_guardfn", &[vm, a, want]).unwrap()
            }
        } else {
            let (ctx, k) = (self.ctx, self.iconst32(arg as i64));
            self.call("ov_f_guardprop", &[vm, ctx, k, a]).unwrap()
        };
        self.drop_at(a);
        self.stack.pop();
        let cont = self.blk();
        let stub = self.blk();
        let slow = self.target(tgt);
        self.b.ins().brif(ok, cont, &[], stub, &[]);
        self.b.switch_to_block(stub);
        for k in 0..self.stack.len() {
            self.spill_operand(k);
        }
        self.b.ins().jump(slow, &[]);
        self.b.switch_to_block(cont);
    }

    fn emit_guard_acc(&mut self, pc: usize, tidx: u32, tgt: u32) {
        let set = matches!(self.code.ops.get(tgt as usize), Some(Op::SetProp(_)));
        let stub = self.blk();
        let slow = self.target(tgt);
        let cont = self.blk();
        let ents = self.accs.get(&pc).cloned().unwrap_or_default();
        let want = self.inline_codes.as_ref().and_then(|c| c.get(tidx as usize).copied());
        let i = self.stack.len() - 1 - set as usize;
        let usable = matches!(self.stack[i], Opd::Mem | Opd::Ref(..));
        match (self.layout, want) {
            (Some(l), Some(want)) if usable && !ents.is_empty() && self.can_link() => {
                let a = self.operand_addr(i);
                let tag = self.load_tag(a);
                let isobj = self.tag_cmp(tag, 7);
                let c0 = self.blk();
                self.br(isobj, c0, stub);
                self.b.switch_to_block(c0);
                let o = self.load_obj(a);
                let nm = self.b.ins().load(types::I8, TRUSTED, o, l.named as i32);
                let c1 = self.blk();
                self.br(nm, c1, stub);
                self.b.switch_to_block(c1);
                let sh = self.load_shape(o, &l);
                let p = self.b.ins().load(types::I64, TRUSTED, o, l.proto as i32);
                let found = self.blk();
                for _ in 0..4 {
                    self.b.append_block_param(found, types::I64);
                }
                let kind = if set { overture_engine::poly_ic::S_SETTER } else { overture_engine::poly_ic::G_GETTER };
                for (k, en) in ents.iter().enumerate() {
                    let hit = self.blk();
                    let next = if k + 1 == ents.len() { stub } else { self.blk() };
                    let eq = self.b.ins().icmp_imm(IntCC::Equal, sh, en.shape as i64);
                    self.br(eq, hit, next);
                    self.b.switch_to_block(hit);
                    let e = self.b.ins().iconst(types::I64, en.ent as i64);
                    let es = self.b.ins().load(types::I64, TRUSTED, e, overture_engine::poly_ic::ENT_SHAPE);
                    let ek = self.b.ins().load(types::I8, TRUSTED, e, overture_engine::poly_ic::ENT_KIND);
                    let ws = self.b.ins().load(types::I64, TRUSTED, e, overture_engine::poly_ic::ENT_SET);
                    let p1 = self.b.ins().load(types::I64, TRUSTED, e, overture_engine::poly_ic::ENT_P1);
                    let hw = self.b.ins().load(types::I64, TRUSTED, e, overture_engine::poly_ic::ENT_HOLDER);
                    let ix = self.b.ins().load(types::I32, TRUSTED, e, overture_engine::poly_ic::ENT_IDX);
                    let s1 = self.b.ins().icmp(IntCC::Equal, es, sh);
                    let s2 = self.b.ins().icmp_imm(IntCC::Equal, ek, kind as i64);
                    let s3 = self.b.ins().icmp_imm(IntCC::NotEqual, ws, 0);
                    let s4 = self.b.ins().icmp(IntCC::Equal, p, p1);
                    let s5 = self.b.ins().icmp_imm(IntCC::NotEqual, hw, 0);
                    let s6 = self.b.ins().icmp_imm(IntCC::Equal, ix, en.idx as i64);
                    let t1 = self.b.ins().band(s1, s2);
                    let t2 = self.b.ins().band(s3, s4);
                    let t3 = self.b.ins().band(s5, s6);
                    let t4 = self.b.ins().band(t1, t2);
                    let ok = self.b.ins().band(t4, t3);
                    let vr = self.b.ins().load(types::I32, TRUSTED, self.vm, overture_engine::fast::VM_REALM);
                    let s7 = self.b.ins().icmp_imm(IntCC::Equal, vr, en.realm as i64);
                    let ok = self.b.ins().band(ok, s7);
                    let hp = self.obj_ptr(hw);
                    let ix = self.b.ins().iconst(types::I64, en.idx as i64);
                    let fw = self.b.ins().iconst(types::I64, en.fun as i64);
                    let ev = self.b.ins().iconst(types::I64, en.env as i64);
                    self.b.ins().brif(ok, found, &[hp.into(), ix.into(), fw.into(), ev.into()], stub, &[]);
                    if k + 1 < ents.len() {
                        self.b.switch_to_block(next);
                    }
                }
                self.b.switch_to_block(found);
                let hp = self.b.block_params(found)[0];
                let ix = self.b.block_params(found)[1];
                let fw = self.b.block_params(found)[2];
                let env = self.b.block_params(found)[3];
                let vp = self.b.ins().load(types::I64, TRUSTED, hp, l.vals_ptr as i32);
                let off = self.b.ins().imul_imm(ix, l.prop_size as i64);
                let slot = self.b.ins().iadd(vp, off);
                let vt = self.load_tag(slot);
                let isacc = self.b.ins().icmp_imm(IntCC::Equal, vt, overture_engine::property::T_ACC as i64);
                let c2 = self.blk();
                self.br(isacc, c2, stub);
                self.b.switch_to_block(c2);
                let w = self.b.ins().load(types::I64, TRUSTED, slot, 0);
                let ap = self.mask_ptr(w);
                let g = self.b.ins().load(types::I64, TRUSTED, ap, if set { overture_engine::poly_ic::ACC_SET } else { overture_engine::poly_ic::ACC_GET });
                let same = self.b.ins().icmp(IntCC::Equal, g, fw);
                let pass = self.blk();
                self.br(same, pass, stub);
                self.b.switch_to_block(pass);
                let _ = want;
                let gp = self.mask_ptr(g);
                let cw = self.b.ins().bor_imm(gp, (overture_engine::value::T_OBJ << overture_engine::value::TAG_SHIFT) as i64);
                self.guard_call_env_at(tidx, env, cw);
                self.b.ins().jump(cont, &[]);
            }
            _ => {
                self.b.ins().jump(stub, &[]);
            }
        }
        self.b.switch_to_block(stub);
        for k in 0..self.stack.len() {
            self.spill_operand(k);
        }
        self.b.ins().jump(slow, &[]);
        self.b.switch_to_block(cont);
    }

    fn emit_hof_guard(&mut self, id: u32, tgt: u32) {
        let i = self.stack.len() - 1;
        let a = match self.stack[i] {
            Opd::Ref(_, src) => src,
            _ => {
                self.materialize(i);
                self.pos(i)
            }
        };
        let vm = self.vm;
        let k = self.iconst32(id as i64);
        let ok = self.call("ov_f_hofguard", &[vm, a, k]).unwrap();
        let cont = self.blk();
        let stub = self.blk();
        let slow = self.target(tgt);
        self.b.ins().brif(ok, cont, &[], stub, &[]);
        self.b.switch_to_block(stub);
        for k in 0..self.stack.len() {
            self.spill_operand(k);
        }
        self.b.ins().jump(slow, &[]);
        self.b.switch_to_block(cont);
    }

    fn addr(&mut self, idx: usize) -> Value {
        self.b.ins().stack_addr(types::I64, self.ss, (idx as i32) * VSZ)
    }
    fn pos(&mut self, i: usize) -> Value {
        self.addr(self.stack_base + i)
    }
    fn exc(&mut self) -> Value {
        self.addr(self.exc_idx)
    }
    fn iconst32(&mut self, v: i64) -> Value {
        self.b.ins().iconst(types::I32, v)
    }
    fn pre_call(&mut self) {
        if !self.spec {
            return;
        }
        self.kill_memos();
    }

    pub(super) fn evc_vars(&self, k: Option<(u32, u32, u32)>) -> Option<(Variable, Variable, Variable)> {
        k.and_then(|k| self.evc.get(&k).copied())
    }

    fn evc_kill_target(&mut self, t: u32) {
        let vs: Vec<Variable> = self.evc.iter().filter(|(k, _)| k.0 == t).map(|(_, v)| v.2).collect();
        if vs.is_empty() {
            return;
        }
        let z = self.b.ins().iconst(types::I8, 0);
        for v in vs {
            self.b.def_var(v, z);
        }
    }

    fn evc_kill(&mut self, except: Option<(u32, u32, u32)>) {
        if self.evc.is_empty() {
            return;
        }
        let z = self.b.ins().iconst(types::I8, 0);
        let vs: Vec<Variable> = self.evc.iter().filter(|(k, _)| Some(**k) != except).map(|(_, v)| v.2).collect();
        for v in vs {
            self.b.def_var(v, z);
        }
    }

    fn kill_memos(&mut self) {
        self.known.clear();
        self.wchk.clear();
        self.fwd.clear();
        if self.lenmemo.is_empty() && self.objmemo.is_empty() && self.fcache.is_empty() && self.cgmemo.is_empty() && self.evc.is_empty() && self.mathmemo.is_empty() && self.elmemo.is_empty() && self.pmemo.is_empty() && self.hmemo.is_empty() {
            return;
        }
        let z = self.b.ins().iconst(types::I8, 0);
        let ev: Vec<Variable> = self.evc.values().map(|v| v.2).collect();
        for v in ev {
            self.b.def_var(v, z);
        }
        let mut vars: Vec<Variable> = self.lenmemo.values().map(|v| v.0).collect();
        vars.extend(self.objmemo.values().map(|m| m.valid));
        vars.extend(self.fcache.values().map(|m| m.valid));
        vars.extend(self.cgmemo.values().copied());
        vars.extend(self.mathmemo.values().copied());
        vars.extend(self.elmemo.values().map(|v| v.0));
        vars.extend(self.pmemo.values().map(|v| v.0));
        vars.extend(self.hmemo.values().map(|m| m.valid));
        for v in vars {
            self.b.def_var(v, z);
        }
    }

    fn kill_after_push(&mut self) {
        self.fwd.clear();
        if self.lenmemo.is_empty() {
            return;
        }
        let z = self.b.ins().iconst(types::I8, 0);
        let vars: Vec<Variable> = self.lenmemo.values().map(|v| v.0).collect();
        for v in vars {
            self.b.def_var(v, z);
        }
    }

    fn kill_memo_of(&mut self, l: usize) {
        self.known.remove(&l);
        self.wchk.remove(&l);
        self.fwd.retain(|k, _| k.0 != l);
        let z = self.b.ins().iconst(types::I8, 0);
        if let Some((vv, _)) = self.lenmemo.get(&l).copied() {
            self.b.def_var(vv, z);
        }
        if let Some((vv, _)) = self.elmemo.get(&l).copied() {
            self.b.def_var(vv, z);
        }
        if let Some((vv, _, _)) = self.pmemo.get(&l).copied() {
            self.b.def_var(vv, z);
        }
        if let Some(m) = self.objmemo.get(&l) {
            let v = m.valid;
            self.b.def_var(v, z);
        }
        self.fc_kill(|k| k.0 == l);
        let hm: Vec<Variable> = self.hmemo.iter().filter(|(k, _)| k.0 == l).map(|(_, m)| m.valid).collect();
        for v in hm {
            self.b.def_var(v, z);
        }
        let cg: Vec<Variable> = self.cgmemo.iter().filter(|(k, _)| k.0 == l).map(|(_, v)| *v).collect();
        for v in cg {
            self.b.def_var(v, z);
        }
    }

    fn fc_kill(&mut self, pred: impl Fn(&(usize, Vec<u16>)) -> bool) {
        if self.fcache.is_empty() {
            return;
        }
        let z = self.b.ins().iconst(types::I8, 0);
        let vars: Vec<Variable> = self.fcache.iter().filter(|(k, _)| pred(k)).map(|(_, m)| m.valid).collect();
        for v in vars {
            self.b.def_var(v, z);
        }
    }

    fn fc_key(&self, l: usize, idx: u32) -> Option<FieldMemo> {
        self.fcache.get(&(l, self.code.strs[idx as usize].units().to_vec())).copied()
    }

    fn obj_memo(&mut self, l: usize) -> ObjMemo {
        if let Some(m) = self.objmemo.get(&l) {
            return *m;
        }
        let m = ObjMemo { valid: self.b.declare_var(types::I8), vp: self.b.declare_var(types::I64), sh: self.b.declare_var(types::I64) };
        self.objmemo.insert(l, m);
        m
    }

    fn is_length(&self, idx: u32) -> bool {
        self.code.strs[idx as usize].units().iter().copied().eq("length".encode_utf16())
    }

    fn getprop_ref(&mut self, idx: u32, i: usize, src: Value, l: usize, wn: bool) {
        if wn && self.spec && self.is_length(idx) {
            if let Some((vv, lv)) = self.lenmemo.get(&l).copied() {
                let valid = self.b.use_var(vv);
                let hit = self.blk();
                let miss = self.blk();
                let after = self.blk();
                self.b.append_block_param(after, types::F64);
                self.b.ins().brif(valid, hit, &[], miss, &[]);
                self.b.switch_to_block(hit);
                let x = self.b.use_var(lv);
                self.b.ins().jump(after, &[x.into()]);
                self.b.switch_to_block(miss);
                self.cur_ref = Some(l);
                self.emit_getprop(idx, i, Some(src), true);
                if let Opd::Num(y) = self.stack[i] {
                    self.b.def_var(lv, y);
                    let one = self.b.ins().iconst(types::I8, 1);
                    self.b.def_var(vv, one);
                    self.b.ins().jump(after, &[y.into()]);
                    self.b.switch_to_block(after);
                    let r = self.b.block_params(after)[0];
                    self.stack[i] = Opd::Num(r);
                    return;
                }
                unreachable!();
            }
        }
        self.cur_ref = Some(l);
        self.emit_getprop(idx, i, Some(src), wn);
    }

    fn find_borrow_classes(&mut self) {
        if self.env_mode || self.layout.is_none() || self.gen_ss.is_some() {
            return;
        }
        let n = self.code.ops.len();
        for pc in 0..n {
            if self.plan.depth[pc] < 0 {
                continue;
            }
            match (&self.code.ops[pc], self.code.ops.get(pc + 1)) {
                (Op::GetVar(h, s), Some(Op::GetProp(idx))) if self.is_length(*idx as u32) && overture_base::options().opt_guard_memo => {
                    if let Ok(l) = self.local_index(pc, *h, *s) {
                        if self.mem_of[l].is_some() && self.var_s[l].is_none() && !self.lenmemo.contains_key(&l) {
                            let vv = self.b.declare_var(types::I8);
                            let lv = self.b.declare_var(types::F64);
                            let z8 = self.b.ins().iconst(types::I8, 0);
                            let zf = self.b.ins().f64const(0.0);
                            self.b.def_var(vv, z8);
                            self.b.def_var(lv, zf);
                            self.lenmemo.insert(l, (vv, lv));
                        }
                    }
                }
                _ => {}
            }
        }
        if overture_base::options().opt_field_cache {
            let z8 = self.b.ins().iconst(types::I8, 0);
            let zi = self.b.ins().iconst(types::I64, 0);
            for pc in 0..n {
                if self.plan.depth[pc] < 0 || self.fcache.len() >= 48 {
                    continue;
                }
                let Op::GetVar(h, s) = &self.code.ops[pc] else { continue };
                let gp = match (self.code.ops.get(pc + 1), self.code.ops.get(pc + 2)) {
                    (Some(Op::GetProp(i)), _) => Some(*i as u32),
                    (Some(Op::Dup), Some(Op::GetProp(i))) => Some(*i as u32),
                    _ => None,
                };
                let Some(idx) = gp else { continue };
                if self.is_length(idx) {
                    continue;
                }
                let Ok(l) = self.local_index(pc, *h, *s) else { continue };
                if self.mem_of[l].is_none() || self.var_s[l].is_some() {
                    continue;
                }
                let key = (l, self.code.strs[idx as usize].units().to_vec());
                if self.fcache.contains_key(&key) {
                    continue;
                }
                let m = FieldMemo { valid: self.b.declare_var(types::I8), slot: self.b.declare_var(types::I64) };
                self.b.def_var(m.valid, z8);
                self.b.def_var(m.slot, zi);
                self.fcache.insert(key, m);
            }
        }
        if overture_base::options().opt_object_memo {
            let z8 = self.b.ins().iconst(types::I8, 0);
            let mut made = 0;
            for l in 0..self.plan.locals.len() {
                if made < 32 && self.mem_of[l].is_some() && self.var_s[l].is_none() {
                    let m = self.obj_memo(l);
                    self.b.def_var(m.valid, z8);
                    let zo = self.b.ins().iconst(types::I64, 0);
                    let e = (self.b.declare_var(types::I8), self.b.declare_var(types::I64));
                    self.b.def_var(e.0, z8);
                    self.b.def_var(e.1, zo);
                    self.elmemo.insert(l, e);
                    let pv = (self.b.declare_var(types::I8), self.b.declare_var(types::I64), self.b.declare_var(types::I64));
                    self.b.def_var(pv.0, z8);
                    self.b.def_var(pv.1, zo);
                    self.b.def_var(pv.2, zo);
                    self.pmemo.insert(l, pv);
                    self.memo_ready.insert(l);
                    made += 1;
                }
            }
        }
        self.declare_has_memos();
        self.declare_call_memos();
    }

    fn declare_call_memos(&mut self) {
        let n = self.code.ops.len();
        let z8 = self.b.ins().iconst(types::I8, 0);
        let (zi, zf) = (self.b.ins().iconst(types::I64, 0), self.b.ins().f64const(0.0));
        for pc in 0..n {
            if let Op::GetVarEnv(t, h, sl) | Op::SetVarEnv(t, h, sl) = self.code.ops[pc] {
                if self.plan.depth[pc] >= 0 && !self.evc.contains_key(&(t, h, sl)) {
                    let v = (self.b.declare_var(types::I64), self.b.declare_var(types::F64), self.b.declare_var(types::I8));
                    self.b.def_var(v.0, zi);
                    self.b.def_var(v.1, zf);
                    self.b.def_var(v.2, z8);
                    self.evc.insert((t, h, sl), v);
                }
                continue;
            }
            let Op::GuardCall(t, argc, _) = self.code.ops[pc] else { continue };
            if self.plan.depth[pc] < 0 || (self.plan.depth[pc] as usize) < argc as usize + 2 {
                continue;
            }
            let base = self.plan.depth[pc] as usize - (argc as usize + 2);
            let mut src = None;
            let mut q = pc;
            while q > 0 {
                q -= 1;
                if self.plan.depth[q] < 0 || self.plan.leaders[q + 1] {
                    break;
                }
                let (d0, d1) = (self.plan.depth[q] as usize, self.plan.depth[q + 1].max(0) as usize);
                if d0 < base {
                    break;
                }
                if d0 == base && d1 > base {
                    if let Op::GetVar(h, s) = &self.code.ops[q] {
                        src = self.local_index(q, *h, *s).ok();
                    }
                    break;
                }
            }
            let Some(l) = src else { continue };
            if self.mem_of[l].is_none() || self.cgmemo.contains_key(&(l, t)) {
                continue;
            }
            let v = self.b.declare_var(types::I8);
            self.b.def_var(v, z8);
            self.cgmemo.insert((l, t), v);
        }
    }

    fn call(&mut self, name: &'static str, args: &[Value]) -> Option<Value> {
        if !matches!(name, "ov_f_clone" | "ov_f_str" | "ov_f_numop" | "ov_f_drop" | "ov_f_tdz") {
            self.pre_call();
        }
        let r = self.hrefs[name];
        let c = self.b.ins().call(r, args);
        self.b.inst_results(c).first().copied()
    }
    fn check(&mut self, status: Value) {
        let cont = self.blk();
        self.b.ins().brif(status, self.unwind, &[], cont, &[]);
        self.b.switch_to_block(cont);
    }
    fn load_tag(&mut self, a: Value) -> Value {
        let t = self.b.ins().load(types::I16, TRUSTED, a, 6);
        self.b.ins().uextend(types::I32, t)
    }
    fn load_word(&mut self, a: Value) -> Value {
        self.b.ins().load(types::I64, TRUSTED, a, 0)
    }
    pub(super) fn load_shape(&mut self, o: Value, l: &overture_engine::layout::Layout) -> Value {
        let raw = self.b.ins().load(types::I64, TRUSTED, o, l.shape as i32);
        let d = self.b.ins().load(types::I64, TRUSTED, o, l.dict as i32);
        let z = self.b.ins().icmp_imm(IntCC::Equal, raw, 0);
        let nd = self.b.ins().icmp_imm(IntCC::Equal, d, 0);
        let empty = self.b.ins().uextend(types::I64, nd);
        self.b.ins().select(z, empty, raw)
    }

    fn load_obj(&mut self, a: Value) -> Value {
        let w = self.load_word(a);
        self.obj_ptr(w)
    }
    fn gc_barrier(&mut self, cell: Value) {
        let r = self.hrefs["ov_f_barrier"];
        if self.b.test8_late_call(cell, -12, (overture_engine::gc::handle::F_OLD | overture_engine::gc::handle::F_REMEMBERED) as u8, r) {
            return;
        }
        let fl =self.b.ins().load(types::I8, TRUSTED, cell, -12);
        let t = self.b.ins().band_imm(fl, (overture_engine::gc::handle::F_OLD | overture_engine::gc::handle::F_REMEMBERED) as i64);
        let slow = self.blk();
        let done = self.blk();
        self.b.ins().brif(t, slow, &[], done, &[]);
        self.b.switch_to_block(slow);
        self.b.set_cold_block(slow);
        let r = self.hrefs["ov_f_barrier"];
        self.b.ins().call(r, &[cell]);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
    }
    fn gc_touch(&mut self, l: &overture_engine::layout::Layout, o: Value, idx: Value) {
        let i32v = self.b.ins().ireduce(types::I32, idx);
        let lo = self.b.ins().load(types::I32, TRUSTED, o, l.elems_lo as i32);
        let m = self.b.ins().umin(lo, i32v);
        self.b.ins().store(TRUSTED, m, o, l.elems_lo as i32);
    }
    fn gc_barrier_if_ref(&mut self, cell: Value, opd: Opd) {
        if !self.alloc.skip_wb && !matches!(opd, Opd::Num(_) | Opd::Int(_) | Opd::Bool(_)) {
            self.gc_barrier(cell);
        }
    }
    fn mask_ptr(&mut self, w: Value) -> Value {
        self.b.ins().band_imm(w, overture_engine::value::PTR_MASK as i64)
    }
    fn load_ptr(&mut self, a: Value) -> Value {
        let w = self.load_word(a);
        self.mask_ptr(w)
    }
    fn store_word_imm(&mut self, a: Value, bits: u64) {
        let v = match self.undef {
            Some(u) if self.compact && bits == overture_engine::value::UNDEFINED_BITS => u,
            _ => self.b.ins().iconst(types::I64, bits as i64),
        };
        self.b.ins().store(TRUSTED, v, a, 0);
    }
    fn store_tag(&mut self, a: Value, t: i64) {
        match t {
            0 => self.store_word_imm(a, overture_engine::value::UNDEFINED_BITS),
            1 => self.store_word_imm(a, overture_engine::value::NULL_BITS),
            8 => self.store_word_imm(a, overture_engine::value::EMPTY_BITS),
            _ => unreachable!(),
        }
    }
    fn tag_cmp(&mut self, tag: Value, old: i64) -> Value {
        use overture_engine::value::*;
        match old {
            3 => self.b.ins().icmp_imm(IntCC::UnsignedLessThan, tag, T_SPECIAL as i64),
            2 => self.b.ins().icmp_imm(IntCC::Equal, tag, T_BOOL as i64),
            4 => self.b.ins().icmp_imm(IntCC::Equal, tag, T_BIG as i64),
            5 => self.b.ins().icmp_imm(IntCC::Equal, tag, T_STR as i64),
            6 => self.b.ins().icmp_imm(IntCC::Equal, tag, T_SYM as i64),
            7 => self.b.ins().icmp_imm(IntCC::Equal, tag, T_OBJ as i64),
            _ => unreachable!(),
        }
    }
    fn tag_eq(&mut self, a: Value, t: i64) -> Value {
        use overture_engine::value::*;
        match t {
            0 => self.word_eq(a, UNDEFINED_BITS),
            1 => self.word_eq(a, NULL_BITS),
            8 => self.word_eq(a, EMPTY_BITS),
            _ => {
                let tag = self.load_tag(a);
                self.tag_cmp(tag, t)
            }
        }
    }
    fn slot_is_num(&mut self, slot: Value) -> Value {
        let t = self.load_tag(slot);
        self.tag_cmp(t, 3)
    }
    fn word_eq(&mut self, a: Value, bits: u64) -> Value {
        let w = self.load_word(a);
        let k = self.b.ins().iconst(types::I64, bits as i64);
        self.b.ins().icmp(IntCC::Equal, w, k)
    }
    fn copy_val(&mut self, dst: Value, src: Value) {
        let w = self.b.ins().load(types::I64, TRUSTED, src, 0);
        self.b.ins().store(TRUSTED, w, dst, 0);
    }
    fn store_bool(&mut self, a: Value, x: Value) {
        let w = self.b.ins().uextend(types::I64, x);
        let w = self.b.ins().bor_imm(w, (overture_engine::value::T_BOOL << overture_engine::value::TAG_SHIFT) as i64);
        self.b.ins().store(TRUSTED, w, a, 0);
    }

    fn materialize(&mut self, i: usize) {
        match self.stack[i] {
            Opd::Mem => {}
            Opd::Ref(_, src) => {
                let a = self.pos(i);
                self.copy_or_clone(a, src);
                self.stack[i] = Opd::Mem;
            }
            Opd::Num(x) => {
                let a = self.pos(i);
                self.box_num(a, x);
                self.stack[i] = Opd::Mem;
            }
            Opd::Int(x) => {
                let a = self.pos(i);
                self.box_int(a, x);
                self.stack[i] = Opd::Mem;
            }
            Opd::Bool(x) => {
                let a = self.pos(i);
                self.store_bool(a, x);
                self.stack[i] = Opd::Mem;
            }
        }
    }
    fn flush_scope_refs(&mut self, sid: usize) {
        for i in 0..self.stack.len() {
            if let Opd::Ref(l, _) = self.stack[i] {
                if self.plan.locals[l].sid == sid {
                    self.materialize(i);
                }
            }
        }
    }
    fn flush_refs(&mut self, local: Option<usize>) {
        for i in 0..self.stack.len() {
            if let Opd::Ref(l, _) = self.stack[i] {
                if local.is_none_or(|x| x == l) {
                    self.materialize(i);
                }
            }
        }
    }
    fn materialize_ref(&mut self, i: usize) {
        if let Opd::Ref(..) = self.stack[i] {
            self.materialize(i);
        }
    }
    fn materialize_all(&mut self) {
        for i in 0..self.stack.len() {
            self.materialize(i);
        }
    }

    fn num_of(&self, i: usize) -> Option<Value> {
        match self.stack[i] {
            Opd::Num(x) => Some(x),
            _ => None,
        }
    }

    fn truthy_with(&mut self, i: usize, helper: &'static str) -> Value {
        let a = self.pos(i);
        let isb = self.tag_eq(a, 2);
        let fast = self.blk();
        let slow = self.blk();
        let j = self.blk();
        self.b.append_block_param(j, types::I8);
        self.b.ins().brif(isb, fast, &[], slow, &[]);
        self.b.switch_to_block(fast);
        let v = self.b.ins().load(types::I8, TRUSTED, a, 0);
        self.b.ins().jump(j, &[v.into()]);
        self.b.switch_to_block(slow);
        let r = self.call(helper, &[a]).unwrap();
        let r8 = self.b.ins().ireduce(types::I8, r);
        self.b.ins().jump(j, &[r8.into()]);
        self.b.switch_to_block(j);
        self.b.block_params(j)[0]
    }

    fn truthy_consume(&mut self, i: usize) -> Value {
        match self.stack[i] {
            Opd::Bool(x) => x,
            Opd::Int(x) => self.b.ins().icmp_imm(IntCC::NotEqual, x, 0),
            Opd::Num(x) => {
                let z = self.b.ins().f64const(0.0);
                self.b.ins().fcmp(FloatCC::OrderedNotEqual, x, z)
            }
            Opd::Mem => self.truthy_with(i, "ov_f_truthy"),
            Opd::Ref(..) => {
                self.materialize(i);
                self.truthy_with(i, "ov_f_truthy")
            }
        }
    }

    fn mem_local(&mut self, l: usize) -> Value {
        let idx = self.mem_of[l].unwrap();
        self.addr(idx)
    }

    fn release_env(&mut self) {
        if self.env_mode {
            let e = self.b.use_var(self.cur_env);
            self.call("ov_f_env_release", &[e]);
        }
    }

    fn emit_snap_closure(&mut self, pc: usize, k: Value, dst: Value) {
        let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
        let out = self.b.ins().stack_addr(types::I64, self.env_ss, 0);
        let st = self.call("ov_f_env_enter", &[vm, ctx, out, exc]).unwrap();
        self.check(st);
        let mut e = self.b.ins().load(types::I64, TRUSTED, out, 0);
        let chain = self.plan.scopes[pc].clone();
        for (d, sid) in chain.iter().enumerate() {
            if d > 0 {
                let Op::PushScope(l) = self.code.ops[*sid] else { continue };
                let lv = self.iconst32(l as i64);
                let out = self.b.ins().stack_addr(types::I64, self.env_ss, 0);
                self.call("ov_f_env_push", &[ctx, lv, e, out]);
                e = self.b.ins().load(types::I64, TRUSTED, out, 0);
            }
            let ls: Vec<usize> = (0..self.plan.locals.len()).filter(|l| self.plan.snap[*l] && self.plan.locals[*l].sid == *sid && self.mem_of[*l].is_some()).collect();
            for l in ls {
                let a = self.mem_local(l);
                let sv = self.iconst32(self.plan.locals[l].slot as i64);
                self.call("ov_f_env_put", &[e, sv, a]);
            }
        }
        self.call("ov_f_closure", &[vm, ctx, k, e, dst]);
        self.call("ov_f_env_release", &[e]);
    }

    fn env_op(&mut self, name: &'static str, extra: &[Value]) {
        let cur = self.b.use_var(self.cur_env);
        let out = self.b.ins().stack_addr(types::I64, self.env_ss, 0);
        let mut args: Vec<Value> = extra.to_vec();
        args.push(cur);
        args.push(out);
        self.call(name, &args);
        let e = self.b.ins().load(types::I64, TRUSTED, out, 0);
        self.b.def_var(self.cur_env, e);
    }

    fn untargeted(&self, lo: usize, hi: usize, skip: usize) -> bool {
        let o = &self.code.ops;
        let hit = |t: usize| t >= lo && t <= hi;
        if o.iter().enumerate().any(|(p, op)| p != skip && crate::plan::target_of(op).is_some_and(|t| hit(t as usize))) {
            return false;
        }
        !self.plan.rets.values().any(|v| v.iter().any(|t| hit(*t)))
    }

    fn destr_plan(&self, gi: usize, n: usize) -> Option<(Vec<usize>, usize, Vec<usize>)> {
        if !overture_base::options().opt_forof_pair {
            return None;
        }
        let o = &self.code.ops;
        if !matches!(o.get(gi), Some(Op::GetIterator)) {
            return None;
        }
        let Some(Op::TryStart(h)) = o.get(gi + 1) else { return None };
        let h = *h as usize;
        let mut q = gi + 2;
        let mut st = Vec::new();
        while q + 1 < h && matches!(o[q], Op::IterNextValue | Op::IterNextValueAt(0)) && matches!(o[q + 1], Op::InitVar(..) | Op::SetVar(..)) {
            st.push(q + 1);
            q += 2;
        }
        if st.is_empty() || st.len() > 8 || q + 3 != h || h + 2 > o.len() || n == 0 || n + st.len() > self.plan.max_depth {
            return None;
        }
        let ok = matches!((&o[q], &o[q + 1], &o[q + 2], &o[h], &o[h + 1]), (Op::TryEnd, Op::IterClose, Op::Jump(j), Op::IterCloseSilent, Op::Throw) if *j as usize == h + 2);
        if !ok || !self.untargeted(gi + 1, h + 1, gi + 1) || !self.blocks.contains_key(&(h + 2)) {
            return None;
        }
        let mut chk = Vec::new();
        for (i, &sp) in st.iter().enumerate() {
            let (Op::InitVar(hh, ss) | Op::SetVar(hh, ss)) = &o[sp] else { return None };
            let init = matches!(o[sp], Op::InitVar(..));
            match self.local_index(sp, *hh, *ss) {
                Ok(l) => {
                    if self.ivar.get(l).is_some_and(|v| v.is_some()) {
                        return None;
                    }
                    if !init && self.plan.locals[l].tdz {
                        return None;
                    }
                    if self.var_of.get(l).is_some_and(|v| v.is_some()) || self.var_s.get(l).is_some_and(|v| v.is_some()) {
                        chk.push(i);
                    }
                }
                Err(_) if init => {}
                Err(_) => return None,
            }
        }
        Some((st, h + 2, chk))
    }

    fn destr_body(&mut self, n: usize, st: &[usize], after: usize) {
        let saved = self.stack.clone();
        self.stack.truncate(n - 1);
        for (i, &sp) in st.iter().enumerate() {
            let from = self.pos(n + i);
            let to = self.pos(n - 1);
            self.copy_val(to, from);
            self.store_tag(from, 0);
            self.stack.push(Opd::Mem);
            self.op(sp);
        }
        self.materialize_all();
        let bb = self.target(after as u32);
        self.b.ins().jump(bb, &[]);
        self.stack = saved;
    }

    fn num_checks(&mut self, n: usize, chk: &[usize], bad: ir::Block) {
        for &i in chk {
            let a = self.pos(n + i);
            let t = self.tag_eq(a, 3);
            let nb = self.blk();
            self.b.ins().brif(t, nb, &[], bad, &[]);
            self.b.switch_to_block(nb);
        }
    }

    fn emit_destr(&mut self, gi: usize) {
        self.materialize_all();
        let n = self.stack.len();
        let Some((st, after, chk)) = self.destr_plan(gi, n) else { return };
        let vm = self.vm;
        let a = self.pos(n - 1);
        let out = self.pos(n);
        let k = self.iconst32(st.len() as i64);
        let r = self.call("ov_f_destr", &[vm, a, out, k]).unwrap();
        let okb = self.blk();
        let slowb = self.blk();
        let hit = self.b.ins().icmp_imm(IntCC::Equal, r, 0);
        self.b.ins().brif(hit, okb, &[], slowb, &[]);
        self.b.switch_to_block(okb);
        let undo = self.blk();
        self.num_checks(n, &chk, undo);
        self.drop_at(a);
        self.store_tag(a, 0);
        self.destr_body(n, &st, after);
        self.b.switch_to_block(undo);
        for i in 0..st.len() {
            let x = self.pos(n + i);
            self.drop_at(x);
            self.store_tag(x, 0);
        }
        self.b.ins().jump(slowb, &[]);
        self.b.switch_to_block(slowb);
    }

    fn pair_pattern(&self, pc: usize, n: usize) -> Option<(Vec<usize>, usize, Vec<usize>)> {
        let o = &self.code.ops;
        if pc + 3 >= o.len() || !matches!((&o[pc + 1], &o[pc + 2]), (Op::TryStart(_), Op::PushScope(_))) || !self.blocks.contains_key(&(pc + 1)) {
            return None;
        }
        if !self.untargeted(pc + 2, pc + 3, usize::MAX) {
            return None;
        }
        let d = self.destr_plan(pc + 3, n + 1)?;
        (d.0.len() == 2).then_some(d)
    }

    fn emit_forof_pair(&mut self, pc: usize, t: u32, n: usize, a: Value, d: (Vec<usize>, usize, Vec<usize>)) {
        let (st, after, chk) = d;
        let vm = self.vm;
        let out = self.pos(n + 1);
        let r = self.call("ov_f_forof_pair", &[vm, a, out]).unwrap();
        let fastb = self.blk();
        let notb = self.blk();
        let doneb = self.blk();
        let slowb = self.blk();
        let hit = self.b.ins().icmp_imm(IntCC::Equal, r, 0);
        self.b.ins().brif(hit, fastb, &[], notb, &[]);
        self.b.switch_to_block(notb);
        let done = self.b.ins().icmp_imm(IntCC::Equal, r, 2);
        self.b.ins().brif(done, doneb, &[], slowb, &[]);
        self.b.switch_to_block(doneb);
        let tb = self.target(t);
        self.b.ins().jump(tb, &[]);
        self.b.switch_to_block(fastb);
        let pack = self.blk();
        self.num_checks(n + 1, &chk, pack);
        let saved = self.stack.clone();
        let hole = self.pos(n);
        self.store_tag(hole, 0);
        self.stack.push(Opd::Mem);
        self.op(pc + 1);
        self.op(pc + 2);
        self.destr_body(n + 1, &st, after);
        self.stack = saved;
        self.b.switch_to_block(pack);
        let dst = self.pos(n);
        self.call("ov_f_pack2", &[vm, out, dst]);
        let saved = self.stack.clone();
        self.stack.push(Opd::Mem);
        self.materialize_all();
        let nb = self.target(pc as u32 + 1);
        self.b.ins().jump(nb, &[]);
        self.stack = saved;
        self.b.switch_to_block(slowb);
    }

    fn scope_enter(&mut self, pc: usize) {
        self.tdz_ok.clear();
        self.clean.clear();
        self.flush_scope_refs(pc);
        let locals: Vec<usize> = (0..self.plan.locals.len()).filter(|l| self.plan.locals[*l].sid == pc).collect();
        for l in locals {
            if self.mem_of[l].is_some() && !(self.plan.unread[l] && !self.plan.locals[l].tdz) {
                let a = self.mem_local(l);
                if self.plan.locals[l].tdz {
                    self.store_tag(a, 8);
                }
                self.clean.insert(l);
            }
        }
    }

    fn scope_exit(&mut self, pc: usize) {
        self.tdz_ok.clear();
        self.clean.clear();
        let sid = *self.plan.scopes[pc].last().unwrap();
        self.flush_scope_refs(sid);
        let locals: Vec<usize> = (0..self.plan.locals.len()).filter(|l| self.plan.locals[*l].sid == sid).collect();
        for l in locals {
            if self.mem_of[l].is_some() && !(self.plan.unread[l] && !self.plan.locals[l].tdz) {
                if self.spec && self.var_of[l].is_some() {
                    continue;
                }
                let a = self.mem_local(l);
                self.drop_at(a);
            }
        }
    }

    fn local_index(&self, pc: usize, h: u32, s: u32) -> Result<usize, u32> {
        if self.env_mode {
            return self.plan.env_local(pc, h, s);
        }
        resolve(&self.plan.scopes[pc], h).map(|sid| self.plan.base[&sid] + s as usize)
    }

    fn tdz_guard(&mut self, l: usize, addr: Value) {
        if !self.tdz_ok.insert(l) {
            return;
        }
        let empty = self.tag_eq(addr, 8);
        self.cold_on();
        let bad = self.blk();
        self.cold_off();
        let ok = self.blk();
        self.b.ins().brif(empty, bad, &[], ok, &[]);
        self.b.switch_to_block(bad);
        let info = &self.plan.locals[l];
        let (layout, slot) = (info.layout, info.slot);
        let (lv, sv) = (self.iconst32(layout as i64), self.iconst32(slot as i64));
        let (vm, ctx) = (self.vm, self.ctx);
        let exc = self.exc();
        self.call("ov_f_tdz", &[vm, ctx, lv, sv, exc]);
        self.b.ins().jump(self.unwind, &[]);
        self.b.switch_to_block(ok);
    }

    pub fn run(mut self, frontend: crate::b3emit::cl::isa::TargetFrontendConfig) {
        self.cc = frontend.default_call_conv;
        let n = self.code.ops.len();
        let entry = self.blk();
        self.b.append_block_params_for_function_params(entry);
        let spec_on = self.plan.spec && self.landing.is_none();
        let mut smap = HashMap::new();
        for pc in 0..n {
            if self.plan.leaders[pc] && self.plan.depth[pc] >= 0 {
                let blk = self.blk();
                self.gmap.insert(pc, blk);
                if spec_on {
                    let sb = self.blk();
                    smap.insert(pc, sb);
                }
            }
        }
        self.b.switch_to_block(entry);
        let p = self.b.block_params(entry).to_vec();
        if self.compact || self.compact_mask.is_some() {
            self.undef = Some(self.b.ins().iconst(types::I64, overture_engine::value::UNDEFINED_BITS as i64));
        }
        if let Some(k) = self.num_arity {
            self.vm = p[0];
            let nctx = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 40, 3));
            let cx = self.b.ins().stack_addr(types::I64, nctx, 0);
            self.b.ins().store(TRUSTED, p[1], cx, 0);
            self.b.ins().store(TRUSTED, p[2], cx, 8);
            let z = self.b.ins().iconst(types::I64, 0);
            self.b.ins().store(TRUSTED, z, cx, 16);
            self.b.ins().store(TRUSTED, z, cx, 24);
            self.b.ins().store(TRUSTED, z, cx, 32);
            self.ctx = cx;
            let ass = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, ((k.max(1)) as u32) * VSZ as u32, 3));
            self.args_ss = Some(ass);
            self.args = self.b.ins().stack_addr(types::I64, ass, 0);
            self.argc = self.iconst32(k as i64);
            self.out = self.b.ins().iadd_imm_s(self.vm, overture_engine::fast::VM_NRET as i64);
            self.num_params = p[4..].to_vec();
            if let Some(pt) = self.pure_target {
                self.emit_pure_dispatch(pt, p[3]);
            }
        } else {
            self.vm = p[0];
            self.ctx = p[1];
            self.args = p[2];
            self.argc = p[3];
            self.out = p[4];
            self.argelim = crate::argelim::analyze(self.code, self.plan);
            if self.osr_pc.is_some() || self.landing.is_some() {
                self.osr_frame = p[5];
                self.osr_xfer = p[6];
            }
            if self.landing.is_some() {
                self.land_pc = p[7];
            }
            if let Some(cp) = self.ctx_code {
                let rs = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 40, 3));
                let nc = self.b.ins().stack_addr(types::I64, rs, 0);
                for off in [8, 16, 24, 32] {
                    let w = self.b.ins().load(types::I64, TRUSTED, self.ctx, off);
                    self.b.ins().store(TRUSTED, w, nc, off);
                }
                let cpv = self.b.ins().iconst(types::I64, cp as i64);
                self.b.ins().store(TRUSTED, cpv, nc, 0);
                self.ctx = nc;
            }
            self.emit_hot_entry();
        }

        self.var_g = vec![None; self.plan.locals.len()];
        self.var_s = vec![None; self.plan.locals.len()];
        for i in 0..self.plan.locals.len() {
            if self.plan.num_class[i] || (spec_on && self.plan.spec_class[i]) {
                let v = self.b.declare_var(types::F64);
                self.var_s[i] = Some(v);
                if self.plan.num_class[i] {
                    self.var_g[i] = Some(v);
                }
                let z = self.b.ins().f64const(0.0);
                self.b.def_var(v, z);
            }
        }
        self.declare_ints();
        if !spec_on {
            self.has_ints = false;
        }
        if self.has_ints {
            for pc in 0..n {
                if self.plan.leaders[pc] && self.plan.depth[pc] >= 0 {
                    let fb = self.blk();
                    self.fmap.insert(pc, fb);
                }
            }
        }
        let bud = self.iconst32(1024);
        self.b.def_var(self.budget, bud);
        let zero_env = self.b.ins().iconst(types::I64, 0);
        self.b.def_var(self.cur_env, zero_env);
        self.find_borrow_classes();
        self.collect_math_shapes();
        if self.osr_pc.is_some() {
            self.emit_osr_entry(&smap);
        } else {
        if self.landing.is_some() {
            self.emit_landing_entry();
        }
        if let Some(g) = self.gen_ss {
            let a = self.b.ins().stack_addr(types::I64, g, 0);
            let z = self.b.ins().iconst(types::I8, 0);
            self.b.ins().store(TRUSTED, z, a, 0);
        }
        for i in 0..self.total {
            let a = self.addr(i);
            self.store_tag(a, 0);
        }
        for l in 0..self.plan.locals.len() {
            if self.plan.locals[l].sid == FN_SID && self.plan.locals[l].tdz {
                if let Some(idx) = self.mem_of[l] {
                    let a = self.addr(idx);
                    self.store_tag(a, 8);
                }
            }
        }
        if self.resumable {
            self.emit_resume_dispatch(&smap);
            self.gpads = std::mem::take(&mut self.pads);
        }
        if self.env_mode && self.inline_env_enter() {
        } else if self.env_mode {
            let out = self.b.ins().stack_addr(types::I64, self.env_ss, 0);
            let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
            let st = self.call("ov_f_env_enter", &[vm, ctx, out, exc]).unwrap();
            self.check(st);
            let e = self.b.ins().load(types::I64, TRUSTED, out, 0);
            self.b.def_var(self.cur_env, e);
        }
        let specials: [(Option<u32>, i64); 5] = if self.env_mode { [(None, 0); 5] } else { [
            (if self.code.kind == overture_engine::object::ClosureKind::DerivedConstructor { None } else { self.code.this_slot }, 0),
            (self.code.new_target_slot, 1),
            (self.code.func_slot, 2),
            (self.code.self_slot, 2),
            (self.code.home_slot, 3),
        ] };
        for (slot, kind) in specials {
            if let Some(s) = slot {
                let l = self.plan.base[&FN_SID] + s as usize;
                let idx = self.mem_of[l].unwrap();
                let a = self.addr(idx);
                self.emit_special(kind, a);
            }
        }
        let g0 = self.gmap[&0];
        if spec_on {
            let s0 = smap[&0];
            let fa = self.flag_addr();
            let f = self.b.ins().load(types::I8, TRUSTED, fa, 0);
            if self.num_arity.is_some() {
                let gf = self.blk();
                self.b.ins().brif(f, gf, &[], s0, &[]);
                self.b.switch_to_block(gf);
                self.fill_args();
                self.b.ins().jump(g0, &[]);
            } else {
                self.b.ins().brif(f, g0, &[], s0, &[]);
            }
        } else {
            self.b.ins().jump(g0, &[]);
        }
        }
        self.terminated = true;

        if spec_on {
            self.spec = true;
            self.var_of = self.var_s.clone();
            self.blocks = smap;
            self.emit_body();
        }
        if spec_on && self.has_ints {
            self.has_ints = false;
            self.no_tjoin = true;
            self.spec = true;
            self.var_of = self.var_s.clone();
            self.blocks = std::mem::take(&mut self.fmap);
            self.skip = None;
            self.skip_to = None;
            self.fused_join = None;
            self.terminated = true;
            self.emit_body();
            let mut pads: Vec<(usize, ir::Block, Vec<u64>)> = std::mem::take(&mut self.fpads).into_iter().map(|(p, (b, d))| (p, b, d)).collect();
            pads.sort_by_key(|p| p.0);
            for (ppc, blk, da) in pads {
                self.b.switch_to_block(blk);
                self.terminated = false;
                self.stack = vec![Opd::Mem; self.plan.depth[ppc].max(0) as usize];
                self.da = da;
                self.known.clear();
        self.wchk.clear();
                self.fwd.clear();
                self.tdz_ok.clear();
                self.clean.clear();
                self.emit_pad(ppc);
            }
            self.emit_catch_pads();
            let dead: Vec<(usize, ir::Block)> = self.blocks.iter().filter(|(_, b)| !self.b.func.layout.is_block_inserted(**b)).map(|(p, b)| (*p, *b)).collect();
            for (_, blk) in dead {
                self.b.switch_to_block(blk);
                self.b.ins().trap(TrapCode::unwrap_user(9));
            }
            self.terminated = true;
        }
        self.spec = false;
        self.var_of = self.var_g.clone();
        self.blocks = std::mem::take(&mut self.gmap);
        self.skip = None;
        self.skip_to = None;
        self.fused_join = None;
        let gp = std::mem::take(&mut self.gpads);
        self.pads.extend(gp);
        self.emit_body();
        self.finish_osr_exits();
        let dead: Vec<(usize, ir::Block)> = self.blocks.iter().filter(|(_, b)| !self.b.func.layout.is_block_inserted(**b)).map(|(p, b)| (*p, *b)).collect();
        for (dpc, blk) in dead {
            if overture_base::log::enabled(overture_base::log::Level::Debug, "emit") {
                overture_base::log::debug("emit", format_args!("dead bail target pc={} op={:?} depth={}", dpc, self.code.ops[dpc], self.plan.depth[dpc]));
            }
            self.b.switch_to_block(blk);
            self.b.ins().trap(TrapCode::unwrap_user(7));
        }

        self.b.switch_to_block(self.unwind_exit);
        self.gen_cleanup();
        let base = self.addr(0);
        let tot = self.iconst32(self.total as i64);
        let exc = self.exc();
        let out = self.out;
        if self.resumable {
            let ra = self.addr(self.ret_idx.unwrap());
            let st = self.call("ov_r_unwind", &[base, tot, exc, out, ra]).unwrap();
            self.release_env();
            self.b.ins().return_(&[st]);
            self.b.seal_all_blocks();
            self.b.finalize(frontend);
            return;
        }
        self.call("ov_f_unwind", &[base, tot, exc, out]);
        self.release_env();
        if self.num_arity.is_some() {
            let fl = self.b.ins().iconst(types::I8, 1);
            let vm = self.vm;
            self.b.ins().store(TRUSTED, fl, vm, overture_engine::fast::VM_NFLAG);
            let z = self.b.ins().f64const(0.0);
            self.b.ins().return_(&[z]);
        } else {
            let one = self.iconst32(1);
            self.b.ins().return_(&[one]);
        }
        self.b.seal_all_blocks();
        self.b.finalize(frontend);
    }

    fn try_typed_jump(&mut self, pc: usize, t: usize) -> bool {
        if !self.spec || self.no_tjoin || t <= pc || self.osr_pc == Some(t) || self.tgen.contains(&t) || self.fused_join.is_some() || self.skip_to.is_some() {
            return false;
        }
        let d = self.plan.depth[t];
        if d < 1 || d as usize != self.stack.len() || !self.jfwd.get(t).copied().unwrap_or(false) || !self.blocks.contains_key(&t) {
            return false;
        }
        let Some((kind, x)) = Self::opd_kind(self.stack.last().copied()) else { return false };
        if let Some(&(jb, p, k)) = self.tjoin.get(&t) {
            let pty = self.b.func.dfg.value_type(p);
            let y = if k == kind && self.b.func.dfg.value_type(x) == pty {
                x
            } else if k == 0 && kind == 1 && pty == types::F64 {
                self.int_to_f64(x)
            } else {
                return false;
            };
            self.stack.pop();
            self.materialize_all();
            self.stack.push(Self::mk_opd(k, y));
            self.b.ins().jump(jb, &[y.into()]);
            return true;
        }
        let top = self.stack.pop().unwrap();
        self.materialize_all();
        self.stack.push(top);
        let jb = self.blk();
        let ty = self.b.func.dfg.value_type(x);
        let p = self.b.append_block_param(jb, ty);
        self.b.ins().jump(jb, &[x.into()]);
        self.tjoin.insert(t, (jb, p, kind));
        true
    }

    fn opd_kind(o: Option<Opd>) -> Option<(u8, Value)> {
        match o {
            Some(Opd::Num(x)) => Some((0, x)),
            Some(Opd::Int(x)) => Some((1, x)),
            Some(Opd::Bool(x)) => Some((2, x)),
            _ => None,
        }
    }

    fn mk_opd(kind: u8, v: Value) -> Opd {
        match kind {
            0 => Opd::Num(v),
            1 => Opd::Int(v),
            _ => Opd::Bool(v),
        }
    }

    fn enter_typed_join(&mut self, pc: usize, blk: ir::Block, jb: ir::Block, p: Value, kind: u8) {
        let depth = self.plan.depth[pc] as usize;
        let mut typed = !self.tgen.contains(&pc);
        if !self.terminated {
            let same = match Self::opd_kind(self.stack.last().copied()).filter(|_| typed) {
                Some((k, y)) if k == kind && self.b.func.dfg.value_type(y) == self.b.func.dfg.value_type(p) => Some(y),
                _ => None,
            };
            if let Some(y) = same {
                let top = self.stack.pop().unwrap();
                self.materialize_all();
                self.stack.push(top);
                self.b.ins().jump(jb, &[y.into()]);
            } else {
                self.materialize_all();
                self.b.ins().jump(blk, &[]);
                typed = false;
            }
        }
        if typed {
            self.b.switch_to_block(jb);
            self.terminated = false;
            self.stack = vec![Opd::Mem; depth - 1];
            self.stack.push(Self::mk_opd(kind, p));
        } else {
            self.b.switch_to_block(jb);
            let a = self.pos(depth - 1);
            match kind {
                0 => self.box_num(a, p),
                1 => {
                    let f = self.int_to_f64(p);
                    self.box_num(a, f);
                }
                _ => self.store_bool(a, p),
            }
            self.b.ins().jump(blk, &[]);
            self.b.switch_to_block(blk);
            self.terminated = false;
            self.stack = vec![Opd::Mem; depth];
        }
        if let Some(d) = self.plan.entry_da.get(&pc) {
            self.da = d.clone();
        }
    }

    fn emit_body(&mut self) {
        let n = self.code.ops.len();
        if self.resumable {
            self.pads_done.clear();
        }
        let mut jumped = vec![false; n + 1];
        self.jump_preds = vec![0; n + 1];
        self.jfwd = vec![true; n + 1];
        self.tgen.clear();
        self.tjoin.clear();
        for q in 0..n {
            if self.plan.depth[q] >= 0 {
                if let Some(t) = super::plan::target_of(&self.code.ops[q]) {
                    jumped[t as usize] = true;
                    self.jump_preds[t as usize] += 1;
                    if !matches!(self.code.ops[q], Op::Jump(_)) || t as usize <= q {
                        self.jfwd[t as usize] = false;
                    }
                }
            }
        }
        for pc in 0..n {
            if self.plan.depth[pc] < 0 {
                continue;
            }
            if let Some(t) = self.skip_to {
                if pc == t {
                    self.skip_to = None;
                }
                continue;
            }
            let fall_only = pc > 0 && !jumped[pc] && !self.terminated && self.spec && matches!(self.code.ops[pc - 1], Op::HofElem(_));
            if self.fused_join == Some(pc) {
                self.fused_join = None;
            } else if fall_only {
                self.known.clear();
        self.wchk.clear();
                self.fwd.clear();
                self.tdz_ok.clear();
                self.clean.clear();
            } else if let Some(blk) = self.blocks.get(&pc).copied() {
                self.known.clear();
        self.wchk.clear();
                self.fwd.clear();
                self.tdz_ok.clear();
                self.clean.clear();
                if let Some((jb, p, kind)) = self.tjoin.remove(&pc) {
                    self.enter_typed_join(pc, blk, jb, p, kind);
                } else {
                    if !self.terminated {
                        self.materialize_all();
                        self.b.ins().jump(blk, &[]);
                    }
                    self.b.switch_to_block(blk);
                    self.terminated = false;
                    self.stack = vec![Opd::Mem; self.plan.depth[pc] as usize];
                    if let Some(d) = self.plan.entry_da.get(&pc) {
                        self.da = d.clone();
                    }
                }
            }
            if self.skip == Some(pc) {
                self.skip = None;
                continue;
            }
            if self.terminated {
                continue;
            }
            self.cur_pc = pc;
            self.op(pc);
            self.track_da(pc);
        }
        self.terminated = true;
        self.skip = None;
        let left: Vec<ir::Block> = self.tjoin.drain().map(|(_, v)| v.0).collect();
        for jb in left {
            self.b.switch_to_block(jb);
            self.b.ins().trap(TrapCode::unwrap_user(9));
        }
        self.emit_catch_pads();
    }

    fn catch_block(&mut self, pc: usize) -> ir::Block {
        let Some(ts) = self.plan.try_at.get(pc).copied().flatten() else { return self.unwind_exit };
        if let Some((_, b)) = self.pads.iter().find(|(t, _)| *t == ts) {
            return *b;
        }
        if self.resumable {
            if let Some((_, b)) = self.pads_done.iter().find(|(t, _)| *t == ts) {
                return *b;
            }
        }
        let b = self.blk();
        self.b.set_cold_block(b);
        self.pads.push((ts, b));
        b
    }

    fn emit_catch_pads(&mut self) {
        loop {
        let pads = std::mem::take(&mut self.pads);
        if pads.is_empty() {
            break;
        }
        for (ts, blk) in pads {
            if self.resumable {
                self.pads_done.push((ts, blk));
            }
            let Op::TryStart(t) = self.code.ops[ts] else { continue };
            let below = overture_engine::bytecode::loop_value_below(&self.code.ops, ts);
            let sp = self.plan.depth[ts] as usize;
            self.b.switch_to_block(blk);
            if self.resumable && !matches!(self.code.ops.get(t as usize), Some(Op::Gosub(_)) | Some(Op::IterCloseSilent)) {
                let exc = self.exc();
                let empty = self.tag_eq(exc, 8);
                let outer = self.catch_block(ts);
                let go = self.blk();
                self.b.ins().brif(empty, outer, &[], go, &[]);
                self.b.switch_to_block(go);
            }
            let mut sids: Vec<usize> = Vec::new();
            for pc in 0..self.code.ops.len() {
                if self.plan.depth[pc] >= 0 && self.plan.try_at[pc] == Some(ts) {
                    for s in self.plan.scopes[pc].iter().skip(self.plan.scopes[ts].len()) {
                        if !sids.contains(s) {
                            sids.push(*s);
                        }
                    }
                }
            }
            let locals: Vec<usize> = (0..self.plan.locals.len()).filter(|l| sids.contains(&self.plan.locals[*l].sid) && self.mem_of[*l].is_some()).collect();
            for l in locals {
                let a = self.mem_local(l);
                self.drop_at(a);
                self.store_tag(a, 0);
            }
            if let Some(v) = self.try_env.get(&ts).copied() {
                let e = self.b.use_var(v);
                self.b.def_var(self.cur_env, e);
            }
            let base = self.pos(sp);
            let cnt = self.iconst32((self.plan.max_depth - sp) as i64);
            self.call("ov_f_cleanup", &[base, cnt]);
            let exc = self.exc();
            let base = self.pos(sp - below);
            self.copy_val(base, exc);
            self.store_tag(exc, 0);
            let tb = self.target(t);
            self.b.ins().jump(tb, &[]);
        }
        }
    }

    fn emit_pad(&mut self, start: usize) {
        let n = self.code.ops.len();
        self.skip = None;
        self.skip_to = None;
        self.fused_join = None;
        let mut pc = start;
        while pc < n {
            if pc != start {
                if let Some(blk) = self.blocks.get(&pc).copied() {
                    if !self.terminated {
                        self.materialize_all();
                        self.preheader(pc);
                        self.b.ins().jump(blk, &[]);
                        self.terminated = true;
                    }
                    return;
                }
            }
            if let Some(t) = self.skip_to {
                if pc == t {
                    self.skip_to = None;
                }
                pc += 1;
                continue;
            }
            if self.fused_join == Some(pc) {
                self.fused_join = None;
            }
            if self.skip == Some(pc) {
                self.skip = None;
                pc += 1;
                continue;
            }
            if self.terminated {
                return;
            }
            self.cur_pc = pc;
            self.op(pc);
            self.track_da(pc);
            pc += 1;
        }
        self.terminated = true;
    }

    fn track_da(&mut self, pc: usize) {
        if self.da.is_empty() {
            return;
        }
        match &self.code.ops[pc] {
            Op::SetVar(h, s) | Op::InitVar(h, s) => {
                if let Ok(l) = self.local_index(pc, *h, *s) {
                    self.da[l / 64] |= 1 << (l % 64);
                }
            }
            Op::PushScope(_) => {
                if let Some(b) = self.plan.base.get(&pc).copied() {
                    let cnt = self.plan.locals.iter().filter(|l| l.sid == pc).count();
                    for i in 0..cnt {
                        let l = b + i;
                        self.da[l / 64] &= !(1 << (l % 64));
                    }
                }
            }
            _ => {}
        }
    }

    fn exits_loop(&self, pc: usize, t: usize) -> bool {
        if t <= pc {
            return false;
        }
        self.code.ops.iter().enumerate().any(|(q, o)| q > pc && q < t && self.plan.depth[q] >= 0 && matches!(o, Op::Jump(h) if (*h as usize) <= pc))
    }

    fn target(&self, t: u32) -> ir::Block {
        self.blocks[&(t as usize)]
    }

    fn jump_to(&mut self, from_pc: usize, t: u32) {
        let blk = self.target(t);
        if (t as usize) <= from_pc {
            let bud = self.b.use_var(self.budget);
            let nb = self.b.ins().iadd_imm_s(bud, -1);
            self.b.def_var(self.budget, nb);
            let zero = self.b.ins().icmp_imm(IntCC::Equal, nb, 0);
            let tick = self.blk();
            self.b.ins().brif(zero, tick, &[], blk, &[]);
            self.b.switch_to_block(tick);
            let vm = self.vm;
            let exc = self.exc();
            let ctx = self.ctx;
            let osr = self.osr_ok();
            let land = self.land_cell.filter(|_| osr);
            let pcv = self.iconst32(if osr && land.is_none() { t as i64 } else { -1 });
            let st = self.call("ov_f_tick", &[vm, exc, ctx, pcv]).unwrap();
            if osr && land.is_none() {
                let is2 = self.b.ins().icmp_imm(IntCC::Equal, st, 2);
                let ob = self.blk();
                let cb = self.blk();
                self.b.ins().brif(is2, ob, &[], cb, &[]);
                self.b.switch_to_block(ob);
                self.emit_osr_exit();
                self.b.switch_to_block(cb);
            }
            let handler = self.unwind;
            self.unwind = self.unwind_exit;
            self.check(st);
            self.unwind = handler;
            if let Some(cell) = land {
                let mut sig = Signature::new(self.cc);
                sig.params.push(AbiParam::new(types::I64));
                sig.params.push(AbiParam::new(types::I32));
                sig.returns.push(AbiParam::new(types::I64));
                let sr = self.b.import_signature(sig);
                let fp = self.b.ins().iconst(types::I64, crate::ssa::land::ov_ssa_land_tick as *const () as i64);
                let cv = self.b.ins().iconst(types::I64, cell as i64);
                let tv = self.iconst32(t as i64);
                let call = self.b.ins().call_indirect(sr, fp, &[cv, tv]);
                let f = self.b.inst_results(call)[0];
                let ob = self.blk();
                let cb = self.blk();
                self.b.ins().brif(f, ob, &[], cb, &[]);
                self.b.switch_to_block(ob);
                self.emit_osr_exit_to(Some(f));
                self.b.switch_to_block(cb);
            }
            let r = self.iconst32(1024);
            self.b.def_var(self.budget, r);
            self.b.ins().jump(blk, &[]);
        } else {
            self.b.ins().jump(blk, &[]);
        }
    }

    fn arith_kind(op: &Op) -> Option<Kind> {
        Some(match op {
            Op::Add => Kind::Add,
            Op::Sub => Kind::Sub,
            Op::Mul => Kind::Mul,
            Op::Div => Kind::Div,
            Op::Mod => Kind::Mod,
            Op::Exp => Kind::Exp,
            Op::BitAnd => Kind::And,
            Op::BitOr => Kind::Or,
            Op::BitXor => Kind::Xor,
            Op::Shl => Kind::Shl,
            Op::Shr => Kind::Shr,
            Op::UShr => Kind::UShr,
            _ => return None,
        })
    }

    fn const_f64(&self, v: Value) -> Option<f64> {
        match self.b.func.dfg.value_def(v) {
            ir::ValueDef::Result(inst, _) => match self.b.func.dfg.insts[inst] {
                ir::InstructionData::UnaryIeee64 { imm, .. } => Some(f64::from_bits(imm.bits())),
                _ => None,
            },
            _ => None,
        }
    }

    fn pow2(c: f64) -> Option<u32> {
        if c >= 1.0 && c <= 1073741824.0 && c.fract() == 0.0 && (c as u64).is_power_of_two() {
            Some(c as u32)
        } else {
            None
        }
    }

    fn fcompute(&mut self, k: Kind, x: Value, y: Value) -> Value {
        match k {
            Kind::Add => self.b.ins().fadd(x, y),
            Kind::Sub => self.b.ins().fsub(x, y),
            Kind::Mul => self.b.ins().fmul(x, y),
            Kind::Div => {
                if let Some(c) = self.const_f64(y).and_then(Self::pow2) {
                    let r = self.b.ins().f64const(1.0 / c as f64);
                    self.b.ins().fmul(x, r)
                } else {
                    self.b.ins().fdiv(x, y)
                }
            }
            Kind::Mod => {
                let xi = self.b.ins().fcvt_to_sint_sat(types::I64, x);
                let r = match self.const_f64(y).filter(|c| c.fract() == 0.0 && *c != 0.0 && c.abs() < 2e9) {
                    Some(c) => {
                        let ci = self.b.ins().iconst(types::I64, c.abs() as i64);
                        self.b.ins().srem(xi, ci)
                    }
                    None => {
                        let yi = self.b.ins().fcvt_to_sint_sat(types::I64, y);
                        let x32 = self.b.ins().ireduce(types::I32, xi);
                        let y32 = self.b.ins().ireduce(types::I32, yi);
                        let xs = self.b.ins().sextend(types::I64, x32);
                        let ys = self.b.ins().sextend(types::I64, y32);
                        let fx = self.b.ins().icmp(IntCC::Equal, xs, xi);
                        let fy = self.b.ins().icmp(IntCC::Equal, ys, yi);
                        let nm = self.b.ins().icmp_imm(IntCC::NotEqual, y32, -1);
                        let f2 = self.b.ins().band(fx, fy);
                        let fits = self.b.ins().band(f2, nm);
                        let (n32, n64, j) = (self.blk(), self.blk(), self.blk());
                        self.b.append_block_param(j, types::I64);
                        self.b.ins().brif(fits, n32, &[], n64, &[]);
                        self.b.switch_to_block(n32);
                        let r32 = self.b.ins().srem(x32, y32);
                        let r = self.b.ins().sextend(types::I64, r32);
                        self.b.ins().jump(j, &[r.into()]);
                        self.b.switch_to_block(n64);
                        let r = self.b.ins().srem(xi, yi);
                        self.b.ins().jump(j, &[r.into()]);
                        self.b.switch_to_block(j);
                        self.b.block_params(j)[0]
                    }
                };
                let rf = self.b.ins().fcvt_from_sint(types::F64, r);
                self.b.ins().fcopysign(rf, x)
            }
            _ => {
                let xi = self.b.ins().fcvt_to_sint_sat(types::I64, x);
                let yi = self.b.ins().fcvt_to_sint_sat(types::I64, y);
                let x32 = self.b.ins().ireduce(types::I32, xi);
                let y32 = self.b.ins().ireduce(types::I32, yi);
                let (r, unsigned) = match k {
                    Kind::And => (self.b.ins().band(x32, y32), false),
                    Kind::Or => (self.b.ins().bor(x32, y32), false),
                    Kind::Xor => (self.b.ins().bxor(x32, y32), false),
                    Kind::Shl => (self.b.ins().ishl(x32, y32), false),
                    Kind::Shr => (self.b.ins().sshr(x32, y32), false),
                    _ => (self.b.ins().ushr(x32, y32), true),
                };
                let r64 = if unsigned {
                    self.b.ins().uextend(types::I64, r)
                } else {
                    self.b.ins().sextend(types::I64, r)
                };
                self.b.ins().fcvt_from_sint(types::F64, r64)
            }
        }
    }

    pub(super) fn i32_exact(&mut self, x: Value) -> (Value, Value) {
        let xi = self.b.ins().fcvt_to_sint_sat(types::I32, x);
        let back = self.b.ins().fcvt_from_sint(types::F64, xi);
        let bb = self.b.ins().bitcast(types::I64, MemFlagsData::new(), back);
        let bx = self.b.ins().bitcast(types::I64, MemFlagsData::new(), x);
        let exact = self.b.ins().icmp(IntCC::Equal, bb, bx);
        let nm = self.b.ins().icmp_imm(IntCC::NotEqual, xi, i32::MIN as i64);
        let ok = self.b.ins().band(exact, nm);
        (xi, ok)
    }

    fn exact_int(&mut self, x: Value) -> Value {
        let xi = self.b.ins().fcvt_to_sint_sat(types::I64, x);
        let back = self.b.ins().fcvt_from_sint(types::F64, xi);
        self.b.ins().fcmp(FloatCC::Equal, back, x)
    }

    fn mod_ok(&mut self, x: Value, y: Value) -> Value {
        let xi = self.b.ins().fcvt_to_sint_sat(types::I64, x);
        let yi = self.b.ins().fcvt_to_sint_sat(types::I64, y);
        let ynz = self.b.ins().icmp_imm(IntCC::NotEqual, yi, 0);
        let xnm = self.b.ins().icmp_imm(IntCC::NotEqual, xi, i64::MIN);
        self.b.ins().band(ynz, xnm)
    }

    fn spec_numeric(&mut self, k: Kind, x: Value, y: Value) -> Value {
        let (e1, e2) = (self.exact_int(x), self.exact_int(y));
        let mut e = self.b.ins().band(e1, e2);
        if k == Kind::Mod {
            let p = self.mod_ok(x, y);
            e = self.b.ins().band(e, p);
        }
        let fast = self.blk();
        let slow = self.blk();
        let join = self.blk();
        self.b.append_block_param(join, types::F64);
        self.b.ins().brif(e, fast, &[], slow, &[]);
        self.b.switch_to_block(fast);
        let r = self.fcompute(k, x, y);
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(slow);
        let op = self.iconst32(k.code());
        let r = self.call("ov_f_numop", &[op, x, y]).unwrap();
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn spec_binary(&mut self, cmp_cc: Option<FloatCC>, kind: Option<Kind>, helper_code: i64) -> bool {
        let n = self.stack.len();
        let (ia, ib) = (n - 2, n - 1);
        let (oa, ob) = (self.stack[ia], self.stack[ib]);
        let okind = |o: Opd| matches!(o, Opd::Num(_) | Opd::Bool(_) | Opd::Mem | Opd::Ref(..));
        if !okind(oa) || !okind(ob) {
            return false;
        }
        let any_num = matches!(oa, Opd::Num(_) | Opd::Bool(_)) || matches!(ob, Opd::Num(_) | Opd::Bool(_));
        let eligible = match (kind, cmp_cc) {
            (Some(Kind::Exp), _) => false,
            (Some(Kind::Add), _) => any_num || self.want_num(self.cur_pc),
            (Some(_), _) => true,
            (None, Some(_)) => (4..=7).contains(&helper_code) && any_num,
            _ => false,
        };
        if !eligible {
            return false;
        }
        let pc = self.cur_pc;
        let x = self.arith_operand(ia, pc);
        let y = self.arith_operand(ib, pc);
        if kind == Some(Kind::Add) {
            self.prof_exec();
        }
        self.stack.truncate(n - 2);
        if let Some(cc) = cmp_cc {
            let r = self.b.ins().fcmp(cc, x, y);
            self.stack.push(Opd::Bool(r));
        } else {
            let k = kind.unwrap();
            let r = if k.is_bit() || k == Kind::Mod { self.spec_numeric(k, x, y) } else { self.fcompute(k, x, y) };
            self.stack.push(Opd::Num(r));
        }
        true
    }

    fn binary_dispatch(&mut self, is_cmp: bool, cmp_cc: Option<FloatCC>, kind: Option<Kind>, helper_code: i64) {
        if self.spec && self.spec_binary(cmp_cc, kind, helper_code) {
            return;
        }
        let n = self.stack.len();
        let (ia, ib) = (n - 2, n - 1);
        let (oa, ob) = (self.stack[ia], self.stack[ib]);
        let both_num = matches!((oa, ob), (Opd::Num(_), Opd::Num(_)));
        let fast_ok = match (kind, cmp_cc) {
            (Some(k), _) => k.has_fast(),
            (None, Some(_)) => true,
            _ => false,
        };
        let needs_guard = kind.map(|k| k.is_bit() || k == Kind::Mod).unwrap_or(false);
        let bool_involved = matches!(oa, Opd::Bool(_)) || matches!(ob, Opd::Bool(_));

        if both_num && fast_ok {
            let (x, y) = (self.num_of(ia).unwrap(), self.num_of(ib).unwrap());
            self.stack.truncate(n - 2);
            if let Some(cc) = cmp_cc {
                let r = self.b.ins().fcmp(cc, x, y);
                self.stack.push(Opd::Bool(r));
            } else {
                let k = kind.unwrap();
                let r = if needs_guard { self.spec_numeric(k, x, y) } else { self.fcompute(k, x, y) };
                self.stack.push(Opd::Num(r));
            }
            return;
        }

        let join = self.blk();
        if is_cmp {
            self.b.append_block_param(join, types::I8);
        }
        let slow = self.blk();

        if fast_ok && !bool_involved {
            let mut cond: Option<Value> = None;
            for (i, o) in [(ia, oa), (ib, ob)] {
                if matches!(o, Opd::Mem | Opd::Ref(..)) {
                    let a = match o {
                        Opd::Ref(_, src) => src,
                        _ => self.pos(i),
                    };
                    let t = self.tag_eq(a, 3);
                    cond = Some(match cond {
                        None => t,
                        Some(c) => self.b.ins().band(c, t),
                    });
                }
            }
            let load = self.blk();
            match cond {
                Some(c) => {
                    self.b.ins().brif(c, load, &[], slow, &[]);
                }
                None => {
                    self.b.ins().jump(load, &[]);
                }
            }
            self.b.switch_to_block(load);
            let x = match oa {
                Opd::Num(v) => v,
                Opd::Ref(_, a) => self.unbox_num(a),
                _ => {
                    let a = self.pos(ia);
                    self.unbox_num(a)
                }
            };
            let y = match ob {
                Opd::Num(v) => v,
                Opd::Ref(_, a) => self.unbox_num(a),
                _ => {
                    let a = self.pos(ib);
                    self.unbox_num(a)
                }
            };
            let fastb = self.blk();
            if needs_guard {
                let (e1, e2) = (self.exact_int(x), self.exact_int(y));
                let mut e = self.b.ins().band(e1, e2);
                if kind == Some(Kind::Mod) {
                    let p = self.mod_ok(x, y);
                    e = self.b.ins().band(e, p);
                }
                self.b.ins().brif(e, fastb, &[], slow, &[]);
            } else {
                self.b.ins().jump(fastb, &[]);
            }
            self.b.switch_to_block(fastb);
            self.prof_exec();
            if let Some(cc) = cmp_cc {
                let r = self.b.ins().fcmp(cc, x, y);
                self.b.ins().jump(join, &[r.into()]);
            } else {
                let r = self.fcompute(kind.unwrap(), x, y);
                let a = self.pos(ia);
                self.box_num(a, r);
                self.b.ins().jump(join, &[]);
            }
        } else {
            self.b.ins().jump(slow, &[]);
        }

        self.b.switch_to_block(slow);
        self.materialize(ia);
        self.materialize(ib);
        let (a, bb) = (self.pos(ia), self.pos(ib));
        self.prof_slow(a, bb);
        if is_cmp && (0..=3).contains(&helper_code) {
            let call = self.blk();
            self.str_eq_fast(a, bb, helper_code % 2 == 0, join, call);
            self.b.switch_to_block(call);
        }
        let (vm, exc) = (self.vm, self.exc());
        if is_cmp && (helper_code == 2 || helper_code == 3) {
            let callb = self.blk();
            self.strict_eq_inline(a, bb, helper_code == 3, join, callb);
            self.b.switch_to_block(callb);
        }
        let op = self.iconst32(helper_code);
        if is_cmp {
            let r = self.call("ov_f_cmp", &[vm, op, a, bb, exc]).unwrap();
            let err = self.b.ins().icmp_imm(IntCC::Equal, r, 2);
            let okb = self.blk();
            self.b.ins().brif(err, self.unwind, &[], okb, &[]);
            self.b.switch_to_block(okb);
            let r8 = self.b.ins().ireduce(types::I8, r);
            self.b.ins().jump(join, &[r8.into()]);
        } else {
            let st = self.call("ov_f_binop", &[vm, op, a, bb, a, exc]).unwrap();
            let okb = self.blk();
            self.b.ins().brif(st, self.unwind, &[], okb, &[]);
            self.b.switch_to_block(okb);
            self.b.ins().jump(join, &[]);
        }
        self.b.switch_to_block(join);
        self.stack.truncate(n - 2);
        if is_cmp {
            let v = self.b.block_params(join)[0];
            self.stack.push(Opd::Bool(v));
        } else {
            self.stack.push(Opd::Mem);
        }
    }

    fn num_unary(&mut self, f: u8, x: Value) -> Value {
        match f {
            0 => self.b.ins().fneg(x),
            2 => {
                let one = self.b.ins().f64const(1.0);
                self.b.ins().fadd(x, one)
            }
            3 => {
                let one = self.b.ins().f64const(-1.0);
                self.b.ins().fadd(x, one)
            }
            _ => x,
        }
    }

    fn unary(&mut self, op: &Op) {
        let n = self.stack.len();
        let i = n - 1;
        let o = self.stack[i];
        let (code, fast): (i64, Option<u8>) = match op {
            Op::Neg => (0, Some(0)),
            Op::Plus => (1, Some(1)),
            Op::BitNot => (3, None),
            Op::Typeof => (4, None),
            Op::Inc => (5, Some(2)),
            Op::Dec => (6, Some(3)),
            _ => (7, Some(1)),
        };
        if let (Opd::Num(x), Some(f)) = (o, fast) {
            let r = self.num_unary(f, x);
            self.stack[i] = Opd::Num(r);
            return;
        }
        if let (true, Some(f), Opd::Mem | Opd::Ref(..)) = (self.spec, fast, o) {
            let pcc = self.cur_pc;
            let x = self.guard_num_operand(i, pcc);
            let r = self.num_unary(f, x);
            self.stack[i] = Opd::Num(r);
            return;
        }
        self.materialize(i);
        let a = self.pos(i);
        if let Some(f) = fast {
            let isn = self.tag_eq(a, 3);
            let fastb = self.blk();
            let slow = self.blk();
            let join = self.blk();
            self.b.ins().brif(isn, fastb, &[], slow, &[]);
            self.b.switch_to_block(fastb);
            if f != 1 {
                let x = self.unbox_num(a);
                let r = self.num_unary(f, x);
                self.b.ins().store(TRUSTED, r, a, 0);
            }
            self.b.ins().jump(join, &[]);
            self.b.switch_to_block(slow);
            self.unop_helper(code, a);
            self.b.ins().jump(join, &[]);
            self.b.switch_to_block(join);
        } else {
            self.unop_helper(code, a);
        }
    }

    fn unop_helper(&mut self, code: i64, a: Value) {
        let (vm, exc) = (self.vm, self.exc());
        let c = self.iconst32(code);
        let st = self.call("ov_f_unop", &[vm, c, a, exc]).unwrap();
        self.check(st);
    }

    fn helper_stmt(&mut self, name: &'static str, extra: &[i64], base: Value, with_ctx: bool) {
        let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
        let mut args = vec![vm];
        if with_ctx {
            args.push(ctx);
        }
        for e in extra {
            let v = self.iconst32(*e);
            args.push(v);
        }
        args.push(base);
        args.push(exc);
        let st = self.call(name, &args).unwrap();
        self.check(st);
    }


    fn drop_call_args(&mut self, base: usize, nh: &[bool]) {
        let a = self.pos(base + 1);
        self.drop_at(a);
        for (k, skip) in nh.iter().enumerate() {
            if !*skip {
                let a = self.pos(base + 2 + k);
                self.drop_at(a);
            }
        }
    }

    fn drop_range(&mut self, from: usize, to: usize) {
        for i in from..to {
            let a = self.pos(i);
            self.drop_at(a);
        }
    }

    pub fn set_layout(&mut self, l: Option<overture_engine::layout::Layout>) {
        self.layout = l;
    }

    fn literal_width(&self, pc: usize) -> usize {
        let d = self.plan.depth[pc];
        let mut n = 0;
        for k in pc + 1..self.code.ops.len() {
            if self.plan.depth[k] >= 0 && self.plan.depth[k] <= d {
                break;
            }
            if matches!(self.code.ops[k], Op::InitProp(_)) && self.plan.depth[k] == d + 2 {
                n += 1;
            }
        }
        n.min(64)
    }

    fn next_is_pop(&self, pc: usize) -> bool {
        pc + 1 < self.code.ops.len()
            && matches!(self.code.ops[pc + 1], Op::Pop)
            && !self.plan.leaders[pc + 1]
            && self.plan.depth[pc + 1] >= 0
            && !self.blocks.contains_key(&(pc + 1))
            && !self.gmap.contains_key(&(pc + 1))
    }

    fn str_eq_next(&self, pc: usize) -> bool {
        pc + 1 < self.code.ops.len()
            && matches!(self.code.ops[pc + 1], Op::StrictEq | Op::StrictNe)
            && !self.plan.leaders[pc + 1]
            && self.plan.depth[pc + 1] >= 0
            && !self.blocks.contains_key(&(pc + 1))
            && !self.gmap.contains_key(&(pc + 1))
            && !self.stack.is_empty()
    }

    fn plain_next(&self, q: usize) -> bool {
        q < self.code.ops.len() && !self.plan.leaders[q] && self.plan.depth[q] >= 0 && !self.blocks.contains_key(&q) && !self.gmap.contains_key(&q)
    }

    fn typeof_is_next(&self, pc: usize) -> bool {
        self.plain_next(pc + 1)
            && self.plain_next(pc + 2)
            && matches!(self.code.ops[pc + 1], Op::Str(_))
            && matches!(self.code.ops[pc + 2], Op::StrictEq | Op::StrictNe)
            && !self.stack.is_empty()
    }

    fn emit_typeof_is(&mut self, pc: usize) {
        let Op::Str(idx) = self.code.ops[pc + 1] else { unreachable!() };
        let ne = matches!(self.code.ops[pc + 2], Op::StrictNe);
        let lit = self.code.strs[idx as usize].units();
        let is = |s: &str| lit.len() == s.len() && lit.iter().zip(s.bytes()).all(|(u, b)| *u == b as u16);
        let i = self.stack.len() - 1;
        let r = match self.stack[i] {
            Opd::Num(_) | Opd::Int(_) => {
                let k = is("number") as i64;
                self.b.ins().iconst(types::I8, k)
            }
            Opd::Bool(_) => {
                let k = is("boolean") as i64;
                self.b.ins().iconst(types::I8, k)
            }
            o => {
                let (a, owned) = match o {
                    Opd::Ref(_, src) => (src, false),
                    _ => (self.pos(i), true),
                };
                let (vm, ctx, k) = (self.vm, self.ctx, self.iconst32(idx as i64));
                let r = self.call("ov_f_typeof_is", &[vm, ctx, k, a]).unwrap();
                let r8 = self.b.ins().ireduce(types::I8, r);
                if owned {
                    self.drop_at(a);
                    self.store_tag(a, 0);
                }
                r8
            }
        };
        let r = if ne { self.b.ins().bxor_imm_u(r, 1) } else { r };
        self.stack[i] = Opd::Bool(r);
        self.skip_to = Some(pc + 2);
    }

    pub(super) fn str_eq_const(&mut self, a: Value, idx: u32, raw: bool) -> Value {
        let join = self.blk();
        self.b.append_block_param(join, types::I8);
        let slow = self.blk();
        match self.layout.filter(|l| l.code_strs != 0) {
            Some(l) => {
                let w = self.b.ins().load(types::I64, TRUSTED, a, 0);
                let code = self.b.ins().load(types::I64, TRUSTED, self.ctx, 0);
                let sp = self.b.ins().load(types::I64, TRUSTED, code, l.code_strs as i32);
                let k = self.b.ins().load(types::I64, TRUSTED, sp, idx as i32 * 8);
                let same = self.b.ins().icmp(IntCC::Equal, w, k);
                let one = self.b.ins().iconst(types::I8, 1);
                let c1 = self.blk();
                self.b.ins().brif(same, join, &[one.into()], c1, &[]);
                self.b.switch_to_block(c1);
                let sh = self.mask_ptr(w);
                let kh = self.mask_ptr(k);
                let sl = self.b.ins().load(types::I32, TRUSTED, sh, l.str_len as i32);
                let kl = self.b.ins().load(types::I32, TRUSTED, kh, l.str_len as i32);
                let lne = self.b.ins().icmp(IntCC::NotEqual, sl, kl);
                let zero = self.b.ins().iconst(types::I8, 0);
                let c2 = self.blk();
                self.b.ins().brif(lne, join, &[zero.into()], c2, &[]);
                self.b.switch_to_block(c2);
                let sm = self.b.ins().load(types::I32, TRUSTED, sh, l.str_meta as i32);
                let km = self.b.ins().load(types::I32, TRUSTED, kh, l.str_meta as i32);
                let both = self.b.ins().band(sm, km);
                let atoms = self.b.ins().band_imm(both, l.str_atom as i64);
                self.b.ins().brif(atoms, join, &[zero.into()], slow, &[]);
            }
            None => {
                self.b.ins().jump(slow, &[]);
            }
        }
        self.b.switch_to_block(slow);
        let (ctx, k) = (self.ctx, self.iconst32(idx as i64));
        let r = if raw {
            let f = self.hrefs["ov_f_streq_k"];
            let c = self.b.ins().call(f, &[ctx, k, a]);
            self.b.inst_results(c)[0]
        } else {
            self.call("ov_f_streq_k", &[ctx, k, a]).unwrap()
        };
        let r8 = self.b.ins().ireduce(types::I8, r);
        self.b.ins().jump(join, &[r8.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn dup_str_eq(&mut self, pc: usize) -> bool {
        let Some(Op::Str(idx)) = self.code.ops.get(pc + 1).cloned() else { return false };
        let ne = match self.code.ops.get(pc + 2) {
            Some(Op::StrictEq) => false,
            Some(Op::StrictNe) => true,
            _ => return false,
        };
        if self.stack.is_empty() || !matches!(self.stack.last(), Some(Opd::Mem)) || !self.plain_next(pc + 1) || !self.plain_next(pc + 2) {
            return false;
        }
        let a = self.pos(self.stack.len() - 1);
        let isstr = self.tag_eq(a, 5);
        let cmpb = self.blk();
        let join = self.blk();
        self.b.append_block_param(join, types::I8);
        let zero = self.b.ins().iconst(types::I8, 0);
        self.b.ins().brif(isstr, cmpb, &[], join, &[zero.into()]);
        self.b.switch_to_block(cmpb);
        let r8 = self.str_eq_const(a, idx, false);
        self.b.ins().jump(join, &[r8.into()]);
        self.b.switch_to_block(join);
        let r = self.b.block_params(join)[0];
        let r = if ne { self.b.ins().bxor_imm_u(r, 1) } else { r };
        self.stack.push(Opd::Bool(r));
        self.skip_to = Some(pc + 2);
        true
    }

    fn emit_str_eq(&mut self, pc: usize, idx: u32) {
        let ne = matches!(self.code.ops[pc + 1], Op::StrictNe);
        let i = self.stack.len() - 1;
        let r = match self.stack[i] {
            Opd::Num(_) | Opd::Int(_) | Opd::Bool(_) => self.b.ins().iconst(types::I8, 0),
            o => {
                let (a, owned) = match o {
                    Opd::Ref(_, src) => (src, false),
                    _ => (self.pos(i), true),
                };
                let isstr = self.tag_eq(a, 5);
                let cmpb = self.blk();
                let join = self.blk();
                self.b.append_block_param(join, types::I8);
                let zero = self.b.ins().iconst(types::I8, 0);
                self.b.ins().brif(isstr, cmpb, &[], join, &[zero.into()]);
                self.b.switch_to_block(cmpb);
                let r8 = self.str_eq_const(a, idx, false);
                self.b.ins().jump(join, &[r8.into()]);
                self.b.switch_to_block(join);
                if owned {
                    self.drop_at(a);
                    self.store_tag(a, 0);
                }
                self.b.block_params(join)[0]
            }
        };
        let r = if ne { self.b.ins().bxor_imm_u(r, 1) } else { r };
        self.stack[i] = Opd::Bool(r);
        self.skip = Some(pc + 1);
    }

    fn want_num(&self, pc: usize) -> bool {
        if !self.spec || self.layout.is_none() {
            return false;
        }
        let mut p = pc;
        for _ in 0..8 {
            let Some((c, idx)) = crate::plan::consumer(self.code, p) else { return false };
            match &self.code.ops[c] {
                Op::Add => {
                    let start = if p > 0 && matches!(self.code.ops[p], Op::GetProp(_)) && matches!(self.code.ops[p - 1], Op::GetVar(..)) { p - 1 } else { p };
                    let partner = if idx == 0 { c.checked_sub(1) } else { start.checked_sub(1) };
                    if let Some(q) = partner.filter(|_| p == pc) {
                        if q != p && matches!(self.code.ops[q], Op::Num(_) | Op::Sub | Op::Mul | Op::Div | Op::Mod | Op::Exp | Op::Neg | Op::BitAnd | Op::BitOr | Op::BitXor | Op::Shl | Op::Shr | Op::UShr | Op::BitNot | Op::Inc | Op::Dec | Op::ToNumeric | Op::Plus) && !self.plan.leaders[q + 1] {
                            return true;
                        }
                    }
                    p = c;
                }
                Op::Dup => {
                    return matches!(self.code.ops.get(c + 1), Some(Op::SetVar(h, s) | Op::InitVar(h, s)) if matches!(self.local_index(c + 1, *h, *s), Ok(l) if self.var_s[l].is_some()));
                }
                Op::SetVar(h, s) | Op::InitVar(h, s) => {
                    return matches!(self.local_index(c, *h, *s), Ok(l) if self.var_s[l].is_some());
                }
                op => return crate::plan::use_class(op, idx) == crate::plan::Use::Numeric,
            }
        }
        false
    }

    pub fn set_pred(&mut self, p: std::rc::Rc<crate::predict::FnPred>, tab: ir::GlobalValue) {
        self.pred = Some(p);
        self.shape_tab = Some(tab);
    }

    pub(super) fn t2like(&self) -> bool {
        self.tier2 || (self.pred.is_some() && self.shape_tab.is_some())
    }

    pub(super) fn shape_val(&mut self, shape: u64) -> Value {
        if crate::predict::is_sym(shape) {
            if let Some(gv) = self.shape_tab {
                let base = self.b.ins().symbol_value(types::I64, gv);
                return self.b.ins().load(types::I64, TRUSTED, base, (crate::predict::sym_id(shape) as i64 * 8) as i32);
            }
        }
        self.b.ins().iconst(types::I64, shape as i64)
    }

    pub(super) fn shape_eq(&mut self, sh: Value, shape: u64) -> Value {
        let k = self.shape_val(shape);
        self.b.ins().icmp(IntCC::Equal, sh, k)
    }

    pub fn set_sites(&mut self, calls: Pool, globals: Pool, props: Pool, flag: Option<ir::GlobalValue>, hot: Option<ir::GlobalValue>) {
        self.call_sites = Some(calls);
        self.global_sites = Some(globals);
        self.prop_sites = Some(props);
        self.flag_site = flag;
        self.hot_site = hot;
    }

    pub fn set_prof(&mut self, p: Option<ir::GlobalValue>) {
        self.prof_site = p;
    }

    fn prof_exec(&mut self) {
        let Some(gv) = self.prof_site else { return };
        let base = self.b.ins().symbol_value(types::I64, gv);
        let one = self.b.ins().iconst(types::I8, 1);
        self.b.ins().store(TRUSTED, one, base, (self.cur_pc * 2) as i32);
    }

    fn prof_slow(&mut self, a: Value, bb: Value) {
        let Some(gv) = self.prof_site else { return };
        let base = self.b.ins().symbol_value(types::I64, gv);
        let ta = self.tag_eq(a, 3);
        let tb = self.tag_eq(bb, 3);
        let both = self.b.ins().band(ta, tb);
        let nn = self.b.ins().bxor_imm(both, 1);
        let off = (self.cur_pc * 2) as i32;
        let one = self.b.ins().iconst(types::I8, 1);
        self.b.ins().store(TRUSTED, one, base, off);
        let old = self.b.ins().load(types::I8, TRUSTED, base, off + 1);
        let nv = self.b.ins().bor(old, nn);
        self.b.ins().store(TRUSTED, nv, base, off + 1);
    }

    pub fn set_osr(&mut self, pc: usize, map: Option<OsrMap>) {
        self.osr_pc = Some(pc);
        self.osr_map = map;
    }

    pub fn set_ctx_code(&mut self, p: usize) {
        self.ctx_code = Some(p);
    }

    pub fn set_landing(&mut self, pcs: Vec<usize>, cell: usize) {
        self.landing = Some(pcs);
        if cell != 0 && overture_base::options().ssa_osr {
            self.land_cell = Some(cell);
        }
    }

    fn emit_landing_entry(&mut self) {
        let mut pcs = self.landing.clone().unwrap_or_default();
        pcs.sort_unstable();
        pcs.dedup();
        let (frame, xfer) = (self.osr_frame, self.osr_xfer);
        let fresh = self.blk();
        let mut sw = crate::b3emit::cl::frontend::Switch::new();
        let mut entries = Vec::new();
        for &pc in &pcs {
            if pc >= self.code.ops.len() || self.plan.depth[pc] < 0 {
                continue;
            }
            let eb = self.blk();
            sw.set_entry(pc as u128, eb);
            entries.push((pc, eb));
        }
        let sel = self.land_pc;
        sw.emit(&mut self.b, sel, fresh);
        for (pc, eb) in entries {
            self.b.switch_to_block(eb);
            if let Some(g) = self.gen_ss {
                let a = self.b.ins().stack_addr(types::I64, g, 0);
                let z = self.b.ins().iconst(types::I8, 0);
                self.b.ins().store(TRUSTED, z, a, 0);
            }
            let live = self.stack_base + self.plan.depth[pc] as usize;
            for i in 0..self.total {
                let a = self.addr(i);
                if i < live {
                    let w = self.b.ins().load(types::I64, TRUSTED, frame, (i as i32) * VSZ);
                    self.b.ins().store(TRUSTED, w, a, 0);
                } else {
                    self.store_tag(a, 0);
                }
            }
            let list = self.osr_list.clone();
            for (k, l) in list.iter().enumerate() {
                let x = self.b.ins().load(types::F64, TRUSTED, xfer, (k * 8) as i32);
                let v = self.var_g[*l].unwrap();
                self.b.def_var(v, x);
            }
            if self.inline_codes.is_some() {
                let regions: Vec<(u32, usize)> = self
                    .code
                    .ops
                    .iter()
                    .enumerate()
                    .filter_map(|(gp, op)| match op {
                        Op::GuardCall(t, _, g) if gp < pc && pc < *g as usize => Some((*t, *g as usize)),
                        _ => None,
                    })
                    .collect();
                for (t, g) in regions {
                    let saved = self.cur_pc;
                    self.cur_pc = g;
                    let cache = self.site(true);
                    self.cur_pc = saved;
                    let ep = self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::CC_ENV);
                    let v = self.ovr_var(t);
                    self.b.def_var(v, ep);
                    self.evc_kill_target(t);
                }
            }
            let g = self.gblock(pc);
            self.b.ins().jump(g, &[]);
        }
        self.b.switch_to_block(fresh);
    }

    pub fn old_total_hint(&self) -> usize {
        self.total
    }

    fn hold_slot(&mut self, t: u32) -> StackSlot {
        if let Some(h) = self.hold_slots.get(&t) {
            return *h;
        }
        let h = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 8, 3));
        self.hold_slots.insert(t, h);
        h
    }

    fn ovr_var(&mut self, t: u32) -> Variable {
        if let Some(v) = self.ovr_vars.get(&t) {
            return *v;
        }
        let v = self.b.declare_var(types::I64);
        self.ovr_vars.insert(t, v);
        v
    }

    fn osr_ok(&self) -> bool {
        self.num_arity.is_none()
            && !self.env_mode
            && self.plan.snap_at.is_empty()
            && (self.hot_site.is_some() || self.land_cell.is_some())
            && self.osr_ss.is_some()
            && self.pure_self.is_none()
            && self.osr_pc.is_none()
            && !self.code.ops.iter().any(|o| matches!(o, Op::Gosub(_)))
            && !self.resumable
    }

    fn emit_osr_exit(&mut self) {
        self.emit_osr_exit_to(None);
    }

    fn emit_osr_exit_to(&mut self, target: Option<Value>) {
        let saved = self.stack.clone();
        self.materialize_all();
        self.sync_ints();
        for l in 0..self.plan.locals.len() {
            if self.plan.spec && !self.da.is_empty() && self.plan.spec_class[l] && !self.plan.num_class[l] && self.da[l / 64] >> (l % 64) & 1 == 1 {
                if let (Some(v), Some(_)) = (self.var_of[l], self.mem_of[l]) {
                    let x = self.b.use_var(v);
                    let a = self.mem_local(l);
                    self.box_num(a, x);
                }
            }
        }
        let xs = self.b.ins().stack_addr(types::I64, self.osr_ss.unwrap(), 0);
        let list = self.osr_list.clone();
        for (k, l) in list.iter().enumerate() {
            let v = self.var_g[*l].unwrap();
            let x = self.b.use_var(v);
            self.b.ins().store(TRUSTED, x, xs, (k * 8) as i32);
        }
        self.gen_cleanup();
        let fnp = match target {
            Some(f) => f,
            None => {
                let hot = self.b.ins().symbol_value(types::I64, self.hot_site.unwrap());
                self.b.ins().load(types::I64, TRUSTED, hot, overture_engine::tier::HOT_OSR)
            }
        };
        let sig = self.b.import_signature(osr_sig(self.cc));
        let frame = self.addr(0);
        let (vm, ctx, args, argc, out) = (self.vm, self.ctx, self.args, self.argc, self.out);
        let call = self.b.ins().call_indirect(sig, fnp, &[vm, ctx, args, argc, out, frame, xs]);
        let r = self.b.inst_results(call)[0];
        self.b.ins().return_(&[r]);
        self.stack = saved;
    }

    fn emit_osr_entry(&mut self, smap: &HashMap<usize, ir::Block>) {
        let pc = self.osr_pc.unwrap();
        let (frame, xfer) = (self.osr_frame, self.osr_xfer);
        if let Some(g) = self.gen_ss {
            let a = self.b.ins().stack_addr(types::I64, g, 0);
            let z = self.b.ins().iconst(types::I8, 0);
            self.b.ins().store(TRUSTED, z, a, 0);
        }
        if let Some(map) = self.osr_map.take() {
            for i in 0..self.total {
                let a = self.addr(i);
                self.store_tag(a, 0);
            }
            for (o, n) in &map.mem {
                let w0 = self.b.ins().load(types::I64, TRUSTED, frame, (*o as i32) * VSZ);
                let a = self.addr(*n);
                self.b.ins().store(TRUSTED, w0, a, 0);
            }
            for (k, l) in &map.num {
                let x = self.b.ins().load(types::F64, TRUSTED, xfer, (*k * 8) as i32);
                match self.var_g[*l] {
                    Some(v) => self.b.def_var(v, x),
                    None => {
                        let a = self.mem_local(*l);
                        self.box_num(a, x);
                    }
                }
            }
        } else {
            for i in 0..self.total {
                let w0 = self.b.ins().load(types::I64, TRUSTED, frame, (i as i32) * VSZ);
                let a = self.addr(i);
                self.b.ins().store(TRUSTED, w0, a, 0);
            }
            let list = self.osr_list.clone();
            for (k, l) in list.iter().enumerate() {
                let x = self.b.ins().load(types::F64, TRUSTED, xfer, (k * 8) as i32);
                let v = self.var_g[*l].unwrap();
                self.b.def_var(v, x);
            }
        }
        let g = self.gmap[&pc];
        if self.plan.spec {
            let s = smap[&pc];
            self.da = self.plan.entry_da.get(&pc).cloned().unwrap_or_default();
            if !self.da.is_empty() {
                for l in 0..self.plan.locals.len() {
                    if self.plan.spec && !self.da.is_empty() && self.plan.spec_class[l] && !self.plan.num_class[l] && self.da[l / 64] >> (l % 64) & 1 == 1 {
                        if let (Some(v), Some(_)) = (self.var_s[l], self.mem_of[l]) {
                            let a = self.mem_local(l);
                            let t = self.tag_eq(a, 3);
                            let ok = self.blk();
                            self.b.ins().brif(t, ok, &[], g, &[]);
                            self.b.switch_to_block(ok);
                            let x = self.unbox_num(a);
                            self.b.def_var(v, x);
                        }
                    }
                }
            }
            self.osr_enter_ints(pc);
            self.b.ins().jump(s, &[]);
        } else {
            self.b.ins().jump(g, &[]);
        }
    }

    pub fn set_inline_codes(&mut self, codes: Vec<usize>) {
        self.inline_codes = Some(codes);
    }

    pub fn set_accs(&mut self, accs: HashMap<usize, Vec<overture_engine::poly_ic::AccEnt>>) {
        self.accs = accs;
    }

    pub fn set_feedback(&mut self, fb: std::sync::Arc<crate::Feedback>, flag: usize) {
        self.fb = Some(fb);
        if flag != 0 {
            self.memo.insert((3u8, 0usize), Site::Addr(flag as i64));
        }
    }

    fn emit_hot_entry(&mut self) {
        let Some(gv) = self.hot_site else { return };
        if self.resumable && self.tier2 {
            return;
        }
        let (vm, ctx) = (self.vm, self.ctx);
        let h = self.b.ins().symbol_value(types::I64, gv);
        let c = self.b.ins().load(types::I32, TRUSTED, h, overture_engine::tier::HOT_COUNT);
        let n = self.b.ins().iadd_imm_s(c, -1);
        self.b.ins().store(TRUSTED, n, h, overture_engine::tier::HOT_COUNT);
        let zero = self.b.ins().icmp_imm(IntCC::Equal, n, 0);
        let fire = self.blk();
        let chk = self.blk();
        self.b.ins().brif(zero, fire, &[], chk, &[]);
        self.b.switch_to_block(fire);
        self.call("ov_f_hot", &[vm, ctx]);
        self.b.ins().jump(chk, &[]);
        self.b.switch_to_block(chk);
        if self.resumable {
            return;
        }
        let t2 = self.b.ins().load(types::I64, TRUSTED, h, overture_engine::tier::HOT_TIER2);
        let fwd = self.blk();
        let cont = self.blk();
        self.b.ins().brif(t2, fwd, &[], cont, &[]);
        self.b.switch_to_block(fwd);
        let sig = self.b.import_signature(fast_sig(self.cc));
        let (args, argc, out) = (self.args, self.argc, self.out);
        let call = self.b.ins().call_indirect(sig, t2, &[vm, ctx, args, argc, out]);
        let r = self.b.inst_results(call)[0];
        self.b.ins().return_(&[r]);
        self.b.switch_to_block(cont);
    }

    fn site_value(&mut self, s: Site) -> Value {
        match s {
            Site::Gv(gv) => self.b.ins().symbol_value(types::I64, gv),
            Site::GvOff(gv, off) => {
                let base = self.b.ins().symbol_value(types::I64, gv);
                if off == 0 {
                    base
                } else {
                    self.b.ins().iadd_imm_s(base, off as i64)
                }
            }
            Site::Addr(a) => self.b.ins().iconst(types::I64, a),
        }
    }

    fn site(&mut self, call: bool) -> Value {
        let key = (call as u8, self.cur_pc);
        if let Some(s) = self.memo.get(&key).copied() {
            return self.site_value(s);
        }
        let rank = self.code.ops[..self.cur_pc.min(self.code.ops.len())]
            .iter()
            .filter(|o| if call { matches!(o, Op::Call(_)) } else { matches!(o, Op::GetGlobal(_)) })
            .count();
        let pool = if call { &self.call_sites } else { &self.global_sites };
        let s = match pool {
            Some(p) => p.at(rank, "cache"),
            None => Site::Addr(if call { overture_engine::fast::new_call_cache() } else { overture_engine::fast::new_global_cache() } as i64),
        };
        self.memo.insert(key, s);
        self.site_value(s)
    }

    fn prop_site(&mut self) -> Value {
        let key = (2u8, self.cur_pc);
        if let Some(s) = self.memo.get(&key).copied() {
            return self.site_value(s);
        }
        let rank = self.code.ops[..self.cur_pc.min(self.code.ops.len())]
            .iter()
            .filter(|o| o.prop_site())
            .count();
        let s = match &self.prop_sites {
            Some(p) => p.at(rank, "prop cache"),
            None => Site::Addr(overture_engine::fast_ic::new_prop_cache() as i64),
        };
        self.memo.insert(key, s);
        self.site_value(s)
    }

    fn flag_addr(&mut self) -> Value {
        match self.flag_site {
            Some(gv) => self.b.ins().symbol_value(types::I64, gv),
            None => {
                let key = (3u8, 0usize);
                let s = match self.memo.get(&key).copied() {
                    Some(s) => s,
                    None => {
                        let s = Site::Addr(overture_engine::gc::pin(Box::new(0u64)) as i64);
                        self.memo.insert(key, s);
                        s
                    }
                };
                self.site_value(s)
            }
        }
    }

    fn gblock(&mut self, pc: usize) -> ir::Block {
        if let Some(b) = self.gmap.get(&pc) {
            return *b;
        }
        let b = self.blk();
        if overture_base::log::enabled(overture_base::log::Level::Debug, "emit") {
            overture_base::log::debug("emit", format_args!("gblock new resume={} spec={} cur_pc={} op={:?}", pc, self.spec, self.cur_pc, self.code.ops.get(self.cur_pc)));
        }
        self.gmap.insert(pc, b);
        b
    }

    fn emit_bail(&mut self, resume: usize) {
        self.emit_bail_ex(resume, true);
    }

    fn emit_bail_ex(&mut self, resume: usize, set_flag: bool) {
        let saved = self.stack.clone();
        self.materialize_all();
        self.sync_ints_at(Some(resume));
        for l in 0..self.plan.locals.len() {
            if self.plan.spec && !self.da.is_empty() && self.plan.spec_class[l] && !self.plan.num_class[l] && self.da[l / 64] >> (l % 64) & 1 == 1 && self.plan.live_at(resume, l) {
                if let (Some(v), Some(_)) = (self.var_of[l], self.mem_of[l]) {
                    let x = self.b.use_var(v);
                    let a = self.mem_local(l);
                    self.box_num(a, x);
                }
            }
        }
        if self.num_arity.is_some() {
            self.fill_args();
        }
        if set_flag {
            let fa = self.flag_addr();
            let one = self.b.ins().iconst(types::I8, 1);
            self.b.ins().store(TRUSTED, one, fa, 0);
        }
        let g = self.gblock(resume);
        self.b.ins().jump(g, &[]);
        self.stack = saved;
        self.bails += 1;
    }

    fn spec_guard(&mut self, ok: Value, resume: usize) {
        if self.exit_guard(ok, resume, crate::ssa::exit_profile::ExitKind::BadType, true) {
            return;
        }
        if self.pure_self.is_some() {
            self.b.trap_unless(ok, TrapCode::unwrap_user(6));
            return;
        }
        let cont = self.blk();
        self.cold_on();
        let bail = self.blk();
        self.b.ins().brif(ok, cont, &[], bail, &[]);
        self.b.switch_to_block(bail);
        self.emit_bail(resume);
        self.cold_off();
        self.b.switch_to_block(cont);
    }

    fn operand_addr(&mut self, i: usize) -> Value {
        match self.stack[i] {
            Opd::Ref(_, a) => a,
            _ => self.pos(i),
        }
    }

    fn arith_operand(&mut self, i: usize, resume: usize) -> Value {
        match self.stack[i] {
            Opd::Bool(b) => {
                let w = self.b.ins().uextend(types::I32, b);
                self.b.ins().fcvt_from_uint(types::F64, w)
            }
            _ => self.guard_num_operand(i, resume),
        }
    }

    fn guard_num_operand(&mut self, i: usize, resume: usize) -> Value {
        match self.stack[i] {
            Opd::Num(x) => x,
            _ => {
                let a = self.operand_addr(i);
                let t = self.tag_eq(a, 3);
                self.spec_guard(t, resume);
                self.unbox_num(a)
            }
        }
    }

    fn trap_num_operand(&mut self, i: usize) -> Value {
        let a = self.operand_addr(i);
        let t = self.tag_eq(a, 3);
        let cont = self.blk();
        self.cold_on();
        let bad = self.blk();
        self.b.ins().brif(t, cont, &[], bad, &[]);
        self.b.switch_to_block(bad);
        self.b.ins().trap(TrapCode::unwrap_user(8));
        self.cold_off();
        self.b.switch_to_block(cont);
        self.unbox_num(a)
    }

    fn helper_ic(&mut self, name: &'static str, idx: u32, base: Value) {
        let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
        let k = self.iconst32(idx as i64);
        let cache = self.prop_site();
        let st = self.call(name, &[vm, ctx, k, base, exc, cache]).unwrap();
        self.check(st);
    }

    fn emit_resume_dispatch(&mut self, smap: &HashMap<usize, ir::Block>) {
        let vm = self.vm;
        let rec = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_CO_CUR);
        let z0 = self.b.ins().iconst(types::I64, 0);
        self.b.ins().store(TRUSTED, z0, vm, overture_engine::fast::VM_CO_CUR);
        let cv = self.b.declare_var(types::I64);
        self.b.def_var(cv, rec);
        self.co = Some(cv);
        let n = self.code.ops.len();
        self.susp = (0..n).filter(|pc| self.plan.depth[*pc] >= 0 && matches!(self.code.ops[*pc], Op::Yield | Op::Await | Op::GeneratorStart | Op::YieldDelegate)).collect();
        for pc in self.susp.clone() {
            if matches!(self.code.ops[pc], Op::YieldDelegate) {
                let b = self.blk();
                self.b.append_block_param(b, types::I32);
                self.dloop.insert(pc, b);
            }
        }
        self.tries = if self.env_mode { (0..n).filter(|pc| self.plan.depth[*pc] >= 0 && matches!(self.code.ops[*pc], Op::TryStart(_))).collect() } else { Vec::new() };
        let zero = self.b.ins().iconst(types::I64, 0);
        for t in self.tries.clone() {
            let v = self.b.declare_var(types::I64);
            self.b.def_var(v, zero);
            self.try_env.insert(t, v);
        }
        let base = self.addr(0);
        let ra = self.addr(self.ret_idx.unwrap());
        let envp = self.b.ins().stack_addr(types::I64, self.env_ss, 0);
        let packed = self.call("ov_r_restore", &[rec, base, ra, envp]).unwrap();
        let st = self.b.ins().band_imm(packed, 0xff_ffff);
        let mode = self.b.ins().ushr_imm(packed, 24);
        let fresh = self.blk();
        let res = self.blk();
        self.b.ins().brif(st, res, &[], fresh, &[]);
        self.b.switch_to_block(res);
        let e = self.b.ins().load(types::I64, TRUSTED, envp, 0);
        self.b.def_var(self.cur_env, e);
        for (k, t) in self.tries.clone().into_iter().enumerate() {
            let kv = self.iconst32(k as i64);
            let w = self.call("ov_r_try", &[rec, kv]).unwrap();
            let v = self.try_env[&t];
            self.b.def_var(v, w);
        }
        for (l, idx) in self.co_spill.clone() {
            if let Some(v) = self.var_g[l] {
                let a = self.addr(idx);
                let x = self.unbox_num(a);
                self.b.def_var(v, x);
            }
        }
        let mut sites: Vec<(usize, ir::Block)> = Vec::new();
        for pc in self.susp.clone() {
            let b = self.blk();
            sites.push((pc, b));
        }
        let nsusp = sites.len();
        let mut sw = crate::b3emit::cl::frontend::Switch::new();
        for (k, (_, b)) in sites.iter().enumerate() {
            sw.set_entry((k + 1) as u128, *b);
            sw.set_entry((k + 1 + nsusp) as u128, *b);
        }
        let bad = self.blk();
        sw.emit(&mut self.b, st, bad);
        self.b.switch_to_block(bad);
        self.b.ins().trap(TrapCode::unwrap_user(11));
        for (pc, blk) in sites {
            self.b.switch_to_block(blk);
            if let Some(lp) = self.dloop.get(&pc).copied() {
                let z = self.iconst32(0);
                self.b.ins().jump(lp, &[z.into()]);
                continue;
            }
            let d = self.plan.depth[pc] as usize;
            let nb = self.blk();
            let other = self.blk();
            let tb = self.blk();
            let rb = self.blk();
            self.b.ins().brif(mode, other, &[], nb, &[]);
            self.b.switch_to_block(other);
            let is_thr = self.b.ins().icmp_imm(IntCC::Equal, mode, 1);
            self.b.ins().brif(is_thr, tb, &[], rb, &[]);
            self.b.switch_to_block(nb);
            if matches!(self.code.ops[pc], Op::GeneratorStart) || d == 0 {
                let z = self.b.ins().iconst(types::I64, 0);
                self.call("ov_r_val", &[rec, z]);
            } else {
                let dst = self.pos(d - 1);
                self.call("ov_r_val", &[rec, dst]);
            }
            let g = self.gmap[&(pc + 1)];
            if self.plan.spec {
                let sp = self.b.ins().icmp_imm(IntCC::UnsignedGreaterThan, st, nsusp as i64);
                let fa = self.flag_addr();
                let f = self.b.ins().load(types::I8, TRUSTED, fa, 0);
                let fz = self.b.ins().icmp_imm(IntCC::Equal, f, 0);
                let go = self.b.ins().band(sp, fz);
                let se = self.blk();
                self.b.ins().brif(go, se, &[], g, &[]);
                self.b.switch_to_block(se);
                self.emit_spec_reentry(pc + 1, g, smap[&(pc + 1)]);
            } else {
                self.b.ins().jump(g, &[]);
            }
            self.b.switch_to_block(tb);
            let exc = self.exc();
            self.call("ov_r_val", &[rec, exc]);
            let cb = self.catch_block(pc);
            self.b.ins().jump(cb, &[]);
            self.b.switch_to_block(rb);
            let ra = self.addr(self.ret_idx.unwrap());
            self.call("ov_r_val", &[rec, ra]);
            let exc = self.exc();
            self.store_tag(exc, 8);
            let cb = self.catch_block(pc);
            self.b.ins().jump(cb, &[]);
        }
        self.b.switch_to_block(fresh);
    }

    fn emit_spec_reentry(&mut self, pc: usize, g: ir::Block, s: ir::Block) {
        let saved = std::mem::take(&mut self.da);
        self.da = self.plan.entry_da.get(&pc).cloned().unwrap_or_default();
        if !self.da.is_empty() {
            for l in 0..self.plan.locals.len() {
                if self.plan.spec_class[l] && !self.plan.num_class[l] && self.da[l / 64] >> (l % 64) & 1 == 1 {
                    if let (Some(v), Some(_)) = (self.var_s[l], self.mem_of[l]) {
                        let a = self.mem_local(l);
                        let t = self.tag_eq(a, 3);
                        let ok = self.blk();
                        self.b.ins().brif(t, ok, &[], g, &[]);
                        self.b.switch_to_block(ok);
                        let x = self.unbox_num(a);
                        self.b.def_var(v, x);
                    }
                }
            }
        }
        self.osr_enter_ints(pc);
        self.b.ins().jump(s, &[]);
        self.da = saved;
    }

    fn spill_spec(&mut self) {
        self.sync_ints();
        if self.da.is_empty() {
            return;
        }
        for l in 0..self.plan.locals.len() {
            if self.plan.spec_class[l] && !self.plan.num_class[l] && self.da[l / 64] >> (l % 64) & 1 == 1 {
                if let (Some(v), Some(_)) = (self.var_of[l], self.mem_of[l]) {
                    let x = self.b.use_var(v);
                    let a = self.mem_local(l);
                    self.box_num(a, x);
                }
            }
        }
    }

    fn emit_delegate(&mut self, pc: usize) {
        self.materialize_all();
        let d = self.stack.len();
        let lp = self.dloop[&pc];
        let one = self.iconst32(1);
        self.b.ins().jump(lp, &[one.into()]);
        self.b.switch_to_block(lp);
        let first = self.b.block_params(lp)[0];
        let vm = self.vm;
        let rec = self.b.use_var(self.co.unwrap());
        let base = self.pos(d - 1);
        let ra = self.addr(self.ret_idx.unwrap());
        let exc = self.exc();
        let out = self.out;
        let st = self.call("ov_r_delegate", &[vm, rec, base, ra, exc, out, first]).unwrap();
        let done = self.blk();
        let more = self.blk();
        let sus = self.blk();
        self.b.ins().brif(st, more, &[], done, &[]);
        self.b.switch_to_block(more);
        let is2 = self.b.ins().icmp_imm(IntCC::Equal, st, 2);
        self.b.ins().brif(is2, sus, &[], self.unwind, &[]);
        self.b.switch_to_block(sus);
        self.gen_cleanup();
        let k = self.susp.iter().position(|p| *p == pc).unwrap() + 1;
        let rec = self.b.use_var(self.co.unwrap());
        for (j, t) in self.tries.clone().into_iter().enumerate() {
            let v = self.try_env[&t];
            let w = self.b.use_var(v);
            let jv = self.iconst32(j as i64);
            self.call("ov_r_save_try", &[rec, jv, w]);
        }
        for (l, idx) in self.co_spill.clone() {
            if let Some(v) = self.var_of[l] {
                let x = self.b.use_var(v);
                let a = self.addr(idx);
                self.box_num(a, x);
            }
        }
        let fb = self.addr(0);
        let lv = self.iconst32((self.stack_base + d + 1) as i64);
        let ra = self.addr(self.ret_idx.unwrap());
        let env = self.b.use_var(self.cur_env);
        let kv = self.iconst32(k as i64);
        self.call("ov_r_save", &[rec, fb, lv, ra, env, kv]);
        let three = self.iconst32(3);
        self.b.ins().return_(&[three]);
        self.b.switch_to_block(done);
        self.stack[d - 1] = Opd::Mem;
    }

    fn emit_suspend(&mut self, pc: usize) {
        self.materialize_all();
        if matches!(self.code.ops[pc], Op::Await) && matches!(self.code.kind, overture_engine::object::ClosureKind::Async | overture_engine::object::ClosureKind::AsyncArrow) {
            let vm = self.vm;
            let rec = self.b.use_var(self.co.unwrap());
            let i = self.stack.len() - 1;
            let src = self.pos(i);
            let now = self.call("ov_r_await_now", &[vm, rec, src]).unwrap();
            let g = self.blocks[&(pc + 1)];
            let sus = self.blk();
            self.b.ins().brif(now, g, &[], sus, &[]);
            self.b.switch_to_block(sus);
        }
        let out = self.out;
        if matches!(self.code.ops[pc], Op::GeneratorStart) {
            self.store_tag(out, 0);
        } else {
            let i = self.stack.len() - 1;
            let src = self.pos(i);
            self.copy_val(out, src);
            self.store_tag(src, 0);
        }
        self.gen_cleanup();
        let mut k = self.susp.iter().position(|p| *p == pc).unwrap() + 1;
        if self.spec {
            self.spill_spec();
            k += self.susp.len();
        }
        let rec = self.b.use_var(self.co.unwrap());
        for (j, t) in self.tries.clone().into_iter().enumerate() {
            let v = self.try_env[&t];
            let w = self.b.use_var(v);
            let jv = self.iconst32(j as i64);
            self.call("ov_r_save_try", &[rec, jv, w]);
        }
        for (l, idx) in self.co_spill.clone() {
            if let Some(v) = self.var_of[l] {
                let x = self.b.use_var(v);
                let a = self.addr(idx);
                self.box_num(a, x);
            }
        }
        let base = self.addr(0);
        let live = self.stack_base + self.stack.len() - if matches!(self.code.ops[pc], Op::GeneratorStart) { 0 } else { 1 };
        let lv = self.iconst32(live as i64);
        let ra = self.addr(self.ret_idx.unwrap());
        let env = self.b.use_var(self.cur_env);
        let kv = self.iconst32(k as i64);
        self.call("ov_r_save", &[rec, base, lv, ra, env, kv]);
        let agen = self.code.kind == overture_engine::object::ClosureKind::AsyncGenerator && matches!(self.code.ops[pc], Op::Await);
        let two = self.iconst32(if agen { 4 } else { 2 });
        self.b.ins().return_(&[two]);
        self.terminated = true;
    }

    fn gen_cleanup(&mut self) {
        let Some(g) = self.gen_ss else { return };
        let a = self.b.ins().stack_addr(types::I64, g, 0);
        let live = self.b.ins().load(types::I8, TRUSTED, a, 0);
        let drop = self.blk();
        let cont = self.blk();
        self.b.ins().brif(live, drop, &[], cont, &[]);
        self.b.switch_to_block(drop);
        self.call("ov_f_gen_drop", &[a]);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }

    fn emit_bind_check(&mut self, pc: usize, h: u32, sl: u32) {
        let addr = match self.local_index(pc, h, sl) {
            Ok(l) => {
                if self.var_of[l].is_some() || self.mem_of[l].is_none() {
                    return;
                }
                self.mem_local(l)
            }
            Err(hops) => {
                let Some(lay) = self.layout else { return };
                let vars = self.env_at(&lay, hops);
                self.b.ins().iadd_imm_s(vars, sl as i64 * VSZ as i64)
            }
        };
        let empty = self.tag_eq(addr, 8);
        let ok = self.blk();
        self.cold_on();
        let bad = self.blk();
        self.cold_off();
        self.b.ins().brif(empty, ok, &[], bad, &[]);
        self.b.switch_to_block(bad);
        let (vm, exc) = (self.vm, self.exc());
        self.call("ov_f_bind_twice", &[vm, exc]);
        self.b.ins().jump(self.unwind, &[]);
        self.b.switch_to_block(ok);
    }

    fn emit_generic(&mut self, pc: usize, pops: usize, pushes: usize) {
        self.materialize_all();
        let depth = self.stack.len();
        let g = self.gen_ss.expect("generic frame slot");
        let gf = self.b.ins().stack_addr(types::I64, g, 0);
        let base = self.pos(0);
        let vm = self.vm;
        let ctx = self.ctx;
        let d = self.iconst32(depth as i64);
        let cap = self.iconst32(self.plan.max_depth as i64);
        let p = self.iconst32(pc as i64);
        let exc = self.exc();
        let st = if self.env_mode {
            let cur = self.b.use_var(self.cur_env);
            self.call("ov_f_op_env", &[vm, ctx, gf, base, d, cap, p, exc, cur]).unwrap()
        } else {
            self.call("ov_f_op", &[vm, ctx, gf, base, d, cap, p, exc]).unwrap()
        };
        self.check(st);
        self.stack.truncate(depth - pops);
        for _ in 0..pushes {
            self.stack.push(Opd::Mem);
        }
    }

    fn emit_special_slow(&mut self, kind: i64, a: Value) {
        let k = self.iconst32(kind);
        let (vm, ctx) = (self.vm, self.ctx);
        let exc = self.exc();
        let st = self.call("ov_f_special", &[vm, ctx, k, a, exc]).unwrap();
        self.check(st);
    }

    fn emit_special_obj(&mut self, field: i32, a: Value) {
        let p = self.b.ins().load(types::I64, TRUSTED, self.ctx, field);
        let some = self.blk();
        let none = self.blk();
        let join = self.blk();
        self.b.ins().brif(p, some, &[], none, &[]);
        self.b.switch_to_block(some);
        let o = self.b.ins().load(types::I64, TRUSTED, p, 0);
        self.b.ins().store(TRUSTED, o, a, 0);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(none);
        self.store_tag(a, 0);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(join);
    }

    fn emit_special(&mut self, kind: i64, a: Value) {
        match kind {
            0 => {
                let tp = self.b.ins().load(types::I64, TRUSTED, self.ctx, 16);
                if self.code.strict {
                    self.copy_or_clone(a, tp);
                    return;
                }
                let isobj = self.tag_eq(tp, 7);
                let fast = self.blk();
                let slow = self.blk();
                let join = self.blk();
                self.b.ins().brif(isobj, fast, &[], slow, &[]);
                self.b.switch_to_block(fast);
                self.copy_or_clone(a, tp);
                self.b.ins().jump(join, &[]);
                self.b.switch_to_block(slow);
                self.emit_special_slow(kind, a);
                self.b.ins().jump(join, &[]);
                self.b.switch_to_block(join);
            }
            1 => self.emit_special_obj(32, a),
            3 => self.emit_special_slow(kind, a),
            _ => {
                let p = self.b.ins().load(types::I64, TRUSTED, self.ctx, 24);
                let o = self.b.ins().load(types::I64, TRUSTED, p, 0);
                self.b.ins().store(TRUSTED, o, a, 0);
            }
        }
    }

    fn inline_char_code_at(&mut self, a: Value, x: Value, fin: ir::Block, fail: ir::Block) {
        let this = self.b.ins().iadd_imm_s(a, VSZ as i64);
        let is_str = self.tag_eq(this, 5);
        let load = self.blk();
        self.b.ins().brif(is_str, load, &[], fail, &[]);
        self.b.switch_to_block(load);
        let hp = self.load_ptr(this);
        let xi = self.b.ins().fcvt_to_sint_sat(types::I64, x);
        let outside = self.blk();
        let unit = self.str_unit(hp, xi, outside, fail);
        let r = self.b.ins().fcvt_from_uint(types::F64, unit);
        self.b.ins().jump(fin, &[r.into()]);
        self.b.switch_to_block(outside);
        let nan = self.b.ins().f64const(f64::NAN);
        self.b.ins().jump(fin, &[nan.into()]);
    }

    fn inline_from_char_code(&mut self, a: Value, x: Value, payload: Value, join: ir::Block, fail: ir::Block) {
        let xi = self.b.ins().fcvt_to_sint_sat(types::I64, x);
        let back = self.b.ins().fcvt_from_sint(types::F64, xi);
        let exact = self.b.ins().fcmp(FloatCC::Equal, back, x);
        let small = self.b.ins().icmp_imm(IntCC::UnsignedLessThan, xi, 256);
        let ok = self.b.ins().band(exact, small);
        let go = self.blk();
        self.b.ins().brif(ok, go, &[], fail, &[]);
        self.b.switch_to_block(go);
        let this = self.b.ins().iadd_imm_s(a, VSZ as i64);
        self.drop_at(this);
        let vm = self.vm;
        let table = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_SINGLES);
        let off = self.b.ins().ishl_imm(xi, 3);
        let src = self.b.ins().iadd(table, off);
        self.copy_val(a, src);
        let sp = self.load_ptr(src);
        let src_rc = self.b.ins().load(types::I64, TRUSTED, sp, 0);
        let src_rc1 = self.b.ins().iadd_imm_s(src_rc, 1);
        self.b.ins().store(TRUSTED, src_rc1, sp, 0);
        self.b.ins().jump(join, &[]);
    }

    fn inline_push(&mut self, l: &overture_engine::layout::Layout, base: usize, a: Value, _payload: Value, join: ir::Block, fail: ir::Block) {
        let this = self.b.ins().iadd_imm_s(a, VSZ as i64);
        let arg = self.b.ins().iadd_imm_s(a, 2 * VSZ as i64);
        let n1 = self.inline_append(l, this, arg, None, fail, None);
        self.drop_range(base + 1, base + 3);
        self.tni_box_f64(a, n1);
        self.kill_after_push();
        self.b.ins().jump(join, &[]);
    }

    pub(super) fn inline_append(&mut self, l: &overture_engine::layout::Layout, this: Value, arg: Value, key: Option<Value>, fail: ir::Block, pm: Option<(Variable, Variable, Variable)>) -> Value {
        let steps: [ir::Block; 7] = std::array::from_fn(|_| self.blk());
        let gj = self.blk();
        self.b.append_block_param(gj, types::I64);
        self.b.append_block_param(gj, types::I64);
        if let Some((vv, ov, pv)) = pm {
            let valid = self.b.use_var(vv);
            let hit = self.blk();
            let chain = self.blk();
            self.b.ins().brif(valid, hit, &[], chain, &[]);
            self.b.switch_to_block(hit);
            let ho = self.b.use_var(ov);
            let hv = self.b.use_var(pv);
            self.b.ins().jump(gj, &[ho.into(), hv.into()]);
            self.b.switch_to_block(chain);
        }
        let isobj = self.tag_eq(this, 7);
        self.b.ins().brif(isobj, steps[0], &[], fail, &[]);
        self.b.switch_to_block(steps[0]);
        let o = self.load_obj(this);
        let arr = self.b.ins().load(types::I8, TRUSTED, o, l.array as i32);
        self.b.ins().brif(arr, steps[1], &[], fail, &[]);
        self.b.switch_to_block(steps[1]);
        let ext = self.b.ins().load(types::I8, TRUSTED, o, l.extensible as i32);
        self.b.ins().brif(ext, steps[2], &[], fail, &[]);
        self.b.switch_to_block(steps[2]);
        let dict = self.b.ins().load(types::I64, TRUSTED, o, l.dict as i32);
        self.b.ins().brif(dict, fail, &[], steps[3], &[]);
        self.b.switch_to_block(steps[3]);
        let vp = self.b.ins().load(types::I64, TRUSTED, o, l.vals_ptr as i32);
        let isnum = self.slot_is_num(vp);
        self.b.ins().brif(isnum, steps[4], &[], fail, &[]);
        self.b.switch_to_block(steps[4]);
        let ro = self.b.ins().load(types::I8, TRUSTED, o, l.has_ro as i32);
        let wr = self.b.ins().icmp_imm(IntCC::Equal, ro, 0);
        self.b.ins().brif(wr, steps[5], &[], fail, &[]);
        self.b.switch_to_block(steps[5]);
        if let Some((vv, ov, pv)) = pm {
            let one = self.b.ins().iconst(types::I8, 1);
            self.b.def_var(ov, o);
            self.b.def_var(pv, vp);
            self.b.def_var(vv, one);
        }
        self.b.ins().jump(gj, &[o.into(), vp.into()]);
        self.b.switch_to_block(gj);
        let o = self.b.block_params(gj)[0];
        let vp = self.b.block_params(gj)[1];
        let n = self.unbox_num(vp);
        let elen = self.b.ins().load(types::I64, TRUSTED, o, l.elems_len as i32);
        let ecap = self.b.ins().load(types::I64, TRUSTED, o, l.elems_cap as i32);
        let lenf = self.b.ins().fcvt_from_sint(types::F64, elen);
        let same = self.b.ins().fcmp(FloatCC::Equal, lenf, n);
        let room = self.b.ins().icmp(IntCC::UnsignedLessThan, elen, ecap);
        let ok = match key {
            None => self.b.ins().band(same, room),
            Some(k) => {
                let at = self.b.ins().fcmp(FloatCC::Equal, k, lenf);
                let inside = self.b.ins().fcmp(FloatCC::LessThan, lenf, n);
                let fits = self.b.ins().bor(same, inside);
                let sp = self.b.ins().load(types::I8, TRUSTED, o, l.sparse as i32);
                let dense = self.b.ins().icmp_imm(IntCC::Equal, sp, 0);
                let a1 = self.b.ins().band(at, fits);
                let a2 = self.b.ins().band(room, dense);
                self.b.ins().band(a1, a2)
            }
        };
        self.b.ins().brif(ok, steps[6], &[], fail, &[]);
        self.b.switch_to_block(steps[6]);
        let ep = self.b.ins().load(types::I64, TRUSTED, o, l.elems_ptr as i32);
        let ek = self.b.ins().load(types::I8, TRUSTED, o, l.elems_kind as i32);
        let kv = self.blk();
        let kt = self.blk();
        let kd = self.blk();
        let kb = self.blk();
        let kdok = self.blk();
        let kbok = self.blk();
        let cont = self.blk();
        self.b.ins().brif(ek, kt, &[], kv, &[]);
        self.b.switch_to_block(kv);
        let off = self.b.ins().imul_imm(elen, VSZ as i64);
        let slot = self.b.ins().iadd(ep, off);
        self.gc_barrier(o);
        self.gc_touch(l, o, elen);
        self.copy_val(slot, arg);
        self.store_tag(arg, 0);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(kt);
        let isd = self.b.ins().icmp_imm(IntCC::Equal, ek, 1);
        let kn = self.blk();
        let ki = self.blk();
        let kiok = self.blk();
        self.b.ins().brif(isd, kd, &[], kn, &[]);
        self.b.switch_to_block(kn);
        let isi = self.b.ins().icmp_imm(IntCC::Equal, ek, 3);
        self.b.ins().brif(isi, ki, &[], kb, &[]);
        self.b.switch_to_block(ki);
        let it = self.tag_eq(arg, 3);
        let ic = self.blk();
        self.b.ins().brif(it, ic, &[], fail, &[]);
        self.b.switch_to_block(ic);
        let ix = self.unbox_num(arg);
        let (ixi, iok) = self.i32_exact(ix);
        self.b.ins().brif(iok, kiok, &[], fail, &[]);
        self.b.switch_to_block(kiok);
        let ioff = self.b.ins().imul_imm(elen, 4);
        let islot = self.b.ins().iadd(ep, ioff);
        self.b.ins().store(TRUSTED, ixi, islot, 0);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(kd);
        let at = self.tag_eq(arg, 3);
        self.b.ins().brif(at, kdok, &[], fail, &[]);
        self.b.switch_to_block(kdok);
        let x = self.unbox_num(arg);
        let off = self.b.ins().imul_imm(elen, 8);
        let slot = self.b.ins().iadd(ep, off);
        self.b.ins().store(TRUSTED, x, slot, 0);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(kb);
        let bt = self.tag_eq(arg, 2);
        self.b.ins().brif(bt, kbok, &[], fail, &[]);
        self.b.switch_to_block(kbok);
        let bx = self.b.ins().load(types::I8, TRUSTED, arg, 0);
        let slot = self.b.ins().iadd(ep, elen);
        self.b.ins().store(TRUSTED, bx, slot, 0);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
        let nl = self.b.ins().iadd_imm_s(elen, 1);
        self.b.ins().store(TRUSTED, nl, o, l.elems_len as i32);
        let n1 = self.b.ins().fcvt_from_sint(types::F64, nl);
        let n2 = if key.is_some() { self.b.ins().select(same, n1, n) } else { n1 };
        self.b.ins().store(TRUSTED, n2, vp, 0);
        n2
    }

    fn emit_intrinsic(&mut self, base: usize, argc: u32, a: Value, cache: Value, payload: Value, isobj: Value, join: ir::Block) {
        let nobj = self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::CC_NOBJ);
        let same = self.b.ins().icmp(IntCC::Equal, payload, nobj);
        let c = self.b.ins().band(isobj, same);
        let nat = self.blk();
        let miss = self.blk();
        self.b.ins().brif(c, nat, &[], miss, &[]);
        self.b.switch_to_block(nat);
        let intr = self.b.ins().load(types::I32, TRUSTED, cache, overture_engine::fast::CC_INTR);
        let direct = self.blk();
        if let (Some(bid), Some(l)) = (self.buf_site(argc), self.layout) {
            let is = self.b.ins().icmp_imm(IntCC::Equal, intr, bid as i64);
            let bb = self.blk();
            let after = self.blk();
            self.b.ins().brif(is, bb, &[], after, &[]);
            self.b.switch_to_block(bb);
            self.inline_buf(&l, base, argc, a, bid, join, after);
            self.b.switch_to_block(after);
        }
        let numeric = self.blk();
        self.b.ins().brif(intr, numeric, &[], direct, &[]);
        self.b.switch_to_block(direct);
        let nf = self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::CC_NFAST);
        let dcall = self.blk();
        let chk = self.blk();
        if let (1, Some(l)) = (argc, self.layout) {
            let is_push = self.b.ins().icmp_imm(IntCC::Equal, intr, 32);
            let pb = self.blk();
            self.b.ins().brif(is_push, pb, &[], chk, &[]);
            self.b.switch_to_block(pb);
            self.inline_push(&l, base, a, payload, join, chk);
        } else {
            self.b.ins().jump(chk, &[]);
        }
        self.b.switch_to_block(chk);
        self.b.ins().brif(nf, dcall, &[], miss, &[]);
        self.b.switch_to_block(dcall);
        let this = self.b.ins().iadd_imm_s(a, VSZ as i64);
        let args_ptr = self.b.ins().iadd_imm_s(a, 2 * VSZ as i64);
        let argc_v = self.iconst32(argc as i64);
        let vm = self.vm;
        self.pre_call();
        let nctx = self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::CC_NCTX);
        let sig = self.b.import_signature(nfast_sig(self.cc));
        let call = self.b.ins().call_indirect(sig, nf, &[vm, this, args_ptr, argc_v, a, nctx]);
        let st = self.b.inst_results(call)[0];
        let handled = self.blk();
        let nz = self.blk();
        let thrown = self.blk();
        self.b.ins().brif(st, nz, &[], handled, &[]);
        self.b.switch_to_block(nz);
        let is_throw = self.b.ins().icmp_imm(IntCC::Equal, st, 1);
        self.b.ins().brif(is_throw, thrown, &[], miss, &[]);
        self.b.switch_to_block(thrown);
        let exc = self.exc();
        self.copy_val(exc, a);
        self.store_tag(a, 0);
        self.drop_range(base + 1, base + 2 + argc as usize);
        self.b.ins().jump(self.unwind, &[]);
        self.b.switch_to_block(handled);
        self.drop_range(base + 1, base + 2 + argc as usize);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(numeric);
        if argc == 1 && self.layout.is_some() {
            let is_push = self.b.ins().icmp_imm(IntCC::Equal, intr, 32);
            let rest = self.blk();
            self.b.ins().brif(is_push, direct, &[], rest, &[]);
            self.b.switch_to_block(rest);
        }
        if argc != 1 && argc != 2 {
            self.b.ins().jump(direct, &[]);
            self.b.switch_to_block(miss);
            return;
        }
        let mut ok: Option<Value> = None;
        for k in 0..argc as usize {
            let p = self.pos(base + 2 + k);
            let t = self.tag_eq(p, 3);
            ok = Some(match ok {
                None => t,
                Some(x) => self.b.ins().band(x, t),
            });
        }
        let calc = self.blk();
        self.b.ins().brif(ok.unwrap(), calc, &[], direct, &[]);
        self.b.switch_to_block(calc);
        let p0 = self.pos(base + 2);
        let x = self.unbox_num(p0);
        let y = if argc == 2 {
            let p1 = self.pos(base + 3);
            Some(self.unbox_num(p1))
        } else {
            None
        };
        let fin = self.blk();
        self.b.append_block_param(fin, types::F64);
        let known: Option<i64> = if self.tier2 {
            match self.memo.get(&(1u8, self.cur_pc)).copied() {
                Some(Site::Addr(ad)) => Some(self.call_fb(ad).intr as i64),
                _ => None,
            }
        } else {
            None
        };
        let all: &[i64] = if argc == 1 { &[30, 31, 33, 1, 2, 3, 4, 5, 8, 9, 10, 11, 12, 16, 17, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55] } else { &[6, 7, 13, 14, 15, 60] };
        let ids: Vec<i64> = all.iter().copied().filter(|i| known.is_none_or(|k| k == *i)).collect();
        for id in &ids {
            let is = self.b.ins().icmp_imm(IntCC::Equal, intr, *id);
            let run = self.blk();
            let next = self.blk();
            self.b.ins().brif(is, run, &[], next, &[]);
            self.b.switch_to_block(run);
            if *id == 30 {
                self.inline_char_code_at(a, x, fin, next);
                self.b.switch_to_block(next);
                continue;
            }
            if *id == 31 {
                self.inline_from_char_code(a, x, payload, join, next);
                self.b.switch_to_block(next);
                continue;
            }
            if *id == 33 {
                let this = self.b.ins().iadd_imm_s(a, VSZ as i64);
                self.str_char_at(this, x, a, join, next);
                self.b.switch_to_block(next);
                continue;
            }
            let r = self.intr_calc(*id, x, y);
            self.b.ins().jump(fin, &[r.into()]);
            self.b.switch_to_block(next);
        }
        self.b.ins().jump(direct, &[]);
        self.b.switch_to_block(fin);
        let r = self.b.block_params(fin)[0];
        let this = self.b.ins().iadd_imm_s(a, VSZ as i64);
        self.drop_at(this);
        self.box_num(a, r);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(miss);
    }

    fn buf_site(&self, argc: u32) -> Option<u8> {
        let ops = &self.code.ops;
        let pc = self.cur_pc;
        if !matches!(ops.get(pc), Some(Op::Call(_))) || pc < 3 {
            return None;
        }
        let d0 = self.plan.depth[pc] - (argc as i32 + 2);
        let lo = pc.saturating_sub(48);
        let mut q = pc;
        while q > lo + 2 {
            q -= 1;
            if let (Op::Swap, Op::GetProp(idx), Op::Dup) = (&ops[q], &ops[q - 1], &ops[q - 2]) {
                if self.plan.depth[q - 2] == d0 + 1 {
                    let name = self.code.strs[*idx as usize].to_rust();
                    return overture_engine::builtins::stdnative::buffer::intr_for_name(&name);
                }
                return None;
            }
        }
        None
    }

    fn intr_calc(&mut self, id: i64, x: Value, y: Option<Value>) -> Value {
        match id {
            1 => self.b.ins().sqrt(x),
            2 => self.b.ins().floor(x),
            3 => self.b.ins().ceil(x),
            4 => self.b.ins().trunc(x),
            5 => self.b.ins().fabs(x),
            6 => self.b.ins().fmin(x, y.unwrap()),
            7 => self.b.ins().fmax(x, y.unwrap()),
            _ => {
                let code = match id {
                    8 => 20,
                    9 => 21,
                    10 => 22,
                    11 => 23,
                    12 => 24,
                    13 => 25,
                    14 => 26,
                    15 => 27,
                    16 => 28,
                    17 => 29,
                    other => other,
                };
                let op = self.iconst32(code);
                let yv = match y {
                    Some(v) => v,
                    None => self.b.ins().f64const(0.0),
                };
                self.call("ov_f_numop", &[op, x, yv]).unwrap()
            }
        }
    }

    fn fused_intr(&mut self, pc: usize, argc: u32) -> Option<(i64, u64)> {
        if !self.tier2 || (argc != 1 && argc != 2) {
            return None;
        }
        let saved = self.cur_pc;
        self.cur_pc = pc;
        let _ = self.site(true);
        self.cur_pc = saved;
        let (intr, nobj) = match self.memo.get(&(1u8, pc)).copied() {
            Some(Site::Addr(a)) => {
                let c = self.call_fb(a);
                (c.intr as i64, c.nobj as u64)
            }
            _ => (0, 0),
        };
        let (intr, nobj) = if intr == 0 || nobj == 0 { self.tni_intrinsic(pc, argc).unwrap_or((intr, nobj)) } else { (intr, nobj) };
        let id = intr as i64;
        let ok = if argc == 1 { matches!(id, 1..=5 | 8..=12 | 16 | 17 | 40..=55) } else { matches!(id, 6 | 7 | 13..=15 | 60) };
        if !ok || nobj == 0 {
            return None;
        }
        Some((id, nobj as u64))
    }

    fn try_select(&mut self, pc: usize, t: usize) -> bool {
        let n = self.stack.len();
        let Some(Opd::Bool(c)) = self.stack.last().copied() else { return false };
        let code = self.code;
        let ops = &code.ops;
        if t <= pc + 2 || t > ops.len() {
            return false;
        }
        let Op::Jump(l2) = ops[t - 1] else { return false };
        let l2 = l2 as usize;
        if l2 <= t || l2 >= ops.len() || self.plan.depth[l2] < 0 || self.plan.depth[l2] as usize != n {
            return false;
        }
        if (pc + 2..l2).any(|q| q != t && q != t - 1 && self.plan.leaders[q]) {
            return false;
        }
        let jumps_to = |l: usize| ops.iter().enumerate().filter(|(q, o)| self.plan.depth[*q] >= 0 && super::plan::target_of(o).is_some_and(|x| x as usize == l)).count();
        if jumps_to(l2) != 1 || jumps_to(t) != 1 {
            return false;
        }
        let arm_ok = |this: &Self, lo: usize, hi: usize| -> bool {
            let mut d = 0i32;
            for q in lo..hi {
                match &ops[q] {
                    Op::Num(_) => d += 1,
                    Op::GetVar(h, s) => match this.local_index(q, *h, *s) {
                        Ok(l) if this.var_of[l].is_some() => d += 1,
                        _ => return false,
                    },
                    Op::Add | Op::Sub | Op::Mul | Op::Div => {
                        d -= 1;
                        if d < 1 {
                            return false;
                        }
                    }
                    _ => return false,
                }
            }
            d == 1
        };
        if !arm_ok(self, pc + 1, t - 1) || !arm_ok(self, t, l2) {
            return false;
        }
        self.stack.pop();
        let base = self.stack.len();
        self.in_select = true;
        for q in pc + 1..t - 1 {
            self.cur_pc = q;
            self.op(q);
        }
        self.norm(base);
        let Some(ra) = self.num_of(base) else { unreachable!() };
        self.stack.truncate(base);
        for q in t..l2 {
            self.cur_pc = q;
            self.op(q);
        }
        self.norm(base);
        let Some(rb) = self.num_of(base) else { unreachable!() };
        self.stack.truncate(base);
        let ia = self.b.ins().bitcast(types::I64, MemFlagsData::new(), ra);
        let ib = self.b.ins().bitcast(types::I64, MemFlagsData::new(), rb);
        let r = self.b.ins().select(c, ia, ib);
        let rf = self.b.ins().bitcast(types::F64, MemFlagsData::new(), r);
        self.in_select = false;
        self.stack.push(Opd::Num(rf));
        self.skip_to = Some(l2 - 1);
        self.fused_join = Some(l2);
        true
    }

    fn buf_macro(&mut self, pc: usize) -> bool {
        use overture_engine::builtins::stdnative::buffer::{intr_for_name, intr_info};
        if !self.tier2 || !self.spec {
            return false;
        }
        let Some(l) = self.layout else { return false };
        if l.ta_tag_off == 0 || !overture_base::options().opt_typed_elems {
            return false;
        }
        let (src, owned) = match self.stack.last() {
            Some(&Opd::Ref(_, src)) => (src, false),
            Some(Opd::Mem) => (self.pos(self.stack.len() - 1), true),
            _ => return false,
        };
        let code = self.code;
        let ops = &code.ops;
        let (Some(Op::GetProp(pidx)), Some(Op::Swap)) = (ops.get(pc + 1), ops.get(pc + 2)) else { return false };
        let name = code.strs[*pidx as usize].to_rust();
        let Some(want) = intr_for_name(&name) else { return false };
        let Some(info) = intr_info(want) else { return false };
        let d = self.plan.depth[pc];
        let mut dd = d + 2;
        let mut q = pc + 3;
        let (callpc, argc) = loop {
            if q >= ops.len() || self.plan.leaders[q] || self.blocks.contains_key(&q) || self.gmap.contains_key(&q) {
                return false;
            }
            match &ops[q] {
                Op::Num(_) => dd += 1,
                Op::GetVar(h, s) => match self.local_index(q, *h, *s) {
                    Ok(lc) if self.var_of[lc].is_some() => dd += 1,
                    _ => return false,
                },
                Op::Add | Op::Sub | Op::Mul | Op::Div => {
                    if dd < d + 4 {
                        return false;
                    }
                    dd -= 1;
                }
                Op::Call(a) if dd == d + 2 + *a as i32 => break (q, *a),
                _ => return false,
            }
            q += 1;
        };
        let (nargs, off_idx) = if info.write { (2u32, 1u32) } else { (1u32, 0u32) };
        if argc > nargs || (info.write && argc == 0) {
            return false;
        }
        let stmt = matches!(ops.get(callpc + 1), Some(Op::Pop)) && !self.plan.leaders[callpc + 1] && !self.blocks.contains_key(&(callpc + 1)) && !self.gmap.contains_key(&(callpc + 1));
        let saved = self.cur_pc;
        self.cur_pc = callpc;
        let _ = self.site(true);
        self.cur_pc = pc + 1;
        let _ = self.prop_site();
        self.cur_pc = saved;
        let (Some(Site::Addr(ca)), Some(Site::Addr(pa))) = (self.memo.get(&(1u8, callpc)).copied(), self.memo.get(&(2u8, pc + 1)).copied()) else { return false };
        let (c, p) = (self.call_fb(ca), self.prop_fb(pa));
        let (intr, nobj, shape, kind, holder, hshape, hidx) = (c.intr, c.nobj as u64, p.shape as u64, p.kind, p.holder as u64, p.hshape as u64, p.idx);
        if intr != want as u32 || nobj == 0 || shape == 0 || kind != 2 || holder == 0 || hshape == 0 {
            return false;
        }
        self.cold_on();
        let bb = self.blk();
        self.cold_off();
        let start = self.blk();
        self.b.ins().jump(start, &[]);
        self.b.switch_to_block(bb);
        self.cold_on();
        self.cur_pc = pc;
        self.emit_bail_ex(pc, false);
        self.cur_pc = saved;
        self.cold_off();
        self.b.switch_to_block(start);
        self.stack.pop();
        let base = self.stack.len();
        for q in pc + 3..callpc {
            self.cur_pc = q;
            self.op(q);
        }
        self.cur_pc = saved;
        let mut xs = Vec::new();
        for k in 0..argc as usize {
            self.norm(base + k);
            let Some(x) = self.num_of(base + k) else { unreachable!() };
            xs.push(x);
        }
        self.stack.truncate(base);
        let isobj = self.tag_eq(src, 7);
        let c1 = self.blk();
        self.br(isobj, c1, bb);
        self.b.switch_to_block(c1);
        let o = self.load_obj(src);
        let sh = self.load_shape(o, &l);
        let eq = self.b.ins().icmp_imm(IntCC::Equal, sh, shape as i64);
        let c2 = self.blk();
        self.br(eq, c2, bb);
        self.b.switch_to_block(c2);
        let pr = self.b.ins().load(types::I64, TRUSTED, o, l.proto as i32);
        let prw = pr;
        let pr = self.obj_ptr(pr);
        let peq = self.b.ins().icmp_imm(IntCC::Equal, prw, holder as i64);
        let c3 = self.blk();
        self.br(peq, c3, bb);
        self.b.switch_to_block(c3);
        let hs = self.b.ins().load(types::I64, TRUSTED, pr, l.shape as i32);
        let hseq = self.b.ins().icmp_imm(IntCC::Equal, hs, hshape as i64);
        let c4 = self.blk();
        self.br(hseq, c4, bb);
        self.b.switch_to_block(c4);
        let hvp = self.b.ins().load(types::I64, TRUSTED, pr, l.vals_ptr as i32);
        let fw = self.b.ins().load(types::I64, TRUSTED, hvp, (hidx as i64 * l.prop_size as i64) as i32);
        let want_w = self.b.ins().iconst(types::I64, nobj as i64);
        let feq = self.b.ins().icmp(IntCC::Equal, fw, want_w);
        let c5 = self.blk();
        self.br(feq, c5, bb);
        self.b.switch_to_block(c5);
        let view = self.buf_receiver_ok(&l, src, bb);
        let off = if argc > off_idx { xs[off_idx as usize] } else { self.b.ins().f64const(0.0) };
        let val = if info.write { Some(xs[0]) } else { None };
        let consts: Vec<f64> = ops[pc + 3..callpc].iter().filter_map(|o| if let Op::Num(c) = o { Some(*c) } else { None }).collect();
        let off_const = if consts.len() == argc as usize && argc > off_idx {
            let c = consts[off_idx as usize];
            if c >= 0.0 && c < 1.0e9 && c.fract() == 0.0 { Some(c as i64) } else { None }
        } else {
            None
        };
        let Some(r) = self.buf_access(&l, want, view, off, off_const, val, bb) else { unreachable!() };
        if owned {
            self.drop_at(src);
        }
        if stmt {
            self.skip_to = Some(callpc + 1);
        } else {
            self.stack.push(Opd::Num(r));
            self.skip_to = Some(callpc);
        }
        true
    }

    fn push_macro(&mut self, pc: usize) -> bool {
        if !self.tier2 || !self.spec {
            return false;
        }
        let Some(l) = self.layout else { return false };
        let Some(&Opd::Ref(rl, src)) = self.stack.last() else { return false };
        let code = self.code;
        let ops = &code.ops;
        let (Some(Op::GetProp(pidx)), Some(Op::Swap)) = (ops.get(pc + 1), ops.get(pc + 2)) else { return false };
        if self.is_length(*pidx as u32) {
            return false;
        }
        let d = self.plan.depth[pc];
        let mut dd = d + 2;
        let mut q = pc + 3;
        let callpc = loop {
            if q >= ops.len() || self.plan.leaders[q] || self.blocks.contains_key(&q) || self.gmap.contains_key(&q) {
                return false;
            }
            match &ops[q] {
                Op::Num(_) => dd += 1,
                Op::GetVar(h, s) => match self.local_index(q, *h, *s) {
                    Ok(lc) if self.var_of[lc].is_some() => dd += 1,
                    _ => return false,
                },
                Op::Add | Op::Sub | Op::Mul | Op::Div => {
                    if dd < d + 4 {
                        return false;
                    }
                    dd -= 1;
                }
                Op::Call(1) if dd == d + 3 => break q,
                _ => return false,
            }
            q += 1;
        };
        let stmt = matches!(ops.get(callpc + 1), Some(Op::Pop)) && !self.plan.leaders[callpc + 1] && !self.blocks.contains_key(&(callpc + 1)) && !self.gmap.contains_key(&(callpc + 1));
        let saved = self.cur_pc;
        self.cur_pc = callpc;
        let _ = self.site(true);
        self.cur_pc = pc + 1;
        let _ = self.prop_site();
        self.cur_pc = saved;
        let (Some(Site::Addr(ca)), Some(Site::Addr(pa))) = (self.memo.get(&(1u8, callpc)).copied(), self.memo.get(&(2u8, pc + 1)).copied()) else { return false };
        let (c, p) = (self.call_fb(ca), self.prop_fb(pa));
        let (mut intr, mut nobj, shape, kind, holder, hshape, hidx) = (c.intr, c.nobj as u64, p.shape as u64, p.kind, p.holder as u64, p.hshape as u64, p.idx);
        if intr == 0 || nobj == 0 {
            if let Some(w) = self.tni_method_intrinsic(callpc, 1, 32) {
                intr = 32;
                nobj = w;
            }
        }
        if overture_base::log::enabled(overture_base::log::Level::Debug, "emit") {
            overture_base::log::debug("emit", format_args!("push_macro pc={pc} intr={intr} nobj={nobj:#x} shape={shape:#x} kind={kind} holder={holder:#x} hshape={hshape:#x}"));
        }
        if intr != 32 || nobj == 0 || shape == 0 || kind != 2 || holder == 0 || hshape == 0 {
            return false;
        }
        self.cold_on();
        let bb = self.blk();
        self.cold_off();
        let pm = if self.mem_of[rl].is_some() && self.var_s[rl].is_none() { self.pmemo.get(&rl).copied() } else { None };
        let gj = self.blk();
        self.b.append_block_param(gj, types::I64);
        self.b.append_block_param(gj, types::I64);
        let chain = self.blk();
        if let Some((vv, ov, pv)) = pm {
            let valid = self.b.use_var(vv);
            let hit = self.blk();
            self.b.ins().brif(valid, hit, &[], chain, &[]);
            self.b.switch_to_block(hit);
            let ho = self.b.use_var(ov);
            let hv = self.b.use_var(pv);
            self.b.ins().jump(gj, &[ho.into(), hv.into()]);
        } else {
            self.b.ins().jump(chain, &[]);
        }
        self.b.switch_to_block(chain);
        let isobj = self.tag_eq(src, 7);
        let c1 = self.blk();
        self.br(isobj, c1, bb);
        self.b.switch_to_block(c1);
        let o = self.load_obj(src);
        let sh = self.load_shape(o, &l);
        let eq = self.b.ins().icmp_imm(IntCC::Equal, sh, shape as i64);
        let c2 = self.blk();
        self.br(eq, c2, bb);
        self.b.switch_to_block(c2);
        let pr = self.b.ins().load(types::I64, TRUSTED, o, l.proto as i32);
        let prw = pr;
        let pr = self.obj_ptr(pr);
        let peq = self.b.ins().icmp_imm(IntCC::Equal, prw, holder as i64);
        let c3 = self.blk();
        self.br(peq, c3, bb);
        self.b.switch_to_block(c3);
        let hs = self.b.ins().load(types::I64, TRUSTED, pr, l.shape as i32);
        let hseq = self.b.ins().icmp_imm(IntCC::Equal, hs, hshape as i64);
        let c4 = self.blk();
        self.br(hseq, c4, bb);
        self.b.switch_to_block(c4);
        let hvp = self.b.ins().load(types::I64, TRUSTED, pr, l.vals_ptr as i32);
        let fw = self.b.ins().load(types::I64, TRUSTED, hvp, (hidx as i64 * l.prop_size as i64) as i32);
        let want = self.b.ins().iconst(types::I64, nobj as i64);
        let feq = self.b.ins().icmp(IntCC::Equal, fw, want);
        let c5 = self.blk();
        self.br(feq, c5, bb);
        self.b.switch_to_block(c5);
        let arr = self.b.ins().load(types::I8, TRUSTED, o, l.array as i32);
        let c6 = self.blk();
        self.br(arr, c6, bb);
        self.b.switch_to_block(c6);
        let ext = self.b.ins().load(types::I8, TRUSTED, o, l.extensible as i32);
        let c7 = self.blk();
        self.br(ext, c7, bb);
        self.b.switch_to_block(c7);
        let dict = self.b.ins().load(types::I64, TRUSTED, o, l.dict as i32);
        let c8 = self.blk();
        self.b.ins().brif(dict, bb, &[], c8, &[]);
        self.b.switch_to_block(c8);
        let vp = self.b.ins().load(types::I64, TRUSTED, o, l.vals_ptr as i32);
        let isnum = self.slot_is_num(vp);
        let c9 = self.blk();
        self.br(isnum, c9, bb);
        self.b.switch_to_block(c9);
        let ro = self.b.ins().load(types::I8, TRUSTED, o, l.has_ro as i32);
        let wr = self.b.ins().icmp_imm(IntCC::Equal, ro, 0);
        let c10 = self.blk();
        self.br(wr, c10, bb);
        self.b.switch_to_block(c10);
        if let Some((vv, ov, pv)) = pm {
            let one = self.b.ins().iconst(types::I8, 1);
            self.b.def_var(ov, o);
            self.b.def_var(pv, vp);
            self.b.def_var(vv, one);
        }
        self.b.ins().jump(gj, &[o.into(), vp.into()]);
        self.b.switch_to_block(gj);
        let o = self.b.block_params(gj)[0];
        let vp = self.b.block_params(gj)[1];
        let n = self.unbox_num(vp);
        let elen = self.b.ins().load(types::I64, TRUSTED, o, l.elems_len as i32);
        let ecap = self.b.ins().load(types::I64, TRUSTED, o, l.elems_cap as i32);
        let lenf = self.b.ins().fcvt_from_sint(types::F64, elen);
        let same = self.b.ins().fcmp(FloatCC::Equal, lenf, n);
        let c11 = self.blk();
        self.br(same, c11, bb);
        self.b.switch_to_block(c11);
        let ek = self.b.ins().load(types::I8, TRUSTED, o, l.elems_kind as i32);
        let kdbl = self.b.ins().icmp_imm(IntCC::Equal, ek, 1);
        let kint = self.b.ins().icmp_imm(IntCC::Equal, ek, 3);
        let kok = self.b.ins().icmp_imm(IntCC::NotEqual, ek, 2);
        let c12 = self.blk();
        self.br(kok, c12, bb);
        let cur = c12;
        self.b.switch_to_block(bb);
        self.cold_on();
        let saved_pc = self.cur_pc;
        self.cur_pc = pc;
        self.emit_bail_ex(pc, false);
        self.cur_pc = saved_pc;
        self.cold_off();
        self.b.switch_to_block(cur);
        self.stack.pop();
        let base = self.stack.len();
        for q in pc + 3..callpc {
            self.cur_pc = q;
            self.op(q);
        }
        self.cur_pc = saved_pc;
        self.norm(base);
        let Some(x) = self.num_of(base) else { unreachable!() };
        self.stack.truncate(base);
        let join = self.blk();
        self.b.append_block_param(join, types::F64);
        let fast = self.blk();
        self.cold_on();
        let grow = self.blk();
        self.cold_off();
        let room = self.b.ins().icmp(IntCC::UnsignedLessThan, elen, ecap);
        self.br(room, fast, grow);
        self.b.switch_to_block(fast);
        let ep = self.b.ins().load(types::I64, TRUSTED, o, l.elems_ptr as i32);
        let kd = self.blk();
        let kn = self.blk();
        let ki = self.blk();
        let kiok = self.blk();
        let kv = self.blk();
        let cont = self.blk();
        self.br(kdbl, kd, kn);
        self.b.switch_to_block(kd);
        let off = self.b.ins().imul_imm(elen, 8);
        let slot = self.b.ins().iadd(ep, off);
        self.b.ins().store(TRUSTED, x, slot, 0);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(kn);
        self.b.ins().brif(kint, ki, &[], kv, &[]);
        self.b.switch_to_block(ki);
        let (ixi, iok) = self.i32_exact(x);
        self.b.ins().brif(iok, kiok, &[], grow, &[]);
        self.b.switch_to_block(kiok);
        let off = self.b.ins().imul_imm(elen, 4);
        let slot = self.b.ins().iadd(ep, off);
        self.b.ins().store(TRUSTED, ixi, slot, 0);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(kv);
        let off = self.b.ins().imul_imm(elen, VSZ as i64);
        let slot = self.b.ins().iadd(ep, off);
        self.box_num(slot, x);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
        let nl = self.b.ins().iadd_imm_s(elen, 1);
        self.b.ins().store(TRUSTED, nl, o, l.elems_len as i32);
        let n1 = self.b.ins().fcvt_from_sint(types::F64, nl);
        self.b.ins().store(TRUSTED, n1, vp, 0);
        self.b.ins().jump(join, &[n1.into()]);
        self.b.switch_to_block(grow);
        let rs = self.pos(base);
        let vs = self.pos(base + 1);
        self.copy_val(rs, src);
        self.box_num(vs, x);
        let vmv = self.vm;
        self.call("ov_f_arraypush", &[vmv, rs]);
        self.store_tag(rs, 0);
        let vp2 = self.b.ins().load(types::I64, TRUSTED, o, l.vals_ptr as i32);
        let n2 = self.unbox_num(vp2);
        self.b.ins().jump(join, &[n2.into()]);
        self.b.switch_to_block(join);
        let nres = self.b.block_params(join)[0];
        self.kill_after_push();
        if stmt {
            self.skip_to = Some(callpc + 1);
        } else {
            self.stack.push(Opd::Num(nres));
            self.skip_to = Some(callpc);
        }
        true
    }

    fn literal_len(&self, pc: usize) -> (u32, bool) {
        let d = self.plan.depth[pc];
        let (mut k, mut nums) = (0u32, true);
        let end = self.code.ops.len().min(pc + 1 + 512);
        for q in pc + 1..end {
            let dq = self.plan.depth[q];
            if dq <= d || self.plan.leaders[q] {
                break;
            }
            match &self.code.ops[q] {
                Op::ArrayPush if dq == d + 2 => {
                    k += 1;
                    let int = matches!(&self.code.ops[q - 1], Op::Num(x) if self.plan.depth[q - 1] == d + 1 && x.fract() == 0.0 && x.abs() < 2147483648.0 && !(*x == 0.0 && x.is_sign_negative()));
                    nums &= int;
                }
                Op::ArrayHole if dq == d + 1 => {
                    k += 1;
                    nums = false;
                }
                Op::ArraySpread if dq == d + 2 => break,
                _ => {}
            }
        }
        (k, nums && k > 0)
    }

    fn array_push_fast(&mut self) -> bool {
        let Some(l) = self.layout else { return false };
        let n = self.stack.len();
        let (src, borrowed) = match self.stack[n - 2] {
            Opd::Ref(_, s) => (s, true),
            Opd::Mem => (self.pos(n - 2), false),
            _ => return false,
        };
        let vnum = match self.stack[n - 1] {
            Opd::Num(x) => Some(x),
            Opd::Int(x) => Some(self.int_to_f64(x)),
            Opd::Mem => None,
            _ => return false,
        };
        self.cold_on();
        let slow = self.blk();
        self.cold_off();
        let join = self.blk();
        let x = match vnum {
            Some(x) => x,
            None => {
                let v = self.pos(n - 1);
                let isn = self.tag_eq(v, 3);
                let c = self.blk();
                self.br(isn, c, slow);
                self.b.switch_to_block(c);
                self.unbox_num(v)
            }
        };
        let isobj = self.tag_eq(src, 7);
        let c1 = self.blk();
        self.br(isobj, c1, slow);
        self.b.switch_to_block(c1);
        let o = self.load_obj(src);
        let arr = self.b.ins().load(types::I8, TRUSTED, o, l.array as i32);
        let c2 = self.blk();
        self.br(arr, c2, slow);
        self.b.switch_to_block(c2);
        let dict = self.b.ins().load(types::I64, TRUSTED, o, l.dict as i32);
        let c3 = self.blk();
        self.b.ins().brif(dict, slow, &[], c3, &[]);
        self.b.switch_to_block(c3);
        let vp = self.b.ins().load(types::I64, TRUSTED, o, l.vals_ptr as i32);
        let isnum = self.slot_is_num(vp);
        let c4 = self.blk();
        self.br(isnum, c4, slow);
        self.b.switch_to_block(c4);
        let ro = self.b.ins().load(types::I8, TRUSTED, o, l.has_ro as i32);
        let wr = self.b.ins().icmp_imm(IntCC::Equal, ro, 0);
        let c5 = self.blk();
        self.br(wr, c5, slow);
        self.b.switch_to_block(c5);
        let len = self.unbox_num(vp);
        let elen = self.b.ins().load(types::I64, TRUSTED, o, l.elems_len as i32);
        let ecap = self.b.ins().load(types::I64, TRUSTED, o, l.elems_cap as i32);
        let lenf = self.b.ins().fcvt_from_sint(types::F64, elen);
        let same = self.b.ins().fcmp(FloatCC::Equal, lenf, len);
        let c6 = self.blk();
        self.br(same, c6, slow);
        self.b.switch_to_block(c6);
        let room = self.b.ins().icmp(IntCC::UnsignedLessThan, elen, ecap);
        let c7 = self.blk();
        self.br(room, c7, slow);
        self.b.switch_to_block(c7);
        let ek = self.b.ins().load(types::I8, TRUSTED, o, l.elems_kind as i32);
        let kdbl = self.b.ins().icmp_imm(IntCC::Equal, ek, 1);
        let kint = self.b.ins().icmp_imm(IntCC::Equal, ek, 3);
        let kok = self.b.ins().icmp_imm(IntCC::NotEqual, ek, 2);
        let c8 = self.blk();
        self.br(kok, c8, slow);
        self.b.switch_to_block(c8);
        let ep = self.b.ins().load(types::I64, TRUSTED, o, l.elems_ptr as i32);
        let kd = self.blk();
        let kn = self.blk();
        let ki = self.blk();
        let kiok = self.blk();
        let kv = self.blk();
        let cont = self.blk();
        self.br(kdbl, kd, kn);
        self.b.switch_to_block(kd);
        let off = self.b.ins().imul_imm(elen, 8);
        let slot = self.b.ins().iadd(ep, off);
        self.b.ins().store(TRUSTED, x, slot, 0);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(kn);
        self.b.ins().brif(kint, ki, &[], kv, &[]);
        self.b.switch_to_block(ki);
        let (ixi, iok) = self.i32_exact(x);
        self.b.ins().brif(iok, kiok, &[], slow, &[]);
        self.b.switch_to_block(kiok);
        let off = self.b.ins().imul_imm(elen, 4);
        let slot = self.b.ins().iadd(ep, off);
        self.b.ins().store(TRUSTED, ixi, slot, 0);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(kv);
        let off = self.b.ins().imul_imm(elen, VSZ as i64);
        let slot = self.b.ins().iadd(ep, off);
        self.box_num(slot, x);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
        let nl = self.b.ins().iadd_imm_s(elen, 1);
        self.b.ins().store(TRUSTED, nl, o, l.elems_len as i32);
        let n1 = self.b.ins().fcvt_from_sint(types::F64, nl);
        self.b.ins().store(TRUSTED, n1, vp, 0);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(slow);
        self.b.set_cold_block(slow);
        self.cold_on();
        let rs = self.pos(n - 2);
        let vs = self.pos(n - 1);
        if borrowed {
            self.copy_or_clone(rs, src);
        }
        if let Some(x) = vnum {
            self.box_num(vs, x);
        }
        let vmv = self.vm;
        self.call("ov_f_arraypush", &[vmv, rs]);
        if borrowed {
            self.drop_at(rs);
            self.store_tag(rs, 0);
        }
        self.b.ins().jump(join, &[]);
        self.cold_off();
        self.b.switch_to_block(join);
        self.kill_memos();
        self.stack.pop();
        true
    }

    fn array_push_priv(&mut self) -> bool {
        let Some(l) = self.layout else { return false };
        let n = self.stack.len();
        let mut target: Option<usize> = None;
        let (src, borrowed) = match self.stack[n - 2] {
            Opd::Ref(rl, s) => {
                target = Some(rl);
                (s, true)
            }
            Opd::Mem => (self.pos(n - 2), false),
            _ => return false,
        };
        let vnum = match self.stack[n - 1] {
            Opd::Num(x) => Some(x),
            Opd::Int(x) => Some(self.int_to_f64(x)),
            Opd::Mem => None,
            _ => return false,
        };
        self.cold_on();
        let slow = self.blk();
        self.cold_off();
        let join = self.blk();
        let x = match vnum {
            Some(x) => x,
            None => {
                let v = self.pos(n - 1);
                let isn = self.tag_eq(v, 3);
                let c = self.blk();
                self.br(isn, c, slow);
                self.b.switch_to_block(c);
                self.unbox_num(v)
            }
        };
        let o = self.load_obj(src);
        let elen = self.b.ins().load(types::I64, TRUSTED, o, l.elems_len as i32);
        let ecap = self.b.ins().load(types::I64, TRUSTED, o, l.elems_cap as i32);
        let room = self.b.ins().icmp(IntCC::UnsignedLessThan, elen, ecap);
        let c1 = self.blk();
        self.br(room, c1, slow);
        self.b.switch_to_block(c1);
        let ek = self.b.ins().load(types::I8, TRUSTED, o, l.elems_kind as i32);
        let kdbl = self.b.ins().icmp_imm(IntCC::Equal, ek, 1);
        let ep = self.b.ins().load(types::I64, TRUSTED, o, l.elems_ptr as i32);
        let kd = self.blk();
        let kn = self.blk();
        let ki = self.blk();
        let kiok = self.blk();
        let kv0 = self.blk();
        let kv = self.blk();
        let cont = self.blk();
        self.br(kdbl, kd, kn);
        self.b.switch_to_block(kd);
        let off = self.b.ins().imul_imm(elen, 8);
        let slot = self.b.ins().iadd(ep, off);
        self.b.ins().store(TRUSTED, x, slot, 0);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(kn);
        let kint = self.b.ins().icmp_imm(IntCC::Equal, ek, 3);
        self.b.ins().brif(kint, ki, &[], kv0, &[]);
        self.b.switch_to_block(kv0);
        let kvl = self.b.ins().icmp_imm(IntCC::Equal, ek, 0);
        self.b.ins().brif(kvl, kv, &[], slow, &[]);
        self.b.switch_to_block(ki);
        let (ixi, iok) = self.i32_exact(x);
        self.b.ins().brif(iok, kiok, &[], slow, &[]);
        self.b.switch_to_block(kiok);
        let off = self.b.ins().imul_imm(elen, 4);
        let slot = self.b.ins().iadd(ep, off);
        self.b.ins().store(TRUSTED, ixi, slot, 0);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(kv);
        let off = self.b.ins().imul_imm(elen, VSZ as i64);
        let slot = self.b.ins().iadd(ep, off);
        self.box_num(slot, x);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
        let nl = self.b.ins().iadd_imm_s(elen, 1);
        self.b.ins().store(TRUSTED, nl, o, l.elems_len as i32);
        let vp = self.b.ins().load(types::I64, TRUSTED, o, l.vals_ptr as i32);
        let n1 = self.b.ins().fcvt_from_sint(types::F64, nl);
        self.b.ins().store(TRUSTED, n1, vp, 0);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(slow);
        self.b.set_cold_block(slow);
        self.cold_on();
        let rs = self.pos(n - 2);
        let vs = self.pos(n - 1);
        if borrowed {
            self.copy_or_clone(rs, src);
        }
        if let Some(x) = vnum {
            self.box_num(vs, x);
        }
        let vmv = self.vm;
        self.call("ov_f_arraypush", &[vmv, rs]);
        if borrowed {
            self.drop_at(rs);
            self.store_tag(rs, 0);
        }
        self.b.ins().jump(join, &[]);
        self.cold_off();
        self.b.switch_to_block(join);
        match target {
            Some(rl) => self.kill_memo_of(rl),
            None => self.kill_memos(),
        }
        self.stack.pop();
        true
    }

    fn try_method_fuse(&mut self, pc: usize) -> bool {
        if self.layout.is_none() {
            return false;
        }
        let ops = &self.code.ops;
        let (Some(Op::GetProp(idx)), Some(Op::Swap)) = (ops.get(pc + 1), ops.get(pc + 2)) else { return false };
        if (pc + 1..=pc + 2).any(|q| self.plan.leaders[q] || self.blocks.contains_key(&q) || self.gmap.contains_key(&q)) {
            return false;
        }
        let idx = *idx as u32;
        if self.is_length(idx) {
            return false;
        }
        let i = self.stack.len() - 1;
        match self.stack[i] {
            Opd::Ref(l, src) => {
                self.stack[i] = Opd::Mem;
                self.stack.push(Opd::Mem);
                self.cur_pc = pc + 1;
                self.cur_ref = Some(l);
                self.emit_getprop(idx, i, Some(src), false);
                let this = self.pos(i + 1);
                self.copy_or_clone(this, src);
            }
            Opd::Mem => {
                let (a, b) = (self.pos(i), self.pos(i + 1));
                self.copy_val(b, a);
                self.stack.push(Opd::Mem);
                self.cur_pc = pc + 1;
                self.emit_getprop(idx, i, Some(b), false);
            }
            _ => return false,
        }
        self.skip_to = Some(pc + 2);
        true
    }

    fn math_fusion(&mut self, pc: usize) -> Option<(u64, u32, u64, usize, u32, i64)> {
        if !self.tier2 || !self.spec || self.layout.is_none() {
            return None;
        }
        let ops = &self.code.ops;
        let (Some(Op::Dup), Some(Op::GetProp(_)), Some(Op::Swap)) = (ops.get(pc + 1), ops.get(pc + 2), ops.get(pc + 3)) else { return None };
        if (pc + 1..=pc + 3).any(|q| self.plan.leaders[q] || self.blocks.contains_key(&q) || self.gmap.contains_key(&q)) {
            return None;
        }
        let d0 = self.plan.depth[pc];
        let mut q = pc + 4;
        let (callpc, argc) = loop {
            if q >= ops.len() || self.plan.leaders[q] || self.blocks.contains_key(&q) || self.gmap.contains_key(&q) {
                return None;
            }
            if let Op::Call(a) = ops[q] {
                if self.plan.depth[q] == d0 + 2 + a as i32 {
                    break (q, a);
                }
            }
            q += 1;
        };
        let (id, nobj) = self.fused_intr(callpc, argc)?;
        let saved = self.cur_pc;
        self.cur_pc = pc + 2;
        let _ = self.prop_site();
        let fb = self.fb_own(1);
        self.cur_pc = saved;
        let (shape, ix) = fb?;
        self.math_fused = Some(self.stack.len() - 1);
        Some((shape, ix, nobj, callpc, argc, id))
    }

    fn collect_math_shapes(&mut self) {
        if !self.tier2 || !self.spec || self.layout.is_none() {
            return;
        }
        let n = self.code.ops.len();
        for pc in 0..n.saturating_sub(3) {
            if self.plan.depth[pc] < 0 {
                continue;
            }
            let ops = &self.code.ops;
            if !(matches!(ops[pc], Op::GetGlobal(_)) && matches!(ops[pc + 1], Op::Dup) && matches!(ops[pc + 2], Op::GetProp(_)) && matches!(ops[pc + 3], Op::Swap)) {
                continue;
            }
            let saved = self.cur_pc;
            self.cur_pc = pc + 2;
            let _ = self.prop_site();
            let fb = self.fb_own(1);
            self.cur_pc = saved;
            if let Some((shape, ix)) = fb {
                if !self.math_shapes.contains(&shape) {
                    self.math_shapes.push(shape);
                }
                self.declare_math_memo(pc, shape, ix);
            }
        }
    }

    fn declare_math_memo(&mut self, pc: usize, shape: u64, ix: u32) {
        let d0 = self.plan.depth[pc];
        let n = self.code.ops.len();
        let mut q = pc + 4;
        let (callpc, argc) = loop {
            if q >= n || self.plan.leaders[q] {
                return;
            }
            if let Op::Call(a) = self.code.ops[q] {
                if self.plan.depth[q] == d0 + 2 + a as i32 {
                    break (q, a);
                }
            }
            q += 1;
        };
        let Some((_, nobj)) = self.fused_intr(callpc, argc) else { return };
        if self.mathmemo.contains_key(&(shape, ix, nobj)) {
            return;
        }
        let v = self.b.declare_var(types::I8);
        let z8 = self.b.ins().iconst(types::I8, 0);
        self.b.def_var(v, z8);
        self.mathmemo.insert((shape, ix, nobj), v);
    }

    pub(super) fn kill_if_math_shape(&mut self, shape: u64) {
        if self.math_shapes.contains(&shape) {
            self.kill_memos();
        }
    }

    fn math_macro(&mut self, pc: usize, idx: u32) -> bool {
        let Some(l) = self.layout else { return false };
        if !self.tier2 || !self.spec {
            return false;
        }
        let Some((shape, ix, nobj, callpc, argc, id)) = self.math_fusion(pc) else { return false };
        self.math_fused = None;
        let mut args: Vec<Value> = Vec::new();
        let mut kinds: Vec<(Option<usize>, f64)> = Vec::new();
        for q in pc + 4..callpc {
            match &self.code.ops[q] {
                Op::Num(x) => kinds.push((None, *x)),
                Op::GetVar(h, s) => match self.local_index(q, *h, *s) {
                    Ok(lc) if self.var_of[lc].is_some() => kinds.push((Some(lc), 0.0)),
                    _ => return false,
                },
                _ => return false,
            }
        }
        if kinds.len() != argc as usize {
            return false;
        }
        let saved = self.cur_pc;
        self.cur_pc = pc;
        let cache = self.site(false);
        self.cur_pc = saved;
        self.cold_on();
        let bb = self.blk();
        self.cold_off();
        let mvar = match self.mathmemo.get(&(shape, ix, nobj)).copied() {
            Some(v) => v,
            None => {
                let v = self.b.declare_var(types::I8);
                let z8 = self.b.ins().iconst(types::I8, 0);
                self.b.def_var(v, z8);
                v
            }
        };
        let mv = self.b.use_var(mvar);
        let gchk = self.blk();
        let after = self.blk();
        self.b.ins().brif(mv, after, &[], gchk, &[]);
        self.b.switch_to_block(gchk);
        let (ok, slot) = self.global_guard(cache);
        let c1 = self.blk();
        self.br(ok, c1, bb);
        self.b.switch_to_block(c1);
        let w = self.load_word(slot);
        let tag = self.load_tag(slot);
        let isobj = self.tag_cmp(tag, 7);
        let c2 = self.blk();
        self.br(isobj, c2, bb);
        self.b.switch_to_block(c2);
        let o = self.obj_ptr(w);
        let sh = self.load_shape(o, &l);
        let eq = self.b.ins().icmp_imm(IntCC::Equal, sh, shape as i64);
        let c3 = self.blk();
        self.br(eq, c3, bb);
        self.b.switch_to_block(c3);
        let plain = self.b.ins().load(types::I8, TRUSTED, o, l.plain as i32);
        let c4 = self.blk();
        self.br(plain, c4, bb);
        self.b.switch_to_block(c4);
        let vp = self.b.ins().load(types::I64, TRUSTED, o, l.vals_ptr as i32);
        let fw = self.b.ins().load(types::I64, TRUSTED, vp, (ix as i64 * l.prop_size as i64) as i32);
        let want = self.b.ins().iconst(types::I64, nobj as i64);
        let same = self.b.ins().icmp(IntCC::Equal, fw, want);
        let c5 = self.blk();
        self.br(same, c5, bb);
        self.b.switch_to_block(c5);
        let one = self.b.ins().iconst(types::I8, 1);
        self.b.def_var(mvar, one);
        self.b.ins().jump(after, &[]);
        self.b.switch_to_block(bb);
        self.cold_on();
        let saved_pc = self.cur_pc;
        self.cur_pc = pc;
        self.emit_bail_ex(pc, false);
        self.cur_pc = saved_pc;
        self.cold_off();
        self.b.switch_to_block(after);
        let _ = idx;
        for (lc, c) in kinds {
            let v = match lc {
                Some(lc) => {
                    let var = self.var_of[lc].unwrap();
                    self.b.use_var(var)
                }
                None => self.b.ins().f64const(c),
            };
            args.push(v);
        }
        let r = self.intr_calc(id, args[0], args.get(1).copied());
        self.stack.push(Opd::Num(r));
        self.skip_to = Some(callpc);
        true
    }

    fn emit_math_head(&mut self, p: usize, shape: u64, ix: u32, nobj: u64, pc: usize) {
        let l = self.layout.unwrap();
        let a = self.pos(p);
        self.cold_on();
        let bb = self.blk();
        self.cold_off();
        let isobj = self.tag_eq(a, 7);
        let c1 = self.blk();
        self.br(isobj, c1, bb);
        self.b.switch_to_block(c1);
        let w = self.load_word(a);
        let o = self.obj_ptr(w);
        let sh = self.load_shape(o, &l);
        let eq = self.b.ins().icmp_imm(IntCC::Equal, sh, shape as i64);
        let c2 = self.blk();
        self.br(eq, c2, bb);
        self.b.switch_to_block(c2);
        let plain = self.b.ins().load(types::I8, TRUSTED, o, l.plain as i32);
        let c3 = self.blk();
        self.br(plain, c3, bb);
        self.b.switch_to_block(c3);
        let vp = self.b.ins().load(types::I64, TRUSTED, o, l.vals_ptr as i32);
        let fw = self.b.ins().load(types::I64, TRUSTED, vp, (ix as i64 * l.prop_size as i64) as i32);
        let want = self.b.ins().iconst(types::I64, nobj as i64);
        let same = self.b.ins().icmp(IntCC::Equal, fw, want);
        let c4 = self.blk();
        self.br(same, c4, bb);
        let cur = c4;
        self.b.switch_to_block(bb);
        self.cold_on();
        let saved_pc = self.cur_pc;
        self.cur_pc = pc;
        self.emit_bail_ex(pc, false);
        self.cur_pc = saved_pc;
        self.cold_off();
        self.b.switch_to_block(cur);
        self.b.ins().store(TRUSTED, want, a, 0);
        let this = self.pos(p + 1);
        self.b.ins().store(TRUSTED, w, this, 0);
        self.stack.push(Opd::Mem);
    }

    fn emit_fused_intr(&mut self, base: usize, argc: u32, id: i64, nobj: u64, xs: Vec<Value>) {
        self.materialize(base);
        self.materialize(base + 1);
        let a = self.pos(base);
        let isobj = self.tag_eq(a, 7);
        let payload = self.b.ins().load(types::I64, TRUSTED, a, 0);
        let want = self.b.ins().iconst(types::I64, nobj as i64);
        let same = self.b.ins().icmp(IntCC::Equal, payload, want);
        let ok = self.b.ins().band(isobj, same);
        let fast = self.blk();
        let slow = self.blk();
        let join = self.blk();
        self.br(ok, fast, slow);
        self.b.switch_to_block(fast);
        let r = self.intr_calc(id, xs[0], xs.get(1).copied());
        self.box_num(a, r);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(slow);
        let n = self.stack.len();
        for i in base + 2..n {
            self.materialize(i);
        }
        self.emit_call(base, argc, None, vec![false; argc as usize]);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(join);
    }

    pub(super) fn emit_call_generic(&mut self, base: usize, argc: u32) {
        let a = self.pos(base);
        let cache = self.site(true);
        let vm = self.vm;
        let exc = self.exc();
        let argc_v = self.iconst32(argc as i64);
        let st = self.call("ov_f_call_cached", &[vm, argc_v, a, exc, cache]).unwrap();
        self.check(st);
    }

    fn emit_call(&mut self, base: usize, argc: u32, nums: Option<Vec<Value>>, nh: Vec<bool>) {
        let a = self.pos(base);
        let cache = self.site(true);
        let vm = self.vm;
        let csnap = self.t2_call_snap();
        let natives = csnap.is_none_or(|s| s.nobj != 0);
        if (self.compact && nums.is_none()) || csnap.is_some_and(|s| s.obj == 0 && s.nobj == 0) {
            let exc = self.exc();
            let argc_v = self.iconst32(argc as i64);
            let st = self.call("ov_f_call_cached", &[vm, argc_v, a, exc, cache]).unwrap();
            self.check(st);
            return;
        }
        let tag = self.load_tag(a);
        let isobj = self.tag_cmp(tag, 7);
        let payload = self.b.ins().load(types::I64, TRUSTED, a, 0);
        let cobj = self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::CC_OBJ);
        let same = self.b.ins().icmp(IntCC::Equal, payload, cobj);
        let realm = self.b.ins().load(types::I32, TRUSTED, vm, overture_engine::fast::VM_REALM);
        let crealm = self.b.ins().load(types::I32, TRUSTED, cache, overture_engine::fast::CC_REALM);
        let sr = self.b.ins().icmp(IntCC::Equal, realm, crealm);
        let c1 = self.b.ins().band(isobj, same);
        let hit = self.b.ins().band(c1, sr);
        let fast = self.blk();
        let slow = self.blk();
        let join = self.blk();
        let with_nf = nums.is_some();
        let go = self.target_block(with_nf);
        let mono = self.blk();
        let link = self.can_link();
        let alt = if link { self.blk() } else { slow };
        self.b.ins().brif(hit, mono, &[], alt, &[]);
        self.b.switch_to_block(mono);
        let count = link && !self.tier2;
        if count {
            self.count_mono(cache);
        }
        let mt = calls::Target {
            code: self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::CC_CODE),
            env: self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::CC_ENV),
            ff: self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::CC_FF),
            nf: if with_nf {
                Some((
                    self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::CC_NF),
                    self.b.ins().load(types::I32, TRUSTED, cache, overture_engine::fast::CC_NARITY),
                ))
            } else {
                None
            },
        };
        self.jump_target(go, mt);
        if link {
            self.b.switch_to_block(alt);
            let c = self.blk();
            let cobj = self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::CC_OBJ);
            let filled = self.b.ins().icmp_imm(IntCC::NotEqual, cobj, 0);
            let ok = self.b.ins().band(isobj, filled);
            self.br(ok, c, slow);
            self.b.switch_to_block(c);
            let lt = self.closure_target(payload, slow, with_nf);
            if count {
                self.count_edge(cache, lt.code, a);
            }
            self.jump_target(go, lt);
        }
        self.b.switch_to_block(go);
        let tg = self.target_params(go);
        let depth = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_DEPTH);
        let max = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_MAX_DEPTH);
        let room = self.b.ins().icmp(IntCC::UnsignedLessThan, depth, max);
        self.b.ins().brif(room, fast, &[], slow, &[]);

        self.b.switch_to_block(fast);
        let d1 = self.b.ins().iadd_imm_s(depth, 1);
        self.b.ins().store(TRUSTED, d1, vm, overture_engine::fast::VM_DEPTH);
        let hold = self.b.ins().stack_addr(types::I64, self.ctx_ss, 0);
        self.b.ins().store(TRUSTED, payload, hold, 40);
        if let Some(nv) = nums {
            let (nf, nar) = tg.nf.unwrap();
            let has = self.b.ins().icmp_imm(IntCC::NotEqual, nf, 0);
            let same_arity = self.b.ins().icmp_imm(IntCC::Equal, nar, argc as i64);
            let usable = self.b.ins().band(has, same_arity);
            let numb = self.blk();
            let regb = self.blk();
            self.b.ins().brif(usable, numb, &[], regb, &[]);
            self.b.switch_to_block(numb);
            self.store_tag(a, 0);
            let mut cargs = vec![vm, tg.code, tg.env, payload];
            cargs.extend(nv.iter().copied());
            self.pre_call();
            let nsig = self.b.import_signature(num_sig(self.cc, argc as usize));
            let c = self.b.ins().call_indirect(nsig, nf, &cargs);
            let r = self.b.inst_results(c)[0];
            self.b.ins().store(TRUSTED, depth, vm, overture_engine::fast::VM_DEPTH);
            let fl = self.b.ins().load(types::I8, TRUSTED, vm, overture_engine::fast::VM_NFLAG);
            let good = self.blk();
            let bad = self.blk();
            self.b.ins().brif(fl, bad, &[], good, &[]);
            self.b.switch_to_block(good);
            self.box_num(a, r);
            self.drop_call_args(base, &nh);
            self.b.ins().jump(join, &[]);
            self.b.switch_to_block(bad);
            let nret = self.b.ins().iadd_imm_s(vm, overture_engine::fast::VM_NRET as i64);
            let zero8 = self.b.ins().iconst(types::I8, 0);
            self.b.ins().store(TRUSTED, zero8, vm, overture_engine::fast::VM_NFLAG);
            let is_exc = self.b.ins().icmp_imm(IntCC::Equal, fl, 1);
            let eb = self.blk();
            let vb = self.blk();
            self.b.ins().brif(is_exc, eb, &[], vb, &[]);
            self.b.switch_to_block(eb);
            let exc = self.exc();
            self.copy_val(exc, nret);
            self.store_tag(nret, 0);
            self.drop_call_args(base, &nh);
            self.b.ins().jump(self.unwind, &[]);
            self.b.switch_to_block(vb);
            self.copy_val(a, nret);
            self.store_tag(nret, 0);
            self.drop_call_args(base, &nh);
            self.b.ins().jump(join, &[]);
            self.b.switch_to_block(regb);
        }
        let ff = tg.ff;
        let cx = self.b.ins().stack_addr(types::I64, self.ctx_ss, 0);
        self.b.ins().store(TRUSTED, tg.code, cx, 0);
        self.b.ins().store(TRUSTED, tg.env, cx, 8);
        let this = self.b.ins().iadd_imm_s(a, VSZ as i64);
        self.b.ins().store(TRUSTED, this, cx, 16);
        let keep = self.b.ins().iadd_imm_s(cx, 40);
        self.b.ins().store(TRUSTED, keep, cx, 24);
        let zero = self.b.ins().iconst(types::I64, 0);
        self.b.ins().store(TRUSTED, zero, cx, 32);
        self.store_tag(a, 0);
        let args_ptr = self.b.ins().iadd_imm_s(a, 2 * VSZ as i64);
        let argc_v = self.iconst32(argc as i64);
        self.pre_call();
        let sig = self.b.import_signature(fast_sig(self.cc));
        let c = self.b.ins().call_indirect(sig, ff, &[vm, cx, args_ptr, argc_v, a]);
        let st = self.b.inst_results(c)[0];
        self.b.ins().store(TRUSTED, depth, vm, overture_engine::fast::VM_DEPTH);
        let err = self.blk();
        let okb = self.blk();
        self.b.ins().brif(st, err, &[], okb, &[]);
        self.b.switch_to_block(okb);
        self.drop_call_args(base, &nh);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(err);
        let exc = self.exc();
        self.copy_val(exc, a);
        self.store_tag(a, 0);
        self.drop_call_args(base, &nh);
        self.b.ins().jump(self.unwind, &[]);

        self.b.switch_to_block(slow);
        if natives {
            self.emit_intrinsic(base, argc, a, cache, payload, isobj, join);
        }
        let exc = self.exc();
        let argc_v = self.iconst32(argc as i64);
        let st = self.call("ov_f_call_cached", &[vm, argc_v, a, exc, cache]).unwrap();
        self.check(st);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(join);
    }

    fn op(&mut self, pc: usize) {
        if let Some(m) = &self.compact_mask {
            self.compact = m.get(pc).copied().unwrap_or(false);
        }
        let code = self.code;
        let synth = self.synth.take();
        let op = synth.as_ref().unwrap_or(&code.ops[pc]);
        if self.trace_pcs {
            self.b.set_srcloc(crate::b3emit::cl::ir::SourceLoc::new(pc as u32));
        }
        self.unwind = self.catch_block(pc);
        if !matches!(op, Op::GuardCall(..) | Op::InitVar(..) | Op::PushScope(_) | Op::Pop | Op::Undefined | Op::Null | Op::Nop | Op::CopyScope) {
            self.undef_at = None;
        }
        if self.argelim.is_some() && synth.is_none() && self.argelim_op(pc) {
            return;
        }
        if self.has_ints && self.spec {
            if self.int_op(pc) {
                return;
            }
            self.norm_for(op);
        }
        match op {
            Op::Nop => {}
            Op::Typeof | Op::TypeofGlobal(_) | Op::Str(_) if self.try_typeof_fused(pc) => {}
            Op::Typeof if self.try_typeof_value() => {}
            Op::Str(_) if self.try_str_eq(pc) => {}
            Op::Eq | Op::Ne | Op::StrictEq | Op::StrictNe if self.try_const_eq(pc, op) => {}
            Op::CopyScope if !self.env_mode || self.plan.scopes[pc].last().is_some_and(|s| self.plan.reg_scope(*s)) => {}
            Op::GetGlobal(_) if self.pure_self.is_some() => {
                let i = self.stack.len();
                self.stack.push(Opd::Mem);
            }
            Op::Return if self.pure_self.is_some() => {
                let i = self.stack.len() - 1;
                let x = self.pure_f64(i);
                self.b.ins().return_(&[x]);
                self.terminated = true;
            }
            Op::Call(argc) if self.pure_self.is_some() => self.pure_call(*argc),
            Op::GuardCall(t, n, g) => self.emit_guard_call(pc, *t, *n, *g),
            Op::GetVarEnv(t, h, sl) => {
                let ev = self.ovr_var(*t);
                let ep = self.b.use_var(ev);
                self.env_ovr = Some(ep);
                self.evkey = Some((*t, *h, *sl));
                let p = self.stack.len();
                self.stack.push(Opd::Mem);
                let dst = self.pos(p);
                if self.want_num(pc) {
                    self.cur_pc = pc;
                    let x = self.emit_getouter_num(*h, *sl, dst);
                    self.stack[p] = Opd::Num(x);
                } else {
                    self.emit_getouter(*h, *sl, dst);
                }
                self.env_ovr = None;
                self.evkey = None;
            }
            Op::SetVarEnv(t, h, sl) => {
                let ev = self.ovr_var(*t);
                let ep = self.b.use_var(ev);
                self.env_ovr = Some(ep);
                self.evkey = Some((*t, *h, *sl));
                let i = self.stack.len() - 1;
                if let (Opd::Num(x), true) = (self.stack[i], self.layout.is_some()) {
                    let src = self.pos(i);
                    self.emit_setouter_num(*h, *sl, x, src);
                } else {
                    self.materialize(i);
                    let src = self.pos(i);
                    self.emit_setouter(*h, *sl, src);
                }
                self.env_ovr = None;
                self.evkey = None;
                self.stack.pop();
            }
            Op::GuardFn(t, g) => self.emit_guard_value(true, *t, *g),
            Op::GuardProp(i, g) => self.emit_guard_value(false, *i, *g),
            Op::GuardAcc(t, g) => self.emit_guard_acc(pc, *t, *g),
            Op::HofGuard(id, g) => self.emit_hof_guard(*id, *g),
            Op::TryStart(_) => {
                self.materialize_all();
                if self.env_mode {
                    let v = match self.try_env.get(&pc) {
                        Some(v) => *v,
                        _ => self.b.declare_var(types::I64),
                    };
                    let e = self.b.use_var(self.cur_env);
                    self.b.def_var(v, e);
                    self.try_env.insert(pc, v);
                }
            }
            Op::TryEnd => {}
            Op::Gosub(t) => {
                let i = self.stack.len();
                self.stack.push(Opd::Mem);
                self.materialize_all();
                let a = self.pos(i);
                let r = self.b.ins().f64const((pc + 1) as f64);
                self.box_num(a, r);
                self.jump_to(pc, *t);
                self.terminated = true;
            }
            Op::Ret => {
                let i = self.stack.len() - 1;
                self.materialize_all();
                let a = self.pos(i);
                let x = self.unbox_num(a);
                self.store_tag(a, 0);
                self.stack.pop();
                let sites = self.plan.rets.get(&pc).cloned().unwrap_or_default();
                for s in sites {
                    let k = self.b.ins().f64const(s as f64);
                    let hit = self.b.ins().fcmp(FloatCC::Equal, x, k);
                    let next = self.blk();
                    let tb = self.target(s as u32);
                    self.b.ins().brif(hit, tb, &[], next, &[]);
                    self.b.switch_to_block(next);
                }
                self.b.ins().trap(TrapCode::unwrap_user(10));
                self.terminated = true;
            }
            Op::StashRet => {
                let i = self.stack.len() - 1;
                let dst = self.addr(self.ret_idx.unwrap());
                self.materialize_ref(i);
                self.drop_at(dst);
                match self.stack[i] {
                    Opd::Num(x) => self.box_num(dst, x),
                    Opd::Int(x) => {
                        let f = self.int_to_f64(x);
                        self.box_num(dst, f)
                    }
                    Opd::Bool(x) => self.store_bool(dst, x),
                    _ => {
                        let src = self.pos(i);
                        self.copy_val(dst, src);
                        self.store_tag(src, 0);
                    }
                }
                self.stack.pop();
            }
            Op::UnstashRet => {
                let p = self.stack.len();
                self.stack.push(Opd::Mem);
                let src = self.addr(self.ret_idx.unwrap());
                let dst = self.pos(p);
                self.copy_val(dst, src);
                self.store_tag(src, 0);
            }
            Op::VecLoop(k, t) => {
                self.materialize_all();
                let n = self.stack.len();
                let m = (*k & 0xff) as usize;
                let r = ((*k >> 8) & 0xff) as usize;
                let base = self.pos(n - m);
                let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
                let kv = self.iconst32(*k as i64);
                let st = self.call("ov_f_vecloop", &[vm, ctx, kv, base, exc]).unwrap();
                let failed = self.blk();
                let cont = self.blk();
                self.b.ins().brif(st, failed, &[], cont, &[]);
                self.b.switch_to_block(failed);
                let tb = self.target(*t);
                self.b.ins().jump(tb, &[]);
                self.b.switch_to_block(cont);
                self.stack.truncate(n - m);
                for _ in 0..r {
                    self.stack.push(Opd::Mem);
                }
            }
            Op::ForOfNext(t) => {
                self.materialize_all();
                let n = self.stack.len();
                let a = self.pos(n - 2);
                if let Some(d) = self.pair_pattern(pc, n) {
                    self.emit_forof_pair(pc, *t, n, a, d);
                }
                let cont = self.blk();
                let gen = self.blk();
                let out = self.pos(n);
                self.emit_forof_index(a, out, cont, gen);
                self.b.switch_to_block(gen);
                let (vm, exc) = (self.vm, self.exc());
                let st = self.call("ov_f_forof_next", &[vm, a, exc]).unwrap();
                let done = self.b.ins().icmp_imm(IntCC::Equal, st, 2);
                let donep = self.blk();
                let chk = self.blk();
                self.b.ins().brif(done, donep, &[], chk, &[]);
                self.b.switch_to_block(chk);
                self.b.ins().brif(st, self.unwind, &[], cont, &[]);
                self.b.switch_to_block(donep);
                let tb = self.target(*t);
                self.b.ins().jump(tb, &[]);
                self.b.switch_to_block(cont);
                self.stack.push(Opd::Mem);
            }
            Op::ForAwaitResult(t) => {
                self.materialize_all();
                let n = self.stack.len();
                let a = self.pos(n - 3);
                let (vm, exc) = (self.vm, self.exc());
                let st = self.call("ov_f_forawait_result", &[vm, a, exc]).unwrap();
                let done = self.b.ins().icmp_imm(IntCC::Equal, st, 2);
                let donep = self.blk();
                let chk = self.blk();
                let cont = self.blk();
                self.b.ins().brif(done, donep, &[], chk, &[]);
                self.b.switch_to_block(chk);
                self.b.ins().brif(st, self.unwind, &[], cont, &[]);
                self.b.switch_to_block(donep);
                let tb = self.target(*t);
                self.b.ins().jump(tb, &[]);
                self.b.switch_to_block(cont);
                self.stack[n - 1] = Opd::Mem;
            }
            Op::ForInStart => {
                let n = self.stack.len();
                self.materialize(n - 1);
                let a = self.pos(n - 1);
                let (vm, exc) = (self.vm, self.exc());
                let st = self.call("ov_f_forin_start", &[vm, a, exc]).unwrap();
                let cont = self.blk();
                self.b.ins().brif(st, self.unwind, &[], cont, &[]);
                self.b.switch_to_block(cont);
                self.stack[n - 1] = Opd::Mem;
                if self.layout.is_some() && !self.resumable {
                    let sp = self.call("ov_f_forin_state", &[a]).unwrap();
                    let v = match self.forin_vars.get(&(n - 1)) {
                        Some(v) => *v,
                        None => {
                            let v = self.b.declare_var(types::I64);
                            self.forin_vars.insert(n - 1, v);
                            v
                        }
                    };
                    self.b.def_var(v, sp);
                }
            }
            Op::ForInNext(t) => {
                self.materialize_all();
                let n = self.stack.len();
                let it = self.pos(n - 1);
                let dst = self.pos(n);
                let (vm, exc) = (self.vm, self.exc());
                let slow = self.blk();
                let fin = self.blk();
                if let (Some(v), Some(l)) = (self.forin_vars.get(&(n - 1)).copied(), self.layout) {
                    use overture_engine::fast::{FI_HSHAPE, FI_INDEX, FI_KEYS, FI_LEN, FI_OBJ, FI_SHAPE, VM_FORIN_HINT};
                    let sp = self.b.use_var(v);
                    let c1 = self.blk();
                    let c2 = self.blk();
                    let c3 = self.blk();
                    let c4 = self.blk();
                    self.b.ins().brif(sp, c1, &[], slow, &[]);
                    self.b.switch_to_block(c1);
                    let idx = self.b.ins().load(types::I64, TRUSTED, sp, FI_INDEX);
                    let len = self.b.ins().load(types::I64, TRUSTED, sp, FI_LEN);
                    let more = self.b.ins().icmp(IntCC::UnsignedLessThan, idx, len);
                    self.br(more, c2, slow);
                    self.b.switch_to_block(c2);
                    let ow = self.b.ins().load(types::I64, TRUSTED, sp, FI_OBJ);
                    let o = self.obj_ptr(ow);
                    let sh = self.b.ins().load(types::I64, TRUSTED, o, l.shape as i32);
                    let want = self.b.ins().load(types::I64, TRUSTED, sp, FI_SHAPE);
                    let same = self.b.ins().icmp(IntCC::Equal, sh, want);
                    self.br(same, c3, slow);
                    self.b.switch_to_block(c3);
                    let dict = self.b.ins().load(types::I64, TRUSTED, o, l.dict as i32);
                    self.b.ins().brif(dict, slow, &[], c4, &[]);
                    self.b.switch_to_block(c4);
                    let kp = self.b.ins().load(types::I64, TRUSTED, sp, FI_KEYS);
                    let off = self.b.ins().ishl_imm(idx, 3);
                    let ka = self.b.ins().iadd(kp, off);
                    let kw = self.b.ins().load(types::I64, TRUSTED, ka, 0);
                    let nx = self.b.ins().iadd_imm_s(idx, 1);
                    self.b.ins().store(TRUSTED, nx, sp, FI_INDEX);
                    let payload = self.mask_ptr(kw);
                    self.inc_rc(payload);
                    self.b.ins().store(TRUSTED, kw, dst, 0);
                    let hs = self.b.ins().load(types::I64, TRUSTED, sp, FI_HSHAPE);
                    self.b.ins().store(TRUSTED, hs, vm, VM_FORIN_HINT);
                    self.b.ins().store(TRUSTED, kw, vm, VM_FORIN_HINT + 8);
                    self.b.ins().store(TRUSTED, idx, vm, VM_FORIN_HINT + 16);
                    self.b.ins().jump(fin, &[]);
                } else {
                    self.b.ins().jump(slow, &[]);
                }
                self.b.switch_to_block(slow);
                let st = self.call("ov_f_forin_next", &[vm, it, dst, exc]).unwrap();
                let done = self.b.ins().icmp_imm(IntCC::Equal, st, 2);
                let donep = self.blk();
                let chk = self.blk();
                let cont = self.blk();
                self.b.ins().brif(done, donep, &[], chk, &[]);
                self.b.switch_to_block(chk);
                self.b.ins().brif(st, self.unwind, &[], cont, &[]);
                self.b.switch_to_block(donep);
                let tb = self.target(*t);
                self.b.ins().jump(tb, &[]);
                self.b.switch_to_block(cont);
                self.b.ins().jump(fin, &[]);
                self.b.switch_to_block(fin);
                self.stack.push(Opd::Mem);
            }
            Op::HofElem(t) => {
                let n = self.stack.len();
                let borrowed = match self.stack[n - 2] {
                    Opd::Ref(l, src) => {
                        self.elem_ref = Some(l);
                        Some(src)
                    }
                    _ => None,
                };
                if borrowed.is_some() {
                    self.stack[n - 2] = Opd::Mem;
                } else {
                    self.materialize(n - 2);
                }
                self.hof_skip = Some(*t);
                let wn = borrowed.is_some() && self.want_num(pc);
                self.emit_getelem(n, borrowed, wn);
                self.elem_ref = None;
                self.hof_skip = None;
                self.stack.pop();
            }
            Op::Undefined | Op::Null => {
                let i = self.stack.len();
                self.stack.push(Opd::Mem);
                if self.pure_self.is_none() {
                    let a = self.pos(i);
                    self.store_tag(a, if matches!(op, Op::Null) { 1 } else { 0 });
                }
                self.undef_at = Some(i);
            }
            Op::True | Op::False => {
                let v = self.b.ins().iconst(types::I8, matches!(op, Op::True) as i64);
                self.stack.push(Opd::Bool(v));
            }
            Op::Num(x) => {
                let v = self.b.ins().f64const(*x);
                self.stack.push(Opd::Num(v));
            }
            Op::Str(idx) if synth.is_none() && self.str_eq_next(pc) => self.emit_str_eq(pc, *idx),
            Op::Str(idx) => {
                let i = self.stack.len();
                self.stack.push(Opd::Mem);
                let a = self.pos(i);
                match self.layout.map(|l| l.code_strs).filter(|o| *o != 0) {
                    Some(off) => {
                        let code = self.b.ins().load(types::I64, TRUSTED, self.ctx, 0);
                        let sp = self.b.ins().load(types::I64, TRUSTED, code, off as i32);
                        let w = self.b.ins().load(types::I64, TRUSTED, sp, *idx as i32 * 8);
                        let payload = self.mask_ptr(w);
                        self.inc_rc(payload);
                        self.b.ins().store(TRUSTED, w, a, 0);
                    }
                    None => {
                        let (ctx, k) = (self.ctx, self.iconst32(*idx as i64));
                        self.call("ov_f_str", &[ctx, k, a]);
                    }
                }
            }
            Op::Pop => {
                let i = self.stack.len() - 1;
                if let Opd::Mem = self.stack[i] {
                    if self.undef_at == Some(i) {
                        self.undef_at = None;
                    } else {
                        let a = self.pos(i);
                        self.drop_at(a);
                    }
                }
                self.stack.pop();
            }
            Op::Dup if self.push_macro(pc) || self.buf_macro(pc) => {}
            Op::Dup if self.dup_str_eq(pc) => {}
            Op::Dup => {
                let i = self.stack.len() - 1;
                match self.stack[i] {
                    Opd::Mem => {
                        let (src, dst) = (self.pos(i), self.pos(i + 1));
                        self.copy_or_clone(dst, src);
                        self.stack.push(Opd::Mem);
                    }
                    o => self.stack.push(o),
                }
            }
            Op::Dup2 => {
                let n = self.stack.len();
                for k in 0..2 {
                    let i = n - 2 + k;
                    match self.stack[i] {
                        Opd::Mem => {
                            let (src, dst) = (self.pos(i), self.pos(n + k));
                            self.copy_or_clone(dst, src);
                            self.stack.push(Opd::Mem);
                        }
                        o => self.stack.push(o),
                    }
                }
            }
            Op::Swap => {
                let n = self.stack.len();
                self.materialize(n - 1);
                self.materialize(n - 2);
                let (a, b2) = (self.pos(n - 1), self.pos(n - 2));
                for off in [0] {
                    let x = self.b.ins().load(types::I64, TRUSTED, a, off);
                    let y = self.b.ins().load(types::I64, TRUSTED, b2, off);
                    self.b.ins().store(TRUSTED, y, a, off);
                    self.b.ins().store(TRUSTED, x, b2, off);
                }
            }
            Op::Rot3 | Op::Rot4 => {
                let k = if matches!(op, Op::Rot3) { 3 } else { 4 };
                let n = self.stack.len();
                for i in n - k..n {
                    self.materialize(i);
                }
                let addrs: Vec<Value> = (n - k..n).map(|i| self.pos(i)).collect();
                let words: Vec<Value> = addrs.iter().map(|a| self.b.ins().load(types::I64, TRUSTED, *a, 0)).collect();
                self.b.ins().store(TRUSTED, words[k - 1], addrs[0], 0);
                for j in 1..k {
                    self.b.ins().store(TRUSTED, words[j - 1], addrs[j], 0);
                }
            }
            Op::CheckObjectCoercible => {
                let i = self.stack.len() - 1;
                if let Opd::Mem | Opd::Ref(..) = self.stack[i] {
                    self.materialize(i);
                    let a = self.pos(i);
                    let u = self.tag_eq(a, 0);
                    let n = self.tag_eq(a, 1);
                    let bad = self.b.ins().bor(u, n);
                    self.cold_on();
                    let slow = self.blk();
                    self.cold_off();
                    let join = self.blk();
                    self.b.ins().brif(bad, slow, &[], join, &[]);
                    self.b.switch_to_block(slow);
                    let (vm, exc) = (self.vm, self.exc());
                    let st = self.call("ov_f_coercible", &[vm, a, exc]).unwrap();
                    self.check(st);
                    self.b.ins().jump(join, &[]);
                    self.b.switch_to_block(join);
                }
            }
            Op::ToStr => {
                let i = self.stack.len() - 1;
                self.materialize(i);
                let a = self.pos(i);
                let is_str = self.tag_eq(a, 5);
                let slow = self.blk();
                let join = self.blk();
                self.b.ins().brif(is_str, join, &[], slow, &[]);
                self.b.switch_to_block(slow);
                self.unop_helper(8, a);
                self.b.ins().jump(join, &[]);
                self.b.switch_to_block(join);
            }
            Op::GetArg(i) if self.spec && (self.num_arity.is_some() || self.pure_self.is_some()) => {
                let x = self.num_params[*i as usize];
                self.stack.push(Opd::Num(x));
            }
            Op::GetArg(i) => {
                let p = self.stack.len();
                self.stack.push(Opd::Mem);
                let dst = self.pos(p);
                let have = self.blk();
                let none = self.blk();
                let j = self.blk();
                let c = self.b.ins().icmp_imm(IntCC::UnsignedGreaterThan, self.argc, *i as i64);
                self.b.ins().brif(c, have, &[], none, &[]);
                self.b.switch_to_block(have);
                let src = self.b.ins().iadd_imm_s(self.args, (*i as i64) * VSZ as i64);
                self.copy_or_clone(dst, src);
                self.b.ins().jump(j, &[]);
                self.b.switch_to_block(none);
                self.store_tag(dst, 0);
                self.b.ins().jump(j, &[]);
                self.b.switch_to_block(j);
            }
            Op::BindThis(h, sl) => {
                let (h, sl) = (*h, *sl);
                self.emit_bind_check(pc, h, sl);
                self.synth = Some(Op::Dup);
                self.op(pc);
                self.synth = Some(Op::InitVar(h, sl));
                self.op(pc);
            }
            Op::CreateArguments => {
                let l = self.plan.base[&FN_SID] + self.code.args_slot.unwrap() as usize;
                let idx = self.mem_of[l].unwrap();
                let dst = self.addr(idx);
                let (vm, ctx, args, argc) = (self.vm, self.ctx, self.args, self.argc);
                self.call("ov_f_createargs", &[vm, ctx, args, argc, dst]);
            }
            Op::GetRestArgs(i) => {
                let p = self.stack.len();
                self.stack.push(Opd::Mem);
                let dst = self.pos(p);
                let k = self.iconst32(*i as i64);
                let (vm, args, argc) = (self.vm, self.args, self.argc);
                self.call("ov_f_restargs", &[vm, args, argc, k, dst]);
            }
            Op::LoadThis => {
                let p = self.stack.len();
                self.stack.push(Opd::Mem);
                let dst = self.pos(p);
                let vm = self.vm;
                self.call("ov_f_loadthis", &[vm, dst]);
            }
            Op::GetVar(h, s) => match self.local_index(pc, *h, *s) {
                Ok(l) => {
                    if let Some(v) = self.var_of[l] {
                        let x = self.b.use_var(v);
                        self.stack.push(Opd::Num(x));
                    } else {
                        let src = self.mem_local(l);
                        if self.plan.locals[l].tdz {
                            self.tdz_guard(l, src);
                        }
                        let p = self.stack.len();
                        self.stack.push(Opd::Mem);
                        let fuse = match self.code.ops.get(pc + 1) {
                            Some(Op::GetProp(idx)) if !self.plan.leaders[pc + 1] && !self.blocks.contains_key(&(pc + 1)) && !self.gmap.contains_key(&(pc + 1)) && self.layout.is_some() => Some(*idx as u32),
                            _ => None,
                        };
                        if let Some(idx) = fuse {
                            self.cur_pc = pc + 1;
                            let wn = self.want_num(pc + 1);
                            self.getprop_ref(idx, p, src, l, wn);
                            self.skip = Some(pc + 1);
                        } else {
                            self.stack[p] = Opd::Ref(l, src);
                        }
                    }
                }
                Err(hops) => {
                    let p = self.stack.len();
                    self.stack.push(Opd::Mem);
                    let dst = self.pos(p);
                    if self.want_num(pc) {
                        self.cur_pc = pc;
                        let x = self.emit_getouter_num(hops, *s, dst);
                        self.stack[p] = Opd::Num(x);
                    } else {
                        self.emit_getouter(hops, *s, dst);
                    }
                }
            },
            Op::SetVar(h, s) | Op::InitVar(h, s) => {
                let is_init = matches!(op, Op::InitVar(..));
                let i = self.stack.len() - 1;
                match self.local_index(pc, *h, *s) {
                    Ok(l) => {
                        if let Some(v) = self.var_of[l] {
                            let x = match self.num_of(i) {
                                Some(x) => x,
                                None if self.spec => {
                                    let pcc = self.cur_pc;
                                    self.guard_num_operand(i, pcc)
                                }
                                None => self.trap_num_operand(i),
                            };
                            self.b.def_var(v, x);
                        } else if self.plan.unread[l] && (is_init || !self.plan.locals[l].tdz) {
                            if let Opd::Mem = self.stack[i] {
                                if self.undef_at == Some(i) {
                                    self.undef_at = None;
                                } else {
                                    let a = self.pos(i);
                                    self.drop_at(a);
                                }
                            }
                            self.stack.pop();
                            return;
                        } else {
                            let dst = self.mem_local(l);
                            if !is_init && self.plan.locals[l].tdz {
                                self.tdz_guard(l, dst);
                            }
                            if let Opd::Ref(..) = self.stack[i] {
                                self.materialize(i);
                            }
                            self.flush_refs(Some(l));
                            self.kill_memo_of(l);
                            if !(is_init && self.clean.contains(&l)) {
                                self.drop_at(dst);
                            }
                            match self.stack[i] {
                                Opd::Num(x) => self.box_num(dst, x),
                                Opd::Bool(x) => self.store_bool(dst, x),
                                _ => {
                                    let src = self.pos(i);
                                    self.copy_val(dst, src);
                                    self.store_tag(src, 0);
                                    self.clean.remove(&l);
                                }
                            }
                            if is_init {
                                self.tdz_ok.insert(l);
                            }
                        }
                    }
                    Err(hops) => {
                        if let (Opd::Num(x), false, true) = (self.stack[i], is_init, self.layout.is_some()) {
                            let src = self.pos(i);
                            self.emit_setouter_num(hops, *s, x, src);
                            self.stack.pop();
                            return;
                        }
                        self.materialize(i);
                        let src = self.pos(i);
                        if is_init {
                            self.emit_initouter(hops, *s, src);
                        } else {
                            self.emit_setouter(hops, *s, src);
                        }
                    }
                }
                self.stack.pop();
            }
            Op::PushScope(l) if self.env_mode && !self.plan.reg_scope(pc) => {
                if !self.inline_env_push(*l) {
                    let (ctx, lv) = (self.ctx, self.iconst32(*l as i64));
                    self.env_op("ov_f_env_push", &[ctx, lv]);
                }
                self.scope_enter(pc);
            }
            Op::PopScope if self.env_mode && !self.plan.scopes[pc].last().is_some_and(|s| self.plan.reg_scope(*s)) => {
                self.scope_exit(pc);
                if !self.inline_env_pop() {
                    self.env_op("ov_f_env_pop", &[]);
                }
            }
            Op::CopyScope if self.env_mode => {
                let pc = self.cur_pc;
                if !self.inline_env_copy(pc) {
                    self.env_op("ov_f_env_copy", &[]);
                }
            }
            Op::Closure(idx) => {
                let p = self.stack.len();
                self.stack.push(Opd::Mem);
                let dst = self.pos(p);
                let (vm, ctx) = (self.vm, self.ctx);
                let k = self.iconst32(*idx as i64);
                if self.env_mode {
                    let cur = self.b.use_var(self.cur_env);
                    self.call("ov_f_closure", &[vm, ctx, k, cur, dst]);
                } else if self.plan.snap_closure(pc) {
                    self.emit_snap_closure(pc, k, dst);
                } else {
                    self.call("ov_f_closure_plain", &[vm, ctx, k, dst]);
                }
            }
            Op::PushScope(_) => self.scope_enter(pc),
            Op::PopScope => self.scope_exit(pc),
            Op::NewObject if self.emit_new_object(pc) => {}
            Op::InitProp(_) if self.emit_lit_store(pc) => {}
            Op::NewObject => {
                let p = self.stack.len();
                self.stack.push(Opd::Mem);
                let dst = self.pos(p);
                let vm = self.vm;
                let cap = self.iconst32(self.literal_width(pc) as i64);
                self.call("ov_f_newobject", &[vm, dst, cap]);
            }
            Op::ToStr => {
                let i = self.stack.len() - 1;
                self.materialize(i);
                let a = self.pos(i);
                let isnum = self.tag_eq(a, 3);
                let isstr = self.tag_eq(a, 5);
                let ok = self.b.ins().bor(isnum, isstr);
                let slow = self.blk();
                let cont = self.blk();
                self.b.ins().brif(ok, cont, &[], slow, &[]);
                self.b.switch_to_block(slow);
                let (vm, exc) = (self.vm, self.exc());
                let st = self.call("ov_f_tostr", &[vm, a, exc]).unwrap();
                self.check(st);
                self.b.ins().jump(cont, &[]);
                self.b.switch_to_block(cont);
            }
            Op::Concat(n) => {
                let n = *n as usize;
                let at = self.stack.len() - n;
                for i in at..self.stack.len() {
                    self.materialize(i);
                }
                let a = self.pos(at);
                let (vm, exc) = (self.vm, self.exc());
                let k = self.iconst32(n as i64);
                let st = self.call("ov_f_concat", &[vm, a, k, exc]).unwrap();
                self.check(st);
                self.stack.truncate(at);
                self.stack.push(Opd::Mem);
            }
            Op::NewArray if self.emit_new_array() => {}
            Op::NewArray => {
                let p = self.stack.len();
                self.stack.push(Opd::Mem);
                let dst = self.pos(p);
                let vm = self.vm;
                let (k, nums) = self.literal_len(pc);
                if k > 0 && nums {
                    let kv = self.iconst32(k as i64);
                    let nv = self.iconst32(nums as i64);
                    self.call("ov_f_newarray_n", &[vm, kv, nv, dst]);
                } else {
                    self.call("ov_f_newarray", &[vm, dst]);
                }
            }
            Op::ArrayPushPriv if self.array_push_priv() => {}
            Op::ObjectSpread => {
                let n = self.stack.len();
                self.materialize(n - 1);
                self.materialize(n - 2);
                let a = self.pos(n - 2);
                let (vm, exc) = (self.vm, self.exc());
                let st = self.call("ov_f_objspread", &[vm, a, exc]).unwrap();
                self.check(st);
                self.stack.pop();
            }
            Op::ArrayPush if self.array_push_fast() => {}
            Op::ArrayPush | Op::ArrayPushPriv => {
                let n = self.stack.len();
                self.materialize(n - 1);
                self.materialize(n - 2);
                let a = self.pos(n - 2);
                let vm = self.vm;
                self.call("ov_f_arraypush", &[vm, a]);
                self.stack.pop();
            }
            Op::InitProp(idx) => {
                let n = self.stack.len();
                self.materialize(n - 1);
                self.materialize(n - 2);
                self.alloc.skip_wb = self.fresh_target(pc);
                self.emit_initprop(*idx as u32, n);
                self.alloc.skip_wb = false;
                self.stack.pop();
            }
            Op::GetGlobal(idx) => {
                if self.math_macro(pc, *idx as u32) {
                    return;
                }
                let p = self.stack.len();
                self.stack.push(Opd::Mem);
                self.emit_getglobal(*idx as u32, p);
                if let Some((shape, ix, nobj, ..)) = self.math_fusion(pc) {
                    self.emit_math_head(p, shape, ix, nobj, pc);
                    self.skip_to = Some(pc + 3);
                }
            }
            Op::SetGlobal(idx) => {
                let i = self.stack.len() - 1;
                self.materialize(i);
                let src = self.pos(i);
                self.emit_setglobal(*idx as u32, src);
                self.stack.pop();
            }
            Op::HasProp(idx) => {
                let i = self.stack.len() - 1;
                let memo = match self.stack[i] {
                    Opd::Ref(l, _) => self.hmemo.get(&(l, *idx)).copied(),
                    _ => None,
                };
                match memo {
                    Some(m) => self.emit_has_memo(*idx, i, m),
                    None => {
                        self.materialize(i);
                        self.emit_has(Some(*idx), i, None);
                    }
                }
            }
            Op::In => {
                let n = self.stack.len();
                self.materialize(n - 2);
                self.materialize(n - 1);
                self.emit_has(None, n - 2, None);
            }
            Op::InstanceOf => {
                let n = self.stack.len();
                self.materialize(n - 2);
                self.materialize(n - 1);
                let dst = self.pos(n - 2);
                let (vm, exc) = (self.vm, self.exc());
                let st = self.call("ov_f_instanceof", &[vm, dst, exc]).unwrap();
                self.check(st);
                let r = self.b.ins().load(types::I8, TRUSTED, dst, 0);
                self.stack.truncate(n - 2);
                self.stack.push(Opd::Bool(r));
            }
            Op::GetProp(idx) => {
                let i = self.stack.len() - 1;
                let wn = self.want_num(pc);
                if let Opd::Ref(rl, src) = self.stack[i] {
                    self.stack[i] = Opd::Mem;
                    self.getprop_ref(*idx as u32, i, src, rl, wn);
                } else {
                    self.materialize(i);
                    self.emit_getprop(*idx as u32, i, None, wn);
                }
            }
            Op::SetProp(idx) => {
                let n = self.stack.len();
                self.materialize_ref(n - 1);
                let borrowed = match self.stack[n - 2] {
                    Opd::Ref(rl, src) => {
                        self.cur_ref = Some(rl);
                        Some(src)
                    }
                    _ => None,
                };
                if borrowed.is_some() {
                    self.stack[n - 2] = Opd::Mem;
                } else {
                    self.materialize(n - 2);
                }
                if let Opd::Bool(_) | Opd::Num(_) = self.stack[n - 1] {
                } else {
                    self.materialize(n - 1);
                }
                let stmt = self.next_is_pop(pc);
                self.emit_setprop(*idx as u32, n, stmt, borrowed);
                if stmt {
                    self.stack.truncate(n - 2);
                    self.skip = Some(pc + 1);
                } else {
                    self.stack.pop();
                }
            }
            Op::GetElem => {
                let n = self.stack.len();
                let borrowed = match self.stack[n - 2] {
                    Opd::Ref(l, src) => {
                        self.elem_ref = Some(l);
                        Some(src)
                    }
                    _ => None,
                };
                if borrowed.is_some() {
                    self.stack[n - 2] = Opd::Mem;
                } else {
                    self.materialize(n - 2);
                }
                let wn = self.want_num(pc);
                self.emit_getelem(n, borrowed, wn);
                self.elem_ref = None;
                self.stack.pop();
            }
            Op::SetElem => {
                let n = self.stack.len();
                let borrowed = match self.stack[n - 3] {
                    Opd::Ref(l, src) => {
                        self.elem_ref = Some(l);
                        Some(src)
                    }
                    _ => None,
                };
                if borrowed.is_some() {
                    self.stack[n - 3] = Opd::Mem;
                } else {
                    self.materialize(n - 3);
                }
                let stmt = self.next_is_pop(pc);
                self.emit_setelem(n, stmt, borrowed);
                if stmt {
                    self.stack.truncate(n - 3);
                    self.skip = Some(pc + 1);
                } else {
                    self.stack.truncate(n - 2);
                }
            }
            Op::Call(argc) if self.tni_site(pc, *argc).is_some() && !(self.tier2 && self.stack[self.stack.len() - *argc as usize..].iter().all(|o| matches!(o, Opd::Num(_))) && self.fused_intr(pc, *argc).is_some()) => {
                let n = self.stack.len();
                let base = n - (*argc as usize + 2);
                let site = self.tni_site(pc, *argc).unwrap();
                self.emit_tni_call(pc, base, *argc, &site);
            }
            Op::Tni(id, argc) => self.emit_tni_op(*id, *argc),
            Op::ArgCount => self.emit_arg_count(),
            Op::Call(argc) => {
                let n = self.stack.len();
                let base = n - (*argc as usize + 2);
                let nums: Option<Vec<Value>> = if *argc <= 6 {
                    (base + 2..n).map(|i| if let Opd::Num(x) = self.stack[i] { Some(x) } else { None }).collect()
                } else {
                    None
                };
                let pre = self.math_fused.take() == Some(base);
                if let Some((id, nobj)) = self.fused_intr(pc, *argc) {
                    if let Some(xs) = nums.clone() {
                        if pre {
                            self.materialize(base);
                            self.materialize(base + 1);
                            let r = self.intr_calc(id, xs[0], xs.get(1).copied());
                            let a = self.pos(base);
                            self.box_num(a, r);
                            self.stack.truncate(base);
                            self.stack.push(Opd::Mem);
                            return;
                        }
                        self.emit_fused_intr(base, *argc, id, nobj, xs);
                        self.stack.truncate(base);
                        self.stack.push(Opd::Mem);
                        return;
                    }
                }
                let nh: Vec<bool> = (base + 2..n).map(|i| matches!(self.stack[i], Opd::Num(_) | Opd::Bool(_))).collect();
                for i in base..n {
                    self.materialize(i);
                }
                let awaited = self.resumable && matches!(self.code.kind, overture_engine::object::ClosureKind::Async | overture_engine::object::ClosureKind::AsyncArrow) && matches!(self.code.ops.get(pc + 1), Some(Op::Await));
                if awaited {
                    let vm = self.vm;
                    let fa = self.pos(base);
                    let r = self.hrefs["ov_f_await_mark"];
                    self.b.ins().call(r, &[vm, fa]);
                }
                self.emit_call(base, *argc, nums, nh);
                if awaited {
                    let vm = self.vm;
                    let z = self.b.ins().iconst(types::I64, 0);
                    self.b.ins().store(TRUSTED, z, vm, overture_engine::fast::VM_AWAIT_CALLEE);
                }
                self.stack.truncate(base);
                self.stack.push(Opd::Mem);
            }
            Op::New(argc) => {
                let n = self.stack.len();
                let base = n - (*argc as usize + 1);
                for i in base..n {
                    self.materialize(i);
                }
                let a = self.pos(base);
                self.helper_stmt("ov_f_new", &[*argc as i64], a, false);
                self.stack.truncate(base);
                self.stack.push(Opd::Mem);
            }
            Op::SuperCall(argc) => {
                let n = self.stack.len();
                let base = n - (*argc as usize + 2);
                for i in base..n {
                    self.materialize(i);
                }
                let a = self.pos(base);
                self.helper_stmt("ov_f_supercall", &[*argc as i64], a, false);
                self.stack.truncate(base);
                self.stack.push(Opd::Mem);
            }
            Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Mod | Op::Exp | Op::BitAnd | Op::BitOr | Op::BitXor | Op::Shl
            | Op::Shr | Op::UShr => {
                let k = Self::arith_kind(op).unwrap();
                self.binary_dispatch(false, None, Some(k), k.code());
            }
            Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::Eq | Op::Ne | Op::StrictEq | Op::StrictNe => {
                let (cc, code) = match op {
                    Op::Lt => (FloatCC::LessThan, 4),
                    Op::Le => (FloatCC::LessThanOrEqual, 5),
                    Op::Gt => (FloatCC::GreaterThan, 6),
                    Op::Ge => (FloatCC::GreaterThanOrEqual, 7),
                    Op::Eq => (FloatCC::Equal, 0),
                    Op::Ne => (FloatCC::NotEqual, 1),
                    Op::StrictEq => (FloatCC::Equal, 2),
                    _ => (FloatCC::NotEqual, 3),
                };
                self.binary_dispatch(true, Some(cc), None, code);
            }
            Op::Typeof if synth.is_none() && self.typeof_is_next(pc) => self.emit_typeof_is(pc),
            Op::Neg | Op::Plus | Op::BitNot | Op::Typeof | Op::Inc | Op::Dec | Op::ToNumeric => self.unary(op),
            Op::ToPropertyKeyOf | Op::ToPropertyKey if matches!(self.stack.last(), Some(Opd::Num(_))) => {}
            Op::Not => {
                let i = self.stack.len() - 1;
                let t = self.truthy_consume(i);
                let r = self.b.ins().bxor_imm_u(t, 1);
                self.stack[i] = Opd::Bool(r);
            }
            Op::Jump(t) => {
                if !self.try_typed_jump(pc, *t as usize) {
                    self.tgen.insert(*t as usize);
                    self.materialize_all();
                    self.jump_to(pc, *t);
                }
                self.terminated = true;
            }
            Op::JumpIfFalse(t) if self.spec && self.try_select(pc, *t as usize) => {}
            Op::JumpIfFalse(t) | Op::JumpIfTrue(t) => {
                let i = self.stack.len() - 1;
                let c = self.truthy_consume(i);
                self.stack.pop();
                self.materialize_all();
                let (tb, fb) = (self.target(*t), self.blocks[&(pc + 1)]);
                if matches!(op, Op::JumpIfFalse(_)) && self.exits_loop(pc, *t as usize) {
                    self.b.set_cold_block(tb);
                }
                if matches!(op, Op::JumpIfFalse(_)) {
                    self.b.ins().brif(c, fb, &[], tb, &[]);
                } else {
                    self.b.ins().brif(c, tb, &[], fb, &[]);
                }
                self.terminated = true;
            }
            Op::JumpIfFalseKeep(t) | Op::JumpIfTrueKeep(t) | Op::JumpIfNotNullishKeep(t) | Op::JumpIfNotUndefinedKeep(t) => {
                let i = self.stack.len() - 1;
                self.materialize_all();
                let a = self.pos(i);
                let jump_cond = match op {
                    Op::JumpIfFalseKeep(_) => {
                        let c = self.truthy_with(i, "ov_f_truthy_ref");
                        self.b.ins().bxor_imm_u(c, 1)
                    }
                    Op::JumpIfTrueKeep(_) => self.truthy_with(i, "ov_f_truthy_ref"),
                    Op::JumpIfNotNullishKeep(_) => {
                        let u = self.tag_eq(a, 0);
                        let n = self.tag_eq(a, 1);
                        let nl = self.b.ins().bor(u, n);
                        self.b.ins().bxor_imm_u(nl, 1)
                    }
                    _ => {
                        let u = self.tag_eq(a, 0);
                        self.b.ins().bxor_imm_u(u, 1)
                    }
                };
                let tb = self.target(*t);
                let fall = self.blocks[&(pc + 1)];
                let popb = self.blk();
                self.b.ins().brif(jump_cond, tb, &[], popb, &[]);
                self.b.switch_to_block(popb);
                self.drop_at(a);
                self.b.ins().jump(fall, &[]);
                self.terminated = true;
            }
            Op::Return => {
                let i = self.stack.len() - 1;
                let out = self.out;
                self.materialize_ref(i);
                let retnum = match self.stack[i] {
                    Opd::Num(x) if self.num_arity.is_some() => Some(x),
                    _ => None,
                };
                match self.stack[i] {
                    Opd::Num(x) => {
                        if retnum.is_none() {
                            self.box_num(out, x)
                        }
                    }
                    Opd::Bool(x) => self.store_bool(out, x),
                    _ => {
                        let src = self.pos(i);
                        self.copy_val(out, src);
                        self.store_tag(src, 0);
                    }
                }
                if self.code.kind == overture_engine::object::ClosureKind::DerivedConstructor && self.pure_self.is_none() {
                    if self.env_mode {
                        let cur = self.b.use_var(self.cur_env);
                        let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
                        let st = self.call("ov_f_derived_ret_env", &[vm, ctx, out, cur, exc]).unwrap();
                        self.check(st);
                    } else {
                        let l = self.plan.base[&FN_SID] + self.code.this_slot.unwrap() as usize;
                        let ta = self.mem_local(l);
                        let (vm, exc) = (self.vm, self.exc());
                        let st = self.call("ov_f_derived_ret", &[vm, out, ta, exc]).unwrap();
                        self.check(st);
                    }
                }
                for j in 0..i {
                    if let Opd::Mem = self.stack[j] {
                        let a = self.pos(j);
                        self.drop_at(a);
                    }
                }
                let mem_locals: Vec<usize> = (0..self.plan.locals.len()).filter(|l| self.mem_of[*l].is_some()).collect();
                for l in mem_locals {
                    let a = self.mem_local(l);
                    self.drop_at(a);
                }
                if let Some(r) = self.ret_idx {
                    let a = self.addr(r);
                    self.drop_at(a);
                }
                self.release_env();
                self.gen_cleanup();
                if self.num_arity.is_some() {
                    match retnum {
                        Some(x) => {
                            self.b.ins().return_(&[x]);
                        }
                        None => {
                            let isn = self.tag_eq(out, 3);
                            let yes = self.blk();
                            let no = self.blk();
                            self.b.ins().brif(isn, yes, &[], no, &[]);
                            self.b.switch_to_block(yes);
                            let x = self.unbox_num(out);
                            self.b.ins().return_(&[x]);
                            self.b.switch_to_block(no);
                            let fl = self.b.ins().iconst(types::I8, 2);
                            let vm = self.vm;
                            self.b.ins().store(TRUSTED, fl, vm, overture_engine::fast::VM_NFLAG);
                            let z = self.b.ins().f64const(0.0);
                            self.b.ins().return_(&[z]);
                        }
                    }
                } else {
                    let z = self.iconst32(0);
                    self.b.ins().return_(&[z]);
                }
                self.terminated = true;
            }
            Op::Throw => {
                let i = self.stack.len() - 1;
                self.materialize(i);
                let src = self.pos(i);
                let exc = self.exc();
                self.copy_val(exc, src);
                self.store_tag(src, 0);
                self.stack.pop();
                self.b.ins().jump(self.unwind, &[]);
                self.terminated = true;
            }
            Op::Yield | Op::Await | Op::GeneratorStart if self.resumable => self.emit_suspend(pc),
            Op::YieldDelegate if self.resumable && self.code.kind == overture_engine::object::ClosureKind::Generator => self.emit_delegate(pc),
            Op::GetIterator if synth.is_none() && matches!(self.code.ops.get(pc + 1), Some(Op::ForOfNext(_))) => {
                self.materialize_all();
                let n = self.stack.len();
                let v = self.pos(n - 1);
                let vm = self.vm;
                let r = self.call("ov_f_forof_arr", &[vm, v]).unwrap();
                let gen = self.blk();
                let join = self.blk();
                self.b.ins().brif(r, join, &[], gen, &[]);
                self.b.switch_to_block(gen);
                let (pops, pushes) = crate::plan::generic_effect(op).unwrap_or((1, 2));
                self.emit_generic(pc, pops, pushes);
                self.b.ins().jump(join, &[]);
                self.b.switch_to_block(join);
            }
            Op::GetIterator if synth.is_none() => {
                self.emit_destr(pc);
                let (pops, pushes) = crate::plan::generic_effect(op).unwrap_or((1, 2));
                self.emit_generic(pc, pops, pushes);
            }
            _ => match crate::plan::generic_effect(op) {
                Some((pops, pushes)) => self.emit_generic(pc, pops, pushes),
                None => {
                    self.b.ins().trap(TrapCode::unwrap_user(3));
                    self.terminated = true;
                }
            },
        }
    }
}
