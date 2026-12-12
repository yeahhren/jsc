use crate::r6emit::backend::{Session, Target};
use crate::r6emit::cl::frontend::{FunctionBuilder, Switch, Variable};
use crate::r6emit::cl::ir::condcodes::IntCC;
use crate::r6emit::cl::ir::{types, AbiParam, Block, InstBuilder, MemFlagsData, Signature, Value};
use crate::r6emit::cl::isa::{CallConv, TargetFrontendConfig};
use crate::r6emit::define::{compile_jit, Built};
use anyhow::Result;
use overture_engine::regexp::program::{Inst, Program, UnitSet};
use overture_engine::regexp::{ClassTable, JitFn, UNSET};

const CAP_TAG: i64 = 1 << 40;
const REG_TAG: i64 = 1 << 41;
const OVERFLOW: i64 = 2;

fn unit_safe(p: &Program, inst: &Inst) -> bool {
    match inst {
        Inst::Unit { back: false, .. } | Inst::Unit2 { back: false, .. } => true,
        Inst::Any { back: false, .. } => !p.unicode,
        Inst::Class { id, negate, back: false } => {
            !p.unicode || (!negate && p.sets[*id].hi.iter().all(|&(a, b)| b < 0xD800 || (a > 0xDFFF && b <= 0xFFFF)))
        }
        _ => false,
    }
}

fn supported(p: &Program) -> bool {
    let mut atom = false;
    for (pc, inst) in p.insts.iter().enumerate() {
        if atom {
            atom = false;
            continue;
        }
        let ok = match inst {
            Inst::Unit { .. } | Inst::Unit2 { .. } | Inst::Any { .. } | Inst::Class { .. } => unit_safe(p, inst),
            Inst::Repeat { .. } => {
                atom = true;
                unit_safe(p, &p.insts[pc + 1])
            }
            Inst::Split { .. }
            | Inst::Jmp(_)
            | Inst::Save(_)
            | Inst::Bol { .. }
            | Inst::Eol { .. }
            | Inst::WordBoundary { .. }
            | Inst::ResetCaps { .. }
            | Inst::SetCounter { .. }
            | Inst::SetPos { .. }
            | Inst::Loop { .. }
            | Inst::LoopEnd { .. }
            | Inst::Match => true,
            _ => false,
        };
        if !ok {
            return false;
        }
    }
    p.insts.len() < 4000
}

pub fn compile(p: &Program, wide: bool) -> Option<JitFn> {
    if !supported(p) {
        return None;
    }
    match overture_base::crash::guarded(std::panic::AssertUnwindSafe(|| build(p, wide))) {
        Ok(Ok(f)) => Some(f),
        _ => None,
    }
}

fn build(p: &Program, wide: bool) -> Result<JitFn> {
    let mut sig = Signature::new(CallConv::host());
    for _ in 0..8 {
        sig.params.push(AbiParam::new(types::I64));
    }
    sig.returns.push(AbiParam::new(types::I64));
    let mut s = Session::new(Target::Jit);
    {
        let b = FunctionBuilder::new(&mut s.proc, sig, s.syms.clone());
        Gen::run(b, p, TargetFrontendConfig::host(), wide);
    }
    let code = compile_jit(Built { session: s, ok: true })?;
    Ok(unsafe { std::mem::transmute::<usize, JitFn>(code.start) })
}

struct Gen<'a, 'p> {
    b: FunctionBuilder<'a>,
    p: &'p Program,
    blocks: Vec<Option<Block>>,
    pos: Variable,
    start: Variable,
    last: Value,
    sp: Variable,
    ra: Variable,
    rb: Variable,
    input: Value,
    wide: bool,
    len: Value,
    caps: Value,
    regs: Value,
    stack: Value,
    cap: Value,
    fail: Block,
    overflow: Block,
    resumes: Vec<Block>,
}

impl<'a, 'p> Gen<'a, 'p> {
    fn run(mut b: FunctionBuilder<'a>, p: &'p Program, frontend: TargetFrontendConfig, wide: bool) {
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let params = b.block_params(entry).to_vec();
        let pos = b.declare_var(types::I64);
        let start = b.declare_var(types::I64);
        let sp = b.declare_var(types::I64);
        let ra = b.declare_var(types::I64);
        let rb = b.declare_var(types::I64);
        b.def_var(pos, params[2]);
        b.def_var(start, params[2]);
        let zero = b.ins().iconst(types::I64, 0);
        b.def_var(sp, zero);
        b.def_var(ra, zero);
        b.def_var(rb, zero);
        let fail = b.create_block();
        let overflow = b.create_block();
        let mut blocks = vec![None; p.insts.len()];
        let mut atom = false;
        for (pc, inst) in p.insts.iter().enumerate() {
            if atom {
                atom = false;
                continue;
            }
            blocks[pc] = Some(b.create_block());
            if matches!(inst, Inst::Repeat { .. }) {
                atom = true;
            }
        }
        let mut g = Gen {
            b,
            p,
            blocks,
            pos,
            start,
            last: params[7],
            sp,
            ra,
            rb,
            input: params[0],
            wide,
            len: params[1],
            caps: params[3],
            regs: params[4],
            stack: params[5],
            cap: params[6],
            fail,
            overflow,
            resumes: Vec::new(),
        };
        let first = g.block(0);
        g.b.ins().jump(first, &[]);
        for pc in 0..p.insts.len() {
            if let Some(bl) = g.blocks[pc] {
                g.b.switch_to_block(bl);
                g.inst(pc);
            }
        }
        g.b.switch_to_block(overflow);
        let v = g.b.ins().iconst(types::I64, OVERFLOW);
        g.b.ins().return_(&[v]);
        g.emit_fail();
        g.b.seal_all_blocks();
        g.b.finalize(frontend);
    }

    fn block(&self, pc: usize) -> Block {
        self.blocks[pc].expect("instruction block")
    }

    fn mem() -> MemFlagsData {
        MemFlagsData::trusted()
    }

    fn load_unit(&mut self, at: Value) -> Value {
        if !self.wide {
            let addr = self.b.ins().iadd(self.input, at);
            return self.b.ins().uload8(types::I64, Self::mem(), addr, 0);
        }
        let off = self.b.ins().ishl_imm_s(at, 1);
        let addr = self.b.ins().iadd(self.input, off);
        self.b.ins().uload16(types::I64, Self::mem(), addr, 0)
    }

    fn slot_addr(&mut self, base: Value, slot: usize) -> (Value, i32) {
        (base, (slot * 8) as i32)
    }

    fn load_slot(&mut self, base: Value, slot: usize) -> Value {
        let (a, o) = self.slot_addr(base, slot);
        self.b.ins().load(types::I64, Self::mem(), a, o)
    }

    fn store_slot(&mut self, base: Value, slot: usize, v: Value) {
        let (a, o) = self.slot_addr(base, slot);
        self.b.ins().store(Self::mem(), v, a, o);
    }

    fn push(&mut self, tag: Value, a: Value, b: Value) {
        let sp = self.b.use_var(self.sp);
        let next = self.b.ins().iadd_imm_s(sp, 3);
        let room = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, next, self.cap);
        let go = self.b.create_block();
        self.b.ins().brif(room, go, &[], self.overflow, &[]);
        self.b.switch_to_block(go);
        let off = self.b.ins().ishl_imm_s(sp, 3);
        let addr = self.b.ins().iadd(self.stack, off);
        self.b.ins().store(Self::mem(), tag, addr, 0);
        self.b.ins().store(Self::mem(), a, addr, 8);
        self.b.ins().store(Self::mem(), b, addr, 16);
        self.b.def_var(self.sp, next);
    }

    fn new_resume(&mut self) -> (usize, Block) {
        let bl = self.b.create_block();
        self.resumes.push(bl);
        (self.resumes.len() - 1, bl)
    }

    fn push_branch(&mut self, id: usize, a: Value, b: Value) {
        let tag = self.b.ins().iconst(types::I64, id as i64);
        self.push(tag, a, b);
    }

    fn cond_fail(&mut self, ok: Value) {
        let cont = self.b.create_block();
        self.b.ins().brif(ok, cont, &[], self.fail, &[]);
        self.b.switch_to_block(cont);
    }

    fn goto(&mut self, pc: usize) {
        let bl = self.block(pc);
        self.b.ins().jump(bl, &[]);
    }

    fn is_lt(&mut self, c: Value) -> Value {
        let a = self.b.ins().icmp_imm_s(IntCC::Equal, c, 0x0A);
        let d = self.b.ins().icmp_imm_s(IntCC::Equal, c, 0x0D);
        let masked = self.b.ins().band_imm_s(c, !1i64);
        let ls = self.b.ins().icmp_imm_s(IntCC::Equal, masked, 0x2028);
        let x = self.b.ins().bor(a, d);
        self.b.ins().bor(x, ls)
    }

    fn bitmap_test(&mut self, lo: &[u64; 4], hi: &[(u32, u32)], c: Value) -> Value {
        let lo_ptr = self.b.ins().iconst(types::I64, lo.as_ptr() as i64);
        let small = self.b.ins().icmp_imm_s(IntCC::UnsignedLessThan, c, 256);
        let low8 = self.b.ins().band_imm_s(c, 0xFF);
        let idx = self.b.ins().ushr_imm_s(low8, 6);
        let off = self.b.ins().ishl_imm_s(idx, 3);
        let addr = self.b.ins().iadd(lo_ptr, off);
        let word = self.b.ins().load(types::I64, Self::mem(), addr, 0);
        let sh = self.b.ins().band_imm_s(c, 63);
        let shifted = self.b.ins().ushr(word, sh);
        let bit = self.b.ins().band_imm_s(shifted, 1);
        let lo_hit = self.b.ins().icmp_imm_s(IntCC::NotEqual, bit, 0);
        let mut hi_hit = self.b.ins().iconst(types::I8, 0);
        for &(a, z) in hi {
            let rel = self.b.ins().iadd_imm_s(c, -(a as i64));
            let inr = self.b.ins().icmp_imm_s(IntCC::UnsignedLessThanOrEqual, rel, (z - a) as i64);
            hi_hit = self.b.ins().bor(hi_hit, inr);
        }
        self.b.ins().select(small, lo_hit, hi_hit)
    }

    fn class_test(&mut self, t: &ClassTable, c: Value) -> Option<Value> {
        if t.hi.len() > 12 {
            return None;
        }
        Some(self.bitmap_test(&t.lo, &t.hi, c))
    }

    fn atom_test(&mut self, inst: &Inst, c: Value) -> Value {
        match inst {
            Inst::Unit { u, .. } => self.b.ins().icmp_imm_s(IntCC::Equal, c, *u as i64),
            Inst::Unit2 { a, b, .. } => {
                let x = self.b.ins().icmp_imm_s(IntCC::Equal, c, *a as i64);
                let y = self.b.ins().icmp_imm_s(IntCC::Equal, c, *b as i64);
                self.b.ins().bor(x, y)
            }
            Inst::Any { dot_all: true, .. } => self.b.ins().iconst(types::I8, 1),
            Inst::Any { dot_all: false, .. } => {
                let lt = self.is_lt(c);
                self.b.ins().bxor_imm_s(lt, 1)
            }
            Inst::Class { id, negate, .. } => {
                let t = &self.p.sets[*id];
                let hit = match self.class_test(t, c) {
                    Some(h) => h,
                    None => self.class_call(t, c),
                };
                if *negate {
                    self.b.ins().bxor_imm_s(hit, 1)
                } else {
                    hit
                }
            }
            _ => unreachable!(),
        }
    }

    fn class_call(&mut self, t: &ClassTable, c: Value) -> Value {
        let cc = self.b.func.signature.call_conv;
        let mut sig = Signature::new(cc);
        sig.params.push(AbiParam::new(types::I64));
        sig.params.push(AbiParam::new(types::I64));
        sig.returns.push(AbiParam::new(types::I8));
        let sref = self.b.import_signature(sig);
        let f = self.b.ins().iconst(types::I64, class_contains as *const () as i64);
        let tp = self.b.ins().iconst(types::I64, t as *const ClassTable as i64);
        let call = self.b.ins().call_indirect(sref, f, &[tp, c]);
        self.b.inst_results(call)[0]
    }

    fn unitset_test(&mut self, s: &UnitSet, c: Value) -> Option<Value> {
        if s.hi.len() > 12 {
            return None;
        }
        let hi: Vec<(u32, u32)> = s.hi.iter().map(|&(a, b)| (a as u32, b as u32)).collect();
        Some(self.bitmap_test(&s.lo, &hi, c))
    }

    fn is_word(&mut self, c: Value, ic: bool) -> Value {
        let mut hit = self.bitmap_test(&WORD, &[], c);
        if ic {
            let a = self.b.ins().icmp_imm_s(IntCC::Equal, c, 0x17F);
            let k = self.b.ins().icmp_imm_s(IntCC::Equal, c, 0x212A);
            let x = self.b.ins().bor(a, k);
            hit = self.b.ins().bor(hit, x);
        }
        hit
    }

    fn inst(&mut self, pc: usize) {
        let p = self.p;
        match &p.insts[pc] {
            inst @ (Inst::Unit { .. } | Inst::Unit2 { .. } | Inst::Any { .. } | Inst::Class { .. }) => {
                let pos = self.b.use_var(self.pos);
                let inb = self.b.ins().icmp(IntCC::UnsignedLessThan, pos, self.len);
                self.cond_fail(inb);
                let c = self.load_unit(pos);
                let hit = self.atom_test(inst, c);
                self.cond_fail(hit);
                let next = self.b.ins().iadd_imm_s(pos, 1);
                self.b.def_var(self.pos, next);
                self.goto(pc + 1);
            }
            Inst::Repeat { min, max, possessive, cont } => self.repeat(pc, *min, *max, *possessive, *cont),
            Inst::Split { first, second } => {
                let (id, rb) = self.new_resume();
                let pos = self.b.use_var(self.pos);
                let z = self.b.ins().iconst(types::I64, 0);
                self.push_branch(id, pos, z);
                self.goto(*first);
                self.b.switch_to_block(rb);
                let a = self.b.use_var(self.ra);
                self.b.def_var(self.pos, a);
                self.goto(*second);
            }
            Inst::Jmp(t) => self.goto(*t),
            Inst::Save(slot) => {
                let pos = self.b.use_var(self.pos);
                let old = self.load_slot(self.caps, *slot);
                let tag = self.b.ins().iconst(types::I64, CAP_TAG + *slot as i64);
                let z = self.b.ins().iconst(types::I64, 0);
                self.push(tag, old, z);
                self.store_slot(self.caps, *slot, pos);
                self.goto(pc + 1);
            }
            Inst::Bol { multiline } => {
                let pos = self.b.use_var(self.pos);
                let at0 = self.b.ins().icmp_imm_s(IntCC::Equal, pos, 0);
                if *multiline {
                    let ok = self.b.create_block();
                    let check = self.b.create_block();
                    self.b.ins().brif(at0, ok, &[], check, &[]);
                    self.b.switch_to_block(check);
                    let prev = self.b.ins().iadd_imm_s(pos, -1);
                    let c = self.load_unit(prev);
                    let lt = self.is_lt(c);
                    self.b.ins().brif(lt, ok, &[], self.fail, &[]);
                    self.b.switch_to_block(ok);
                } else {
                    self.cond_fail(at0);
                }
                self.goto(pc + 1);
            }
            Inst::Eol { multiline } => {
                let pos = self.b.use_var(self.pos);
                let at_end = self.b.ins().icmp(IntCC::Equal, pos, self.len);
                if *multiline {
                    let ok = self.b.create_block();
                    let check = self.b.create_block();
                    self.b.ins().brif(at_end, ok, &[], check, &[]);
                    self.b.switch_to_block(check);
                    let c = self.load_unit(pos);
                    let lt = self.is_lt(c);
                    self.b.ins().brif(lt, ok, &[], self.fail, &[]);
                    self.b.switch_to_block(ok);
                } else {
                    self.cond_fail(at_end);
                }
                self.goto(pc + 1);
            }
            Inst::WordBoundary { negate, ic } => {
                let pos = self.b.use_var(self.pos);
                let before = self.b.create_block();
                let after = self.b.create_block();
                self.b.append_block_param(after, types::I8);
                let done = self.b.create_block();
                self.b.append_block_param(done, types::I8);
                self.b.append_block_param(done, types::I8);
                let has_prev = self.b.ins().icmp_imm_s(IntCC::NotEqual, pos, 0);
                let f8 = self.b.ins().iconst(types::I8, 0);
                self.b.ins().brif(has_prev, before, &[], after, &[f8.into()]);
                self.b.switch_to_block(before);
                let prev = self.b.ins().iadd_imm_s(pos, -1);
                let c = self.load_unit(prev);
                let w = self.is_word(c, *ic);
                self.b.ins().jump(after, &[w.into()]);
                self.b.switch_to_block(after);
                let a = self.b.block_params(after)[0];
                let has_next = self.b.ins().icmp(IntCC::UnsignedLessThan, pos, self.len);
                let read = self.b.create_block();
                let f8b = self.b.ins().iconst(types::I8, 0);
                self.b.ins().brif(has_next, read, &[], done, &[a.into(), f8b.into()]);
                self.b.switch_to_block(read);
                let c = self.load_unit(pos);
                let w = self.is_word(c, *ic);
                self.b.ins().jump(done, &[a.into(), w.into()]);
                self.b.switch_to_block(done);
                let x = self.b.block_params(done)[0];
                let y = self.b.block_params(done)[1];
                let diff = self.b.ins().bxor(x, y);
                let ok = if *negate { self.b.ins().bxor_imm_s(diff, 1) } else { diff };
                self.cond_fail(ok);
                self.goto(pc + 1);
            }
            Inst::ResetCaps { from, to } => {
                for g in *from..*to {
                    for slot in [2 * g, 2 * g + 1] {
                        let old = self.load_slot(self.caps, slot);
                        let set = self.b.ins().icmp_imm_s(IntCC::NotEqual, old, UNSET as i64);
                        let doit = self.b.create_block();
                        let next = self.b.create_block();
                        self.b.ins().brif(set, doit, &[], next, &[]);
                        self.b.switch_to_block(doit);
                        let tag = self.b.ins().iconst(types::I64, CAP_TAG + slot as i64);
                        let z = self.b.ins().iconst(types::I64, 0);
                        self.push(tag, old, z);
                        let u = self.b.ins().iconst(types::I64, UNSET as i64);
                        self.store_slot(self.caps, slot, u);
                        self.b.ins().jump(next, &[]);
                        self.b.switch_to_block(next);
                    }
                }
                self.goto(pc + 1);
            }
            Inst::SetCounter { reg } | Inst::SetPos { reg } => {
                let v = if matches!(p.insts[pc], Inst::SetCounter { .. }) {
                    self.b.ins().iconst(types::I64, 0)
                } else {
                    self.b.use_var(self.pos)
                };
                let old = self.load_slot(self.regs, *reg);
                let tag = self.b.ins().iconst(types::I64, REG_TAG + *reg as i64);
                let z = self.b.ins().iconst(types::I64, 0);
                self.push(tag, old, z);
                self.store_slot(self.regs, *reg, v);
                self.goto(pc + 1);
            }
            Inst::Loop { counter, min, max, greedy, exit } => {
                let n = self.load_slot(self.regs, *counter);
                let below = self.b.ins().icmp_imm_s(IntCC::UnsignedLessThan, n, (*min).min(i64::MAX as u64) as i64);
                let body = self.block(pc + 1);
                let rest = self.b.create_block();
                self.b.ins().brif(below, body, &[], rest, &[]);
                self.b.switch_to_block(rest);
                if let Some(m) = max {
                    let at_max = self.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, n, (*m).min(i64::MAX as u64) as i64);
                    self.cond_not(at_max, *exit);
                }
                let (id, rb) = self.new_resume();
                let pos = self.b.use_var(self.pos);
                let z = self.b.ins().iconst(types::I64, 0);
                self.push_branch(id, pos, z);
                let (now, later) = if *greedy { (pc + 1, *exit) } else { (*exit, pc + 1) };
                self.goto(now);
                self.b.switch_to_block(rb);
                let a = self.b.use_var(self.ra);
                self.b.def_var(self.pos, a);
                self.goto(later);
            }
            Inst::LoopEnd { counter, pos_reg, min, head } => {
                let n = self.load_slot(self.regs, *counter);
                let start = self.load_slot(self.regs, *pos_reg);
                let pos = self.b.use_var(self.pos);
                let enough = self.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, n, (*min).min(i64::MAX as u64) as i64);
                let same = self.b.ins().icmp(IntCC::Equal, pos, start);
                let stuck = self.b.ins().band(enough, same);
                let ok = self.b.ins().bxor_imm_s(stuck, 1);
                self.cond_fail(ok);
                let tag = self.b.ins().iconst(types::I64, REG_TAG + *counter as i64);
                let z = self.b.ins().iconst(types::I64, 0);
                self.push(tag, n, z);
                let n1 = self.b.ins().iadd_imm_s(n, 1);
                self.store_slot(self.regs, *counter, n1);
                self.goto(*head);
            }
            Inst::Match => {
                let one = self.b.ins().iconst(types::I64, 1);
                self.b.ins().return_(&[one]);
            }
            _ => unreachable!(),
        }
    }

    fn cond_not(&mut self, cond: Value, target_pc: usize) {
        let t = self.block(target_pc);
        let cont = self.b.create_block();
        self.b.ins().brif(cond, t, &[], cont, &[]);
        self.b.switch_to_block(cont);
    }

    fn repeat(&mut self, pc: usize, min: u64, max: Option<u64>, possessive: bool, cont: Option<usize>) {
        let p = self.p;
        let atom = p.insts[pc + 1].clone();
        let start = self.b.use_var(self.pos);
        let limit = match max {
            Some(m) => {
                let m = m.min(1 << 40) as i64;
                let end = self.b.ins().iadd_imm_s(start, m);
                self.b.ins().umin(end, self.len)
            }
            None => self.len,
        };
        let head = self.b.create_block();
        self.b.append_block_param(head, types::I64);
        let body = self.b.create_block();
        let exit = self.b.create_block();
        self.b.append_block_param(exit, types::I64);
        self.b.ins().jump(head, &[start.into()]);
        self.b.switch_to_block(head);
        let i = self.b.block_params(head)[0];
        let inb = self.b.ins().icmp(IntCC::UnsignedLessThan, i, limit);
        self.b.ins().brif(inb, body, &[], exit, &[i.into()]);
        self.b.switch_to_block(body);
        let c = self.load_unit(i);
        let hit = self.atom_test(&atom, c);
        let i1 = self.b.ins().iadd_imm_s(i, 1);
        self.b.ins().brif(hit, head, &[i1.into()], exit, &[i.into()]);
        self.b.switch_to_block(exit);
        let end = self.b.block_params(exit)[0];
        let count = self.b.ins().isub(end, start);
        let minv = min.min(1 << 40) as i64;
        let enough = self.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, count, minv);
        self.cond_fail(enough);
        self.b.def_var(self.pos, end);
        if possessive {
            self.goto(pc + 2);
            return;
        }
        let floor = self.b.ins().iadd_imm_s(start, minv);
        let more = self.b.ins().icmp(IntCC::UnsignedGreaterThan, end, floor);
        let push = self.b.create_block();
        let next = self.block(pc + 2);
        self.b.ins().brif(more, push, &[], next, &[]);
        self.b.switch_to_block(push);
        let (id, rb) = self.new_resume();
        self.push_branch(id, floor, end);
        self.goto(pc + 2);
        self.b.switch_to_block(rb);
        let floor = self.b.use_var(self.ra);
        let cur = self.b.use_var(self.rb);
        let first = self.b.ins().iadd_imm_s(cur, -1);
        let found = self.b.create_block();
        self.b.append_block_param(found, types::I64);
        let filter = cont.map(|c| &p.info.conts[c]);
        match filter {
            Some(set) if set.hi.len() <= 12 => {
                let back = self.b.create_block();
                self.b.append_block_param(back, types::I64);
                self.b.ins().jump(back, &[first.into()]);
                self.b.switch_to_block(back);
                let n = self.b.block_params(back)[0];
                let c = self.load_unit(n);
                let ok = self.unitset_test(set, c).expect("small unit set");
                let step = self.b.create_block();
                self.b.ins().brif(ok, found, &[n.into()], step, &[]);
                self.b.switch_to_block(step);
                let above = self.b.ins().icmp(IntCC::UnsignedGreaterThan, n, floor);
                let n1 = self.b.ins().iadd_imm_s(n, -1);
                self.b.ins().brif(above, back, &[n1.into()], self.fail, &[]);
            }
            _ => {
                self.b.ins().jump(found, &[first.into()]);
            }
        }
        self.b.switch_to_block(found);
        let n = self.b.block_params(found)[0];
        let again = self.b.ins().icmp(IntCC::UnsignedGreaterThan, n, floor);
        let repush = self.b.create_block();
        let go = self.b.create_block();
        self.b.ins().brif(again, repush, &[], go, &[]);
        self.b.switch_to_block(repush);
        self.push_branch(id, floor, n);
        self.b.ins().jump(go, &[]);
        self.b.switch_to_block(go);
        self.b.def_var(self.pos, n);
        self.goto(pc + 2);
    }

    fn emit_advance(&mut self) {
        let p = self.p;
        let start = self.b.use_var(self.start);
        let stop = self.b.create_block();
        let adv = self.b.create_block();
        let done = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, start, self.last);
        self.b.ins().brif(done, stop, &[], adv, &[]);
        self.b.switch_to_block(stop);
        let z = self.b.ins().iconst(types::I64, 0);
        self.b.ins().return_(&[z]);
        self.b.switch_to_block(adv);
        let lead = p.info.lead_run.and_then(|rp| match &p.insts[rp] {
            Inst::Repeat { max: None, .. } if unit_safe(p, &p.insts[rp + 1]) => Some(p.insts[rp + 1].clone()),
            _ => None,
        });
        let next = match lead {
            Some(atom) => {
                let head = self.b.create_block();
                self.b.append_block_param(head, types::I64);
                let body = self.b.create_block();
                let out = self.b.create_block();
                self.b.append_block_param(out, types::I64);
                self.b.ins().jump(head, &[start.into()]);
                self.b.switch_to_block(head);
                let i = self.b.block_params(head)[0];
                let inb = self.b.ins().icmp(IntCC::UnsignedLessThan, i, self.len);
                self.b.ins().brif(inb, body, &[], out, &[i.into()]);
                self.b.switch_to_block(body);
                let c = self.load_unit(i);
                let hit = self.atom_test(&atom, c);
                let i1 = self.b.ins().iadd_imm_s(i, 1);
                self.b.ins().brif(hit, head, &[i1.into()], out, &[i.into()]);
                self.b.switch_to_block(out);
                let e = self.b.block_params(out)[0];
                self.b.ins().iadd_imm_s(e, 1)
            }
            None => self.b.ins().iadd_imm_s(start, 1),
        };
        let filter = match (&p.info.first, p.info.bol) {
            (Some(set), false) if set.hi.len() <= 12 => Some(set),
            _ => None,
        };
        let go = self.b.create_block();
        self.b.append_block_param(go, types::I64);
        match filter {
            Some(set) => {
                let head = self.b.create_block();
                self.b.append_block_param(head, types::I64);
                let check = self.b.create_block();
                let body = self.b.create_block();
                self.b.ins().jump(head, &[next.into()]);
                self.b.switch_to_block(head);
                let i = self.b.block_params(head)[0];
                let at_end = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, i, self.len);
                let past = self.b.ins().icmp(IntCC::UnsignedGreaterThan, i, self.last);
                let out = self.b.ins().bor(at_end, past);
                self.b.ins().brif(out, go, &[i.into()], check, &[]);
                self.b.switch_to_block(check);
                let c = self.load_unit(i);
                let hit = self.unitset_test(set, c).expect("small unit set");
                let i1 = self.b.ins().iadd_imm_s(i, 1);
                self.b.ins().brif(hit, go, &[i.into()], body, &[]);
                self.b.switch_to_block(body);
                self.b.ins().jump(head, &[i1.into()]);
            }
            None => {
                self.b.ins().jump(go, &[next.into()]);
            }
        }
        self.b.switch_to_block(go);
        let n = self.b.block_params(go)[0];
        let past = self.b.ins().icmp(IntCC::UnsignedGreaterThan, n, self.last);
        let enter = self.b.create_block();
        let stop2 = self.b.create_block();
        self.b.ins().brif(past, stop2, &[], enter, &[]);
        self.b.switch_to_block(stop2);
        let z = self.b.ins().iconst(types::I64, 0);
        self.b.ins().return_(&[z]);
        self.b.switch_to_block(enter);
        self.b.def_var(self.start, n);
        self.b.def_var(self.pos, n);
        let zero = self.b.ins().iconst(types::I64, 0);
        self.b.def_var(self.sp, zero);
        let first = self.block(0);
        self.b.ins().jump(first, &[]);
    }

    fn emit_fail(&mut self) {
        let fail = self.fail;
        self.b.switch_to_block(fail);
        let sp = self.b.use_var(self.sp);
        let empty = self.b.ins().icmp_imm_s(IntCC::Equal, sp, 0);
        let give_up = self.b.create_block();
        let pop = self.b.create_block();
        self.b.ins().brif(empty, give_up, &[], pop, &[]);
        self.b.switch_to_block(give_up);
        self.emit_advance();
        self.b.switch_to_block(pop);
        let nsp = self.b.ins().iadd_imm_s(sp, -3);
        self.b.def_var(self.sp, nsp);
        let off = self.b.ins().ishl_imm_s(nsp, 3);
        let addr = self.b.ins().iadd(self.stack, off);
        let tag = self.b.ins().load(types::I64, Self::mem(), addr, 0);
        let a = self.b.ins().load(types::I64, Self::mem(), addr, 8);
        let bv = self.b.ins().load(types::I64, Self::mem(), addr, 16);
        let undo = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, tag, CAP_TAG);
        let restore = self.b.create_block();
        let dispatch = self.b.create_block();
        self.b.ins().brif(undo, restore, &[], dispatch, &[]);
        self.b.switch_to_block(restore);
        let is_reg = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, tag, REG_TAG);
        let base = self.b.ins().select(is_reg, self.regs, self.caps);
        let sub = self.b.ins().iconst(types::I64, CAP_TAG);
        let sub2 = self.b.ins().iconst(types::I64, REG_TAG);
        let k = self.b.ins().select(is_reg, sub2, sub);
        let slot = self.b.ins().isub(tag, k);
        let so = self.b.ins().ishl_imm_s(slot, 3);
        let sa = self.b.ins().iadd(base, so);
        self.b.ins().store(Self::mem(), a, sa, 0);
        self.b.ins().jump(fail, &[]);
        self.b.switch_to_block(dispatch);
        self.b.def_var(self.ra, a);
        self.b.def_var(self.rb, bv);
        let mut sw = Switch::new();
        for (i, bl) in self.resumes.iter().enumerate() {
            sw.set_entry(i as u128, *bl);
        }
        let trap = self.b.create_block();
        sw.emit(&mut self.b, tag, trap);
        self.b.switch_to_block(trap);
        let z = self.b.ins().iconst(types::I64, 0);
        self.b.ins().return_(&[z]);
    }
}

static WORD: [u64; 4] = [0x03FF_0000_0000_0000, 0x07FF_FFFE_87FF_FFFE, 0, 0];

extern "C" fn class_contains(t: *const ClassTable, c: i64) -> i8 {
    unsafe { (*t).contains(c as u32) as i8 }
}

pub fn install() {
    overture_engine::regexp::set_jit_hook(compile);
}

#[cfg(test)]
mod tests {
    use overture_engine::regexp::{compile as parse, Flags, UNSET};

    fn jit_exec(f: overture_engine::regexp::JitFn, input: &[u16], wide: bool, ncaps: usize, nregs: usize) -> Option<Vec<usize>> {
        let bytes: Vec<u8> = input.iter().map(|u| *u as u8).collect();
        let (ptr, len) = if wide { (input.as_ptr() as *const u8, input.len()) } else { (bytes.as_ptr(), bytes.len()) };
        let mut caps = vec![UNSET; ncaps];
        let mut regs = vec![0usize; nregs.max(1)];
        let mut stack = vec![0usize; 16];
        for pos in 0..=len {
            loop {
                caps.fill(UNSET);
                let r = unsafe { f(ptr, len, pos, caps.as_mut_ptr(), regs.as_mut_ptr(), stack.as_mut_ptr(), stack.len(), pos) };
                if r == 2 {
                    stack = vec![0; stack.len() * 4];
                    continue;
                }
                if r == 1 {
                    return Some(caps);
                }
                break;
            }
        }
        None
    }

    fn check(pattern: &str, flags: &str, inputs: &[&str]) {
        let fl = Flags::parse(flags).unwrap();
        let p = parse(pattern, &fl).unwrap();
        let ncaps = (p.group_count + 1) * 2;
        for wide in [false, true] {
            let Some(f) = super::compile(&p, wide) else { panic!("{pattern} did not jit") };
            for s in inputs {
                let units: Vec<u16> = s.encode_utf16().collect();
                let mut want = Vec::new();
                let found = p.search(&units, 0, false).map(|c| {
                    want = c.clone();
                    c
                });
                let got = jit_exec(f, &units, wide, ncaps, p.registers);
                assert_eq!(got.is_some(), found.is_some(), "/{pattern}/{flags} on {s:?} wide={wide}");
                if let Some(g) = got {
                    assert_eq!(&g[..want.len().min(g.len())], &want[..want.len().min(g.len())], "/{pattern}/{flags} on {s:?} wide={wide}");
                }
            }
        }
    }

    #[test]
    fn escape_class_matches_interpreter() {
        check("[\"'&<>]", "", &["plain text", "a<b", "x & y", "'q'", "", "\"start"]);
    }

    #[test]
    fn alternation_groups_and_repeats() {
        check("(ab|a)(c*)d", "", &["abccd", "acd", "ad", "abd", "xxabcccdyy", "abc"]);
        check("^(\\w+)\\s*=\\s*(\\d+)$", "", &["key = 42", "k=1", "bad = x", " x = 1"]);
        check("a{2,4}b", "", &["ab", "aab", "aaaab", "aaaaab", "b"]);
    }

    #[test]
    fn case_insensitive_and_word_boundaries() {
        check("\\bfoo\\b", "i", &["a FOO b", "foobar", "xfoo", "Foo."]);
        check("on[A-Z][a-z]+", "", &["onClick", "onclick", "xonMouseDown"]);
    }

    #[test]
    fn dot_anchors_and_lazy_repeats() {
        check("<(.+?)>", "", &["<a><b>", "<>", "<abc"]);
        check("^.*$", "m", &["line1\nline2", "", "x"]);
        check("[^\\s]+", "", &["  word  ", "   "]);
    }
}
