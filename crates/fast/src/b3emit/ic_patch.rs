// Ported from JavaScriptCore ftl/FTLLowerDFGToB3.cpp, ftl/FTLLazySlowPath.cpp, ftl/FTLPatchpointExceptionHandle.cpp and jit/JITInlineCacheGenerator.cpp, BSD-2-Clause, Copyright Apple Inc.
use super::cl::Syms;
use super::ic::{KIND_ABSENT, KIND_ADD_CHECKED, KIND_OWN_READ, KIND_OWN_WRITE, KIND_PROTO_DEEP, KIND_PROTO_READ, KIND_STR_PROTO};
use super::{Emitter, Opd, TRUSTED};
use crate::b3emit::cl::ir::{self, types, InstBuilder, MemFlagsData, Value};
use overture_air::masm::{Address, Jump, JumpList, Label, MacroAssembler, RelationalCondition as Rc, ResultCondition as Res, TrustedImm32, TrustedImm64};
use overture_air::reg::{GPRInfo, GPRReg, Reg as AReg, RegisterSet as ASet, FRAME_POINTER_REGISTER, STACK_POINTER_REGISTER};
use overture_air::width::Width;
use overture_b3::stackmap::{StackmapGenerationParams, StackmapGenerator};
use overture_b3::value_rep::{RegisterSet as BSet, ValueRep, ValueRepKind};
use overture_engine::fast_ic::{PC_H2, PC_H2SHAPE, PC_HOLDER, PC_HSHAPE, PC_IDX, PC_KIND, PC_SHAPE, PC_TO};
use overture_engine::layout::Layout;
use overture_engine::value::{EMPTY_BITS, T_OBJ, T_SPECIAL, T_STR, T_SYM, UNDEFINED_BITS};
use std::sync::{Arc, Mutex};

const TEMP: GPRReg = GPRInfo::NON_PRESERVED_NON_ARGUMENT_GPR0;
const HEAP_TAGS: i32 = 3;
const SYM_REL: i32 = (T_SYM - T_STR) as i32;

#[derive(Clone, Copy)]
enum CArg {
    Rep(usize),
    Gpr(GPRReg),
    Imm(i64),
}

fn volatile_set() -> ASet {
    let mut s = ASet::registers_to_save_for_c_call(ASet::all_scalar_registers());
    s.exclude(&ASet::stack_registers());
    s.exclude(&ASet::reserved_hardware_registers());
    s
}

fn caller_saved(mut set: ASet) -> ASet {
    set.filter(&volatile_set());
    set
}

fn mask_ptr(jit: &mut dyn MacroAssembler, r: GPRReg) {
    jit.lshift64_i32_r(TrustedImm32(16), r);
    jit.urshift64_i32_r(TrustedImm32(16), r);
}

fn gpr(rep: ValueRep) -> GPRReg {
    rep.get_reg().to_air().gpr()
}

struct CallFrame {
    saves: Vec<AReg>,
    temp_off: i32,
    save_off: i32,
    area: i32,
    shadow: i32,
}

impl CallFrame {
    fn new(saves: ASet, max_args: usize) -> CallFrame {
        let mut saves = saves;
        saves.add(AReg::from(TEMP), Width::W64);
        let saves = saves.to_vec();
        let shadow = if cfg!(windows) { 32 } else { 0 };
        let nreg = GPRInfo::ARGUMENT_GPRS.len();
        let nstack = max_args.saturating_sub(nreg) as i32;
        let temp_off = shadow + 8 * nstack;
        let save_off = temp_off + 8 * max_args as i32;
        let area = (save_off + 8 * saves.len() as i32 + 15) & !15;
        CallFrame { saves, temp_off, save_off, area, shadow }
    }

    fn slot_of(&self, r: AReg) -> Option<i32> {
        self.saves.iter().position(|s| *s == r).map(|i| self.save_off + 8 * i as i32)
    }

    fn enter(&self, jit: &mut dyn MacroAssembler) {
        jit.sub_ptr_imm(TrustedImm32(self.area), STACK_POINTER_REGISTER);
        for (i, r) in self.saves.iter().enumerate() {
            jit.store_width(Width::W64, *r, Address::new(STACK_POINTER_REGISTER, self.save_off + 8 * i as i32));
        }
    }

    fn leave(&self, jit: &mut dyn MacroAssembler) {
        for (i, r) in self.saves.iter().enumerate() {
            jit.load_width(Width::W64, Address::new(STACK_POINTER_REGISTER, self.save_off + 8 * i as i32), *r);
        }
        jit.add_ptr_imm(TrustedImm32(self.area), STACK_POINTER_REGISTER);
    }

    fn pop(&self, jit: &mut dyn MacroAssembler) {
        jit.add_ptr_imm(TrustedImm32(self.area), STACK_POINTER_REGISTER);
    }

    fn load_gpr(&self, jit: &mut dyn MacroAssembler, r: GPRReg, dest: GPRReg) {
        match self.slot_of(AReg::from(r)) {
            Some(off) => jit.load_ptr(Address::new(STACK_POINTER_REGISTER, off), dest),
            None if r != dest => jit.move_reg(r, dest),
            None => {}
        }
    }

    fn load_arg(&self, jit: &mut dyn MacroAssembler, reps: &[ValueRep], a: CArg, dest: GPRReg) {
        match a {
            CArg::Imm(k) => jit.move_i64_r(TrustedImm64(k), dest),
            CArg::Gpr(r) => self.load_gpr(jit, r, dest),
            CArg::Rep(i) => {
                let rep = reps[i];
                match rep.kind() {
                    ValueRepKind::Register | ValueRepKind::LateRegister => self.load_gpr(jit, gpr(rep), dest),
                    ValueRepKind::Stack => jit.load_ptr(Address::new(FRAME_POINTER_REGISTER, rep.offset_from_fp() as i32), dest),
                    ValueRepKind::Constant => jit.move_i64_r(TrustedImm64(rep.value()), dest),
                    _ => jit.breakpoint(),
                }
            }
        }
    }

    fn call(&self, jit: &mut dyn MacroAssembler, reps: &[ValueRep], args: &[CArg], syms: &Arc<Mutex<Syms>>, sym: u32) {
        let nreg = GPRInfo::ARGUMENT_GPRS.len();
        for (j, a) in args.iter().enumerate() {
            self.load_arg(jit, reps, *a, TEMP);
            jit.store_ptr(TEMP, Address::new(STACK_POINTER_REGISTER, self.temp_off + 8 * j as i32));
        }
        for j in 0..args.len() {
            let src = Address::new(STACK_POINTER_REGISTER, self.temp_off + 8 * j as i32);
            if j < nreg {
                jit.load_ptr(src, GPRInfo::ARGUMENT_GPRS[j]);
            } else {
                jit.load_ptr(src, TEMP);
                jit.store_ptr(TEMP, Address::new(STACK_POINTER_REGISTER, self.shadow + 8 * (j - nreg) as i32));
            }
        }
        if super::backend::symbol_address_into(jit, syms, sym, TEMP) {
            jit.call_reg(TEMP);
        } else {
            jit.breakpoint();
        }
    }
}

struct Regs {
    s0: GPRReg,
    s1: GPRReg,
    s2: GPRReg,
}

fn scratch(params: &StackmapGenerationParams<'_>) -> Regs {
    Regs { s0: params.gp_scratch(0).to_air().gpr(), s1: params.gp_scratch(1).to_air().gpr(), s2: params.gp_scratch(2).to_air().gpr() }
}

fn input_regs(params: &StackmapGenerationParams<'_>, first: usize) -> ASet {
    let mut s = ASet::new();
    for rep in params.reps.iter().skip(first) {
        if rep.is_reg() {
            s.add(rep.get_reg().to_air(), Width::W64);
        }
    }
    s
}

fn late_saves(params: &StackmapGenerationParams<'_>, first: usize, with_scratch: bool) -> ASet {
    let mut s = params.used_registers().to_air();
    s.merge(&input_regs(params, first));
    if with_scratch {
        for r in params.gp_scratch.iter() {
            s.add(r.to_air(), Width::W64);
        }
    }
    caller_saved(s)
}

fn load_shape(jit: &mut dyn MacroAssembler, l: &Layout, o: GPRReg, dest: GPRReg, slow: &mut JumpList) {
    jit.load64_a_r(Address::new(o, l.shape as i32), dest);
    let nz = jit.branch_test64_res_r_r(Res::NonZero, dest, dest);
    slow.append(jit.branch64_rc_a_i32(Rc::NotEqual, Address::new(o, l.dict as i32), TrustedImm32(0)));
    jit.move_i64_r(TrustedImm64(1), dest);
    nz.link(jit);
}

fn slot_from_cache(jit: &mut dyn MacroAssembler, l: &Layout, holder: GPRReg, cache: GPRReg, t: GPRReg) {
    jit.load64_a_r(Address::new(holder, l.vals_ptr as i32), holder);
    jit.load32_a_r(Address::new(cache, PC_IDX), t);
    jit.mul64_i32_r_r(TrustedImm32(l.prop_size as i32), t, t);
    jit.add64_r_r(t, holder);
}

fn guard_object(jit: &mut dyn MacroAssembler, a: GPRReg, r: &Regs, slow: &mut JumpList) {
    jit.load16_a_r(Address::new(a, 6), r.s1);
    slow.append(jit.branch32_rc_r_i32(Rc::NotEqual, r.s1, TrustedImm32(T_OBJ as i32)));
    jit.load64_a_r(Address::new(a, 0), r.s0);
    mask_ptr(jit, r.s0);
}

fn guard_shape(jit: &mut dyn MacroAssembler, l: &Layout, r: &Regs, shape: Option<GPRReg>, cache: Option<GPRReg>, flag: u32, slow: &mut JumpList) {
    load_shape(jit, l, r.s0, r.s1, slow);
    match (shape, cache) {
        (Some(k), _) => slow.append(jit.branch64_rc_r_r(Rc::NotEqual, r.s1, k)),
        (None, Some(c)) => slow.append(jit.branch64_rc_r_a(Rc::NotEqual, r.s1, Address::new(c, PC_SHAPE))),
        (None, None) => slow.append(jit.jump()),
    }
    slow.append(jit.branch_test8_res_a_i32(Res::Zero, Address::new(r.s0, flag as i32), TrustedImm32(0xff)));
}

fn link_successor(labels: &[std::rc::Rc<std::cell::Cell<Label>>], k: usize, j: Jump, jit: &mut dyn MacroAssembler) {
    j.link_to(labels[k].get(), jit);
}

#[derive(Clone, Copy)]
struct GetIc {
    l: Layout,
    idx: u32,
    fb_idx: Option<u32>,
    want_num: bool,
    str_read: bool,
    clone_base: bool,
    a: usize,
    dst: usize,
    cache: usize,
    vm: usize,
    ctx: usize,
    exc: usize,
    shape: Option<usize>,
    cache_hot: bool,
    succ_exc: usize,
    succ_slow: usize,
    succ_poly: Option<usize>,
    sym_get: u32,
    sym_clone: u32,
}

fn gen_get(ic: GetIc, syms: Arc<Mutex<Syms>>) -> StackmapGenerator {
    Arc::new(move |jit: &mut dyn MacroAssembler, params: &mut StackmapGenerationParams<'_>| {
        let l = ic.l;
        let res = gpr(params.get(0));
        let a = gpr(params.get(ic.a));
        let c = ic.cache_hot.then(|| gpr(params.get(ic.cache)));
        let sh = ic.shape.map(|i| gpr(params.get(i)));
        let r = scratch(params);
        let mut slow = JumpList::default();
        let mut hit = JumpList::default();
        let mut done = JumpList::default();
        jit.load16_a_r(Address::new(a, 6), r.s1);
        let j_str = ic.str_read.then(|| jit.branch32_rc_r_i32(Rc::Equal, r.s1, TrustedImm32(T_STR as i32)));
        slow.append(jit.branch32_rc_r_i32(Rc::NotEqual, r.s1, TrustedImm32(T_OBJ as i32)));
        jit.load64_a_r(Address::new(a, 0), r.s0);
        mask_ptr(jit, r.s0);
        guard_shape(jit, &l, &r, sh, c, l.named, &mut slow);
        match ic.fb_idx {
            Some(ix) => {
                jit.load64_a_r(Address::new(r.s0, l.vals_ptr as i32), r.s2);
                let off = ix as i64 * l.prop_size as i64;
                if off != 0 {
                    jit.add64_i32_r(TrustedImm32(off as i32), r.s2);
                }
                hit.append(jit.jump());
            }
            None => {
                let c = c.unwrap();
                jit.load32_a_r(Address::new(c, PC_KIND), r.s1);
                let own = jit.branch32_rc_r_i32(Rc::Equal, r.s1, TrustedImm32(KIND_OWN_READ as i32));
                let mut proto = JumpList::default();
                proto.append(jit.branch32_rc_r_i32(Rc::Equal, r.s1, TrustedImm32(KIND_PROTO_READ as i32)));
                proto.append(jit.branch32_rc_r_i32(Rc::Equal, r.s1, TrustedImm32(KIND_PROTO_DEEP as i32)));
                if ic.want_num {
                    slow.append(jit.jump());
                } else {
                    slow.append(jit.branch32_rc_r_i32(Rc::NotEqual, r.s1, TrustedImm32(KIND_ABSENT as i32)));
                    jit.load64_a_r(Address::new(r.s0, l.proto as i32), r.s1);
                    slow.append(jit.branch64_rc_r_a(Rc::NotEqual, r.s1, Address::new(c, PC_H2)));
                    jit.move_i64_r(TrustedImm64(UNDEFINED_BITS as i64), res);
                    done.append(jit.jump());
                }
                own.link(jit);
                jit.move_reg(r.s0, r.s2);
                slot_from_cache(jit, &l, r.s2, c, r.s1);
                hit.append(jit.jump());
                proto.link(jit);
                jit.load64_a_r(Address::new(r.s0, l.proto as i32), r.s1);
                slow.append(jit.branch64_rc_r_a(Rc::NotEqual, r.s1, Address::new(c, PC_H2)));
                jit.load64_a_r(Address::new(c, PC_HOLDER), r.s2);
                mask_ptr(jit, r.s2);
                slot_from_cache(jit, &l, r.s2, c, r.s1);
                hit.append(jit.jump());
            }
        }
        if let Some(js) = j_str {
            let c = c.unwrap();
            js.link(jit);
            jit.load32_a_r(Address::new(c, PC_KIND), r.s1);
            slow.append(jit.branch32_rc_r_i32(Rc::NotEqual, r.s1, TrustedImm32(KIND_STR_PROTO as i32)));
            jit.load64_a_r(Address::new(c, PC_HOLDER), r.s2);
            mask_ptr(jit, r.s2);
            slot_from_cache(jit, &l, r.s2, c, r.s1);
            hit.append(jit.jump());
        }
        hit.link(jit);
        jit.load16_a_r(Address::new(r.s2, 6), r.s1);
        if ic.want_num {
            slow.append(jit.branch32_rc_r_i32(Rc::AboveOrEqual, r.s1, TrustedImm32(T_SPECIAL as i32)));
        } else {
            jit.move_reg(r.s1, r.s0);
            jit.or64_i32_r(TrustedImm32((T_SYM ^ overture_engine::property::T_ACC) as i32), r.s0);
            slow.append(jit.branch32_rc_r_i32(Rc::Equal, r.s0, TrustedImm32(overture_engine::property::T_ACC as i32)));
            jit.move_i64_r(TrustedImm64(EMPTY_BITS as i64), r.s0);
            slow.append(jit.branch64_rc_r_a(Rc::Equal, r.s0, Address::new(r.s2, 0)));
            jit.add32_i32_r(TrustedImm32(-(T_STR as i32)), r.s1);
            let plain = jit.branch32_rc_r_i32(Rc::AboveOrEqual, r.s1, TrustedImm32(HEAP_TAGS));
            jit.load64_a_r(Address::new(r.s2, 0), r.s0);
            mask_ptr(jit, r.s0);
            jit.add64_i32_a(TrustedImm32(1), Address::new(r.s0, 0));
            plain.link(jit);
        }
        jit.load64_a_r(Address::new(r.s2, 0), res);
        done.link(jit);
        let to_fast = (!params.falls_through_to_successor(0)).then(|| jit.jump());
        let labels = params.successor_labels();
        let reps = params.reps.clone();
        let saves = late_saves(params, 1, false);
        let syms = syms.clone();
        params.add_late_path(move |jit: &mut dyn MacroAssembler, _ctx| {
            if let Some(j) = to_fast {
                link_successor(&labels, 0, j, jit);
            }
            slow.link(jit);
            if let Some(p) = ic.succ_poly {
                let j = jit.jump();
                link_successor(&labels, p, j, jit);
                return;
            }
            let f = CallFrame::new(saves, 6);
            f.enter(jit);
            if ic.clone_base {
                f.call(jit, &reps, &[CArg::Rep(ic.dst), CArg::Rep(ic.a)], &syms, ic.sym_clone);
            }
            let args = [CArg::Rep(ic.vm), CArg::Rep(ic.ctx), CArg::Imm(ic.idx as i64), CArg::Rep(ic.dst), CArg::Rep(ic.exc), CArg::Rep(ic.cache)];
            f.call(jit, &reps, &args, &syms, ic.sym_get);
            let thrown = jit.branch_test32_res_r_r(Res::NonZero, GPRInfo::RETURN_VALUE_GPR, GPRInfo::RETURN_VALUE_GPR);
            f.leave(jit);
            let j = jit.jump();
            link_successor(&labels, ic.succ_slow, j, jit);
            thrown.link(jit);
            f.pop(jit);
            let j = jit.jump();
            link_successor(&labels, ic.succ_exc, j, jit);
        });
    })
}

#[derive(Clone, Copy)]
struct PutIc {
    l: Layout,
    idx: u32,
    fb_idx: Option<u32>,
    stmt: bool,
    add: bool,
    word: Option<usize>,
    clone_base: bool,
    a: usize,
    ab: usize,
    v: usize,
    cache: usize,
    vm: usize,
    ctx: usize,
    exc: usize,
    shape: Option<usize>,
    cache_hot: bool,
    succ_added: Option<usize>,
    succ_exc: usize,
    succ_slow: usize,
    succ_poly: Option<usize>,
    sym_set: u32,
    sym_clone: u32,
    sym_drop: u32,
    sym_barrier: u32,
}

struct PutCtx {
    reps: Vec<ValueRep>,
    saves: ASet,
    syms: Arc<Mutex<Syms>>,
}

fn late_call_back(params: &mut StackmapGenerationParams<'_>, cx: &PutCtx, from: JumpList, back: Label, args: Vec<CArg>, sym: u32) {
    let reps = cx.reps.clone();
    let saves = cx.saves;
    let syms = cx.syms.clone();
    let mut from = from;
    params.add_late_path(move |jit: &mut dyn MacroAssembler, _ctx| {
        from.link(jit);
        let f = CallFrame::new(saves, args.len());
        f.enter(jit);
        f.call(jit, &reps, &args, &syms, sym);
        f.leave(jit);
        jit.jump().link_to(back, jit);
    });
}

fn put_store(jit: &mut dyn MacroAssembler, params: &mut StackmapGenerationParams<'_>, ic: &PutIc, cx: &PutCtx, r: &Regs, adding: bool) {
    let a = gpr(params.get(ic.a));
    if !adding {
        jit.load16_a_r(Address::new(r.s2, 6), r.s1);
        jit.add32_i32_r(TrustedImm32(-(T_STR as i32)), r.s1);
        let keep = jit.branch32_rc_r_i32(Rc::AboveOrEqual, r.s1, TrustedImm32(HEAP_TAGS));
        let mut drop_call = JumpList::default();
        drop_call.append(jit.branch32_rc_r_i32(Rc::Equal, r.s1, TrustedImm32(SYM_REL)));
        jit.load64_a_r(Address::new(r.s2, 0), r.s1);
        mask_ptr(jit, r.s1);
        drop_call.append(jit.branch64_rc_a_i32(Rc::Equal, Address::new(r.s1, 0), TrustedImm32(1)));
        jit.sub64_i32_a(TrustedImm32(1), Address::new(r.s1, 0));
        keep.link(jit);
        let after_drop = jit.label();
        late_call_back(params, cx, drop_call, after_drop, vec![CArg::Gpr(r.s2)], ic.sym_drop);
    }
    match ic.word {
        Some(w) => {
            let w = gpr(params.get(w));
            jit.store_ptr(w, Address::new(r.s2, 0));
        }
        None => {
            let v = gpr(params.get(ic.v));
            let mut bar = JumpList::default();
            bar.append(jit.branch_test8_res_a_i32(Res::NonZero, Address::new(r.s0, -12), TrustedImm32((overture_engine::gc::handle::F_OLD | overture_engine::gc::handle::F_REMEMBERED) as i32)));
            let after_bar = jit.label();
            late_call_back(params, cx, bar, after_bar, vec![CArg::Gpr(r.s0)], ic.sym_barrier);
            jit.load64_a_r(Address::new(v, 0), r.s1);
            jit.store_ptr(r.s1, Address::new(r.s2, 0));
            jit.move_i64_r(TrustedImm64(UNDEFINED_BITS as i64), r.s1);
            jit.store_ptr(r.s1, Address::new(v, 0));
        }
    }
    if adding {
        jit.add64_i32_a(TrustedImm32(1), Address::new(r.s0, ic.l.vals_len as i32));
        let c = gpr(params.get(ic.cache));
        jit.load64_a_r(Address::new(c, PC_TO), r.s1);
        jit.store_ptr(r.s1, Address::new(r.s0, ic.l.shape as i32));
    }
    if ic.stmt {
        jit.move_i64_r(TrustedImm64(UNDEFINED_BITS as i64), r.s1);
        jit.store_ptr(r.s1, Address::new(a, 0));
    } else {
        jit.load16_a_r(Address::new(r.s2, 6), r.s1);
        jit.add32_i32_r(TrustedImm32(-(T_STR as i32)), r.s1);
        let plain = jit.branch32_rc_r_i32(Rc::AboveOrEqual, r.s1, TrustedImm32(HEAP_TAGS));
        let mut sym = JumpList::default();
        sym.append(jit.branch32_rc_r_i32(Rc::Equal, r.s1, TrustedImm32(SYM_REL)));
        jit.load64_a_r(Address::new(r.s2, 0), r.s1);
        mask_ptr(jit, r.s1);
        jit.add64_i32_a(TrustedImm32(1), Address::new(r.s1, 0));
        plain.link(jit);
        jit.load64_a_r(Address::new(r.s2, 0), r.s1);
        jit.store_ptr(r.s1, Address::new(a, 0));
        let after_clone = jit.label();
        late_call_back(params, cx, sym, after_clone, vec![CArg::Rep(ic.a), CArg::Gpr(r.s2)], ic.sym_clone);
    }
}

fn gen_put(ic: PutIc, syms: Arc<Mutex<Syms>>) -> StackmapGenerator {
    Arc::new(move |jit: &mut dyn MacroAssembler, params: &mut StackmapGenerationParams<'_>| {
        let l = ic.l;
        let ab = gpr(params.get(ic.ab));
        let c = ic.cache_hot.then(|| gpr(params.get(ic.cache)));
        let sh = ic.shape.map(|i| gpr(params.get(i)));
        let r = scratch(params);
        let labels = params.successor_labels();
        let cx = PutCtx { reps: params.reps.clone(), saves: late_saves(params, 0, true), syms: syms.clone() };
        let mut slow = JumpList::default();
        let mut to_succ: Vec<(usize, Jump)> = Vec::new();
        guard_object(jit, ab, &r, &mut slow);
        guard_shape(jit, &l, &r, sh, c, l.plain, &mut slow);
        let add_entry = match ic.fb_idx {
            Some(ix) => {
                jit.load64_a_r(Address::new(r.s0, l.vals_ptr as i32), r.s2);
                let off = ix as i64 * l.prop_size as i64;
                if off != 0 {
                    jit.add64_i32_r(TrustedImm32(off as i32), r.s2);
                }
                None
            }
            None => {
                let c = c.unwrap();
                jit.load32_a_r(Address::new(c, PC_KIND), r.s1);
                let other = jit.branch32_rc_r_i32(Rc::NotEqual, r.s1, TrustedImm32(KIND_OWN_WRITE as i32));
                jit.move_reg(r.s0, r.s2);
                slot_from_cache(jit, &l, r.s2, c, r.s1);
                Some(other)
            }
        };
        put_store(jit, params, &ic, &cx, &r, false);
        if !params.falls_through_to_successor(0) {
            to_succ.push((0, jit.jump()));
        }
        if let Some(other) = add_entry {
            other.link(jit);
            match (ic.add, ic.succ_added) {
                (true, Some(added)) => {
                    let c = c.unwrap();
                    slow.append(jit.branch32_rc_r_i32(Rc::NotEqual, r.s1, TrustedImm32(KIND_ADD_CHECKED as i32)));
                    slow.append(jit.branch_test8_res_a_i32(Res::Zero, Address::new(r.s0, l.extensible as i32), TrustedImm32(0xff)));
                    slow.append(jit.branch64_rc_a_i32(Rc::NotEqual, Address::new(r.s0, l.dict as i32), TrustedImm32(0)));
                    jit.load64_a_r(Address::new(r.s0, l.proto as i32), r.s1);
                    slow.append(jit.branch64_rc_r_a(Rc::NotEqual, r.s1, Address::new(c, PC_HOLDER)));
                    jit.move_reg(r.s1, r.s2);
                    mask_ptr(jit, r.s2);
                    jit.load64_a_r(Address::new(r.s2, l.shape as i32), r.s1);
                    slow.append(jit.branch64_rc_r_a(Rc::NotEqual, r.s1, Address::new(c, PC_HSHAPE)));
                    jit.load64_a_r(Address::new(r.s2, l.proto as i32), r.s1);
                    slow.append(jit.branch64_rc_r_a(Rc::NotEqual, r.s1, Address::new(c, PC_H2)));
                    let single = jit.branch_test64_res_r_r(Res::Zero, r.s1, r.s1);
                    mask_ptr(jit, r.s1);
                    jit.load64_a_r(Address::new(r.s1, l.shape as i32), r.s1);
                    slow.append(jit.branch64_rc_r_a(Rc::NotEqual, r.s1, Address::new(c, PC_H2SHAPE)));
                    single.link(jit);
                    jit.load64_a_r(Address::new(r.s0, l.vals_len as i32), r.s1);
                    slow.append(jit.branch64_rc_r_a(Rc::AboveOrEqual, r.s1, Address::new(r.s0, l.vals_cap as i32)));
                    jit.mul64_i32_r_r(TrustedImm32(l.prop_size as i32), r.s1, r.s2);
                    jit.add64_a_r(Address::new(r.s0, l.vals_ptr as i32), r.s2);
                    put_store(jit, params, &ic, &cx, &r, true);
                    to_succ.push((added, jit.jump()));
                }
                _ => slow.append(jit.jump()),
            }
        }
        let reps = cx.reps.clone();
        let saves = late_saves(params, 0, false);
        let syms = syms.clone();
        params.add_late_path(move |jit: &mut dyn MacroAssembler, _ctx| {
            for (k, j) in to_succ {
                link_successor(&labels, k, j, jit);
            }
            slow.link(jit);
            if let Some(p) = ic.succ_poly {
                let j = jit.jump();
                link_successor(&labels, p, j, jit);
                return;
            }
            let f = CallFrame::new(saves, 6);
            f.enter(jit);
            if let Some(w) = ic.word {
                let t = GPRInfo::ARGUMENT_GPRS[0];
                f.load_arg(jit, &reps, CArg::Rep(ic.v), t);
                f.load_arg(jit, &reps, CArg::Rep(w), TEMP);
                jit.store_ptr(TEMP, Address::new(t, 0));
            }
            if ic.clone_base {
                f.call(jit, &reps, &[CArg::Rep(ic.a), CArg::Rep(ic.ab)], &syms, ic.sym_clone);
            }
            let args = [CArg::Rep(ic.vm), CArg::Rep(ic.ctx), CArg::Imm(ic.idx as i64), CArg::Rep(ic.a), CArg::Rep(ic.exc), CArg::Rep(ic.cache)];
            f.call(jit, &reps, &args, &syms, ic.sym_set);
            let thrown = jit.branch_test32_res_r_r(Res::NonZero, GPRInfo::RETURN_VALUE_GPR, GPRInfo::RETURN_VALUE_GPR);
            f.leave(jit);
            let j = jit.jump();
            link_successor(&labels, ic.succ_slow, j, jit);
            thrown.link(jit);
            f.pop(jit);
            let j = jit.jump();
            link_successor(&labels, ic.succ_exc, j, jit);
        });
    })
}

impl<'a, 'b> Emitter<'a, 'b> {
    pub(super) fn ic_pp_on(&self) -> bool {
        cfg!(target_arch = "x86_64") && overture_base::options().b3_ic_patchpoints && !self.compact && self.layout.is_some()
    }

    fn hsym(&self, name: &'static str) -> u32 {
        self.b.func_sym(self.hrefs[name])
    }

    fn exc_edge(&mut self) -> ir::Block {
        self.cold_on();
        let e = self.blk();
        self.cold_off();
        e
    }

    pub(super) fn pp_getprop(&mut self, idx: u32, i: usize, dst: Value, a: Value, borrowed: Option<Value>, cache: Value, l: &Layout, fb: Option<(u64, u32)>, want_num: bool, str_ok: bool, poly_ok: bool, join: ir::Block) {
        let poly = self.poly_on() && poly_ok;
        let str_read = !want_num && str_ok && borrowed.is_some();
        let cache_hot = fb.is_none() || str_read;
        let shape_v = fb.map(|(k, _)| self.shape_val(k));
        let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
        use ValueRepKind::{ColdAny, SomeRegister};
        let mut ins = vec![(a, SomeRegister), (dst, ColdAny), (cache, if cache_hot { SomeRegister } else { ColdAny }), (vm, ColdAny), (ctx, ColdAny), (exc, ColdAny)];
        if let Some(s) = shape_v {
            ins.push((s, SomeRegister));
        }
        let fast = self.blk();
        let mut succs = vec![fast];
        let mut clobbers = Vec::new();
        let (mut succ_exc, mut succ_slow, mut succ_poly) = (0, 0, None);
        let (mut excb, mut slowb, mut polyb) = (None, None, None);
        if poly {
            let p = self.blk();
            succ_poly = Some(succs.len());
            succs.push(p);
            polyb = Some(p);
        } else {
            let e = self.exc_edge();
            succ_exc = succs.len();
            clobbers.push((succ_exc, BSet::from_air(&volatile_set())));
            succs.push(e);
            excb = Some(e);
            self.cold_on();
            let s = self.blk();
            self.cold_off();
            succ_slow = succs.len();
            succs.push(s);
            slowb = Some(s);
        }
        let ic = GetIc {
            l: *l,
            idx,
            fb_idx: fb.map(|f| f.1),
            want_num,
            str_read,
            clone_base: borrowed.is_some(),
            a: 1,
            dst: 2,
            cache: 3,
            vm: 4,
            ctx: 5,
            exc: 6,
            shape: shape_v.map(|_| 7),
            cache_hot,
            succ_exc,
            succ_slow,
            succ_poly,
            sym_get: self.hsym("ov_f_getprop_ic"),
            sym_clone: self.hsym("ov_f_clone"),
        };
        let gen = gen_get(ic, self.b.syms_handle());
        let r = self.b.ic_patchpoint(true, &ins, 3, &succs, &clobbers, gen).unwrap();
        self.b.switch_to_block(fast);
        if want_num {
            let x = self.num_of_word(r);
            self.b.ins().jump(join, &[x.into()]);
        } else {
            self.b.ins().store(TRUSTED, r, dst, 0);
            self.b.ins().jump(join, &[]);
        }
        if let Some(p) = polyb {
            self.emit_getprop_slow(idx, dst, a, borrowed, cache, p, join, want_num, true);
        } else {
            let unwind = self.unwind;
            self.b.switch_to_block(excb.unwrap());
            self.b.ins().jump(unwind, &[]);
            self.b.switch_to_block(slowb.unwrap());
            self.cold_on();
            self.pre_call();
            if want_num {
                let t = self.tag_eq(dst, 3);
                let numb = self.blk();
                let bailb = self.blk();
                self.br(t, numb, bailb);
                self.b.switch_to_block(bailb);
                let resume = self.cur_pc + 1;
                self.emit_bail(resume);
                self.b.switch_to_block(numb);
                let x = self.unbox_num(dst);
                self.b.ins().jump(join, &[x.into()]);
            } else {
                self.b.ins().jump(join, &[]);
            }
            self.cold_off();
            self.b.switch_to_block(join);
        }
        if want_num {
            self.stack[i] = Opd::Num(self.b.block_params(join)[0]);
        }
    }

    pub(super) fn pp_setprop(&mut self, idx: u32, n: usize, stmt: bool, borrowed: Option<Value>, a: Value, ab: Value, v: Value, cache: Value, l: &Layout, fb: Option<(u64, u32)>, add_ok: bool, poly_ok: bool, join: ir::Block) {
        let poly = self.poly_on() && poly_ok;
        let word = match self.stack[n - 1] {
            Opd::Num(x) => Some(self.b.ins().bitcast(types::I64, MemFlagsData::new(), x)),
            Opd::Bool(x) => {
                let w = self.b.ins().uextend(types::I64, x);
                Some(self.b.ins().bor_imm(w, (overture_engine::value::T_BOOL << overture_engine::value::TAG_SHIFT) as i64))
            }
            _ => None,
        };
        let add = fb.is_none() && add_ok;
        let cache_hot = fb.is_none();
        let shape_v = fb.map(|(k, _)| self.shape_val(k));
        let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
        use ValueRepKind::{ColdAny, SomeRegister};
        let mut ins = vec![
            (a, SomeRegister),
            (ab, SomeRegister),
            (v, if word.is_some() { ColdAny } else { SomeRegister }),
            (cache, if cache_hot { SomeRegister } else { ColdAny }),
            (vm, ColdAny),
            (ctx, ColdAny),
            (exc, ColdAny),
        ];
        let word_ix = word.map(|w| {
            ins.push((w, SomeRegister));
            ins.len() - 1
        });
        let shape_ix = shape_v.map(|s| {
            ins.push((s, SomeRegister));
            ins.len() - 1
        });
        let fast = self.blk();
        let mut succs = vec![fast];
        let mut clobbers = Vec::new();
        let added = add.then(|| {
            let b = self.blk();
            succs.push(b);
            (succs.len() - 1, b)
        });
        let (mut succ_exc, mut succ_slow, mut succ_poly) = (0, 0, None);
        let (mut excb, mut slowb, mut polyb) = (None, None, None);
        if poly {
            let p = self.blk();
            succ_poly = Some(succs.len());
            succs.push(p);
            polyb = Some(p);
        } else {
            let e = self.exc_edge();
            succ_exc = succs.len();
            clobbers.push((succ_exc, BSet::from_air(&volatile_set())));
            succs.push(e);
            excb = Some(e);
            self.cold_on();
            let s = self.blk();
            self.cold_off();
            succ_slow = succs.len();
            succs.push(s);
            slowb = Some(s);
        }
        let ic = PutIc {
            l: *l,
            idx,
            fb_idx: fb.map(|f| f.1),
            stmt,
            add,
            word: word_ix,
            clone_base: borrowed.is_some(),
            a: 0,
            ab: 1,
            v: 2,
            cache: 3,
            vm: 4,
            ctx: 5,
            exc: 6,
            shape: shape_ix,
            cache_hot,
            succ_added: added.map(|x| x.0),
            succ_exc,
            succ_slow,
            succ_poly,
            sym_set: self.hsym("ov_f_setprop_ic"),
            sym_clone: self.hsym("ov_f_clone"),
            sym_drop: self.hsym("ov_f_drop"),
            sym_barrier: self.hsym("ov_f_barrier"),
        };
        let gen = gen_put(ic, self.b.syms_handle());
        self.b.ic_patchpoint(false, &ins, 3, &succs, &clobbers, gen);
        self.b.switch_to_block(fast);
        self.b.ins().jump(join, &[]);
        if let Some((_, b)) = added {
            self.b.switch_to_block(b);
            self.kill_memos();
            self.b.ins().jump(join, &[]);
        }
        if let Some(p) = polyb {
            self.emit_setprop_slow(idx, n, stmt, borrowed, a, ab, cache, p, join, true);
            return;
        }
        let unwind = self.unwind;
        self.b.switch_to_block(excb.unwrap());
        self.b.ins().jump(unwind, &[]);
        self.b.switch_to_block(slowb.unwrap());
        self.cold_on();
        self.pre_call();
        if stmt {
            self.drop_at(a);
            self.store_tag(a, 0);
        }
        self.b.ins().jump(join, &[]);
        self.cold_off();
        self.b.switch_to_block(join);
    }
}
