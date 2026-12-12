use super::{Emitter, Opd};
use crate::r6emit::cl::ir::condcodes::{FloatCC, IntCC};
use crate::r6emit::cl::ir::{self, types, InstBuilder, MemFlagsData, Value};
use crate::ssa::exit_profile::ExitKind;
use overture_engine::bytecode::Op;

const LIMIT: i64 = 1 << 53;

fn int_literal(x: f64) -> bool {
    x.fract() == 0.0 && x.abs() < 2147483648.0 && !(x == 0.0 && x.is_sign_negative())
}

impl<'a, 'b> Emitter<'a, 'b> {
    pub(super) fn declare_ints(&mut self) {
        let n = self.plan.locals.len();
        self.ivar = vec![None; n];
        self.has_ints = false;
        if !self.plan.spec || self.env_mode || self.pure_self.is_some() || !overture_base::options().opt_int_typing {
            return;
        }
        for l in 0..n {
            if self.plan.int_class.get(l).copied().unwrap_or(false) && self.var_s[l].is_some() {
                let v = self.b.declare_var(types::I64);
                let z = self.b.ins().iconst(types::I64, 0);
                self.b.def_var(v, z);
                self.ivar[l] = Some(v);
                self.has_ints = true;
            }
        }
    }

    pub(super) fn sync_ints(&mut self) {
        self.sync_ints_at(None);
    }

    pub(super) fn sync_ints_at(&mut self, at: Option<usize>) {
        if !self.has_ints || !self.spec {
            return;
        }
        for l in 0..self.ivar.len() {
            if at.is_some_and(|pc| !self.plan.live_at(pc, l)) {
                continue;
            }
            if let (Some(iv), Some(fv)) = (self.ivar[l], self.var_s[l]) {
                let x = self.b.use_var(iv);
                let f = self.int_to_f64(x);
                self.b.def_var(fv, f);
            }
        }
    }

    fn iconst_of(&self, v: Value) -> Option<i64> {
        match self.b.func.dfg.value_def(v) {
            ir::ValueDef::Result(inst, _) => match self.b.func.dfg.insts[inst] {
                ir::InstructionData::UnaryImm { imm, .. } => Some(imm.bits()),
                _ => None,
            },
            _ => None,
        }
    }

    pub(super) fn int_to_f64(&mut self, x: Value) -> Value {
        match self.iconst_of(x) {
            Some(c) => self.b.ins().f64const(c as f64),
            None => self.b.ins().fcvt_from_sint(types::F64, x),
        }
    }

    pub(super) fn norm(&mut self, i: usize) {
        if let Opd::Int(x) = self.stack[i] {
            let f = self.int_to_f64(x);
            self.stack[i] = Opd::Num(f);
        }
    }

    pub(super) fn norm_for(&mut self, op: &Op) {
        if matches!(op, Op::Pop | Op::Dup | Op::Dup2) {
            return;
        }
        let n = self.stack.len();
        let pops = crate::plan::effect(op).map(|e| e.0).unwrap_or(n);
        let keep = match op {
            Op::GetElem => Some(n - 1),
            Op::SetElem => Some(n - 2),
            _ => None,
        };
        let keep_val = matches!(op, Op::SetElem).then(|| n - 1);
        for i in n.saturating_sub(pops)..n {
            if Some(i) != keep && Some(i) != keep_val {
                self.norm(i);
            }
        }
    }

    fn range_ok(&mut self, r: Value) -> Value {
        let t = self.b.ins().iadd_imm_s(r, LIMIT);
        self.b.ins().icmp_imm(IntCC::UnsignedLessThanOrEqual, t, LIMIT << 1)
    }

    fn to_int(&mut self, i: usize, pc: usize) -> Value {
        if let Opd::Int(x) = self.stack[i] {
            return x;
        }
        if let Opd::Num(x) = self.stack[i] {
            let (r, ok) = self.exact_int_of(x);
            self.int_guard_kind(ok, pc, ExitKind::BadType);
            return r;
        }
        let a = self.operand_addr(i);
        let w = self.b.ins().load(types::I64, super::TRUSTED, a, 0);
        let join = self.b.create_block();
        self.b.append_block_param(join, types::I64);
        let ib = self.b.create_block();
        let db = self.blk();
        let isint = self.is_int_word(w);
        self.b.ins().brif(isint, ib, &[], db, &[]);
        self.b.switch_to_block(ib);
        let iv = self.int_word_value(w);
        self.b.ins().jump(join, &[iv.into()]);
        self.b.switch_to_block(db);
        let f = self.guard_num_operand(i, pc);
        let (r, ok) = self.exact_int_of(f);
        self.int_guard_kind(ok, pc, ExitKind::BadType);
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    pub(super) fn exact_int_of(&mut self, f: Value) -> (Value, Value) {
        let r = self.b.ins().fcvt_to_sint_sat(types::I64, f);
        let back = self.b.ins().fcvt_from_sint(types::F64, r);
        let eq = self.b.ins().fcmp(FloatCC::Equal, back, f);
        let inr = self.range_ok(r);
        let bits = self.b.ins().bitcast(types::I64, MemFlagsData::new(), f);
        let neg0 = self.b.ins().icmp_imm(IntCC::Equal, bits, i64::MIN);
        let pos = self.b.ins().bxor_imm_u(neg0, 1);
        let ok = self.b.ins().band(eq, inr);
        let ok = self.b.ins().band(ok, pos);
        (r, ok)
    }

    fn fblock(&mut self, pc: usize) -> ir::Block {
        if let Some(b) = self.fmap.get(&pc) {
            return *b;
        }
        if let Some((b, _)) = self.fpads.get(&pc) {
            return *b;
        }
        let b = self.blk();
        self.fpads.insert(pc, (b, self.da.clone()));
        b
    }

    pub(super) fn emit_ibail(&mut self, resume: usize) {
        let saved = self.stack.clone();
        self.materialize_all();
        self.sync_ints_at(Some(resume));
        let f = self.fblock(resume);
        self.b.ins().jump(f, &[]);
        self.stack = saved;
    }

    fn int_guard(&mut self, ok: Value, resume: usize) {
        self.int_guard_kind(ok, resume, ExitKind::Overflow);
    }

    fn int_guard_kind(&mut self, ok: Value, resume: usize, kind: ExitKind) {
        if self.exit_guard(ok, resume, kind, false) {
            return;
        }
        let cont = self.blk();
        self.cold_on();
        let bail = self.blk();
        self.b.ins().brif(ok, cont, &[], bail, &[]);
        self.b.switch_to_block(bail);
        self.emit_ibail(resume);
        self.cold_off();
        self.b.switch_to_block(cont);
    }

    pub(super) fn osr_enter_ints(&mut self, pc: usize) {
        if !self.has_ints || self.da.is_empty() {
            return;
        }
        let g = self.fblock(pc);
        for l in 0..self.ivar.len() {
            let (Some(iv), Some(fv)) = (self.ivar[l], self.var_s[l]) else { continue };
            if self.da[l / 64] >> (l % 64) & 1 == 0 {
                continue;
            }
            let f = self.b.use_var(fv);
            let (r, ok) = self.exact_int_of(f);
            let c = self.blk();
            self.b.ins().brif(ok, c, &[], g, &[]);
            self.b.switch_to_block(c);
            self.b.def_var(iv, r);
        }
    }

    fn both_int(&self) -> Option<(Value, Value)> {
        let n = self.stack.len();
        if n < 2 {
            return None;
        }
        match (self.stack[n - 2], self.stack[n - 1]) {
            (Opd::Int(a), Opd::Int(b)) => Some((a, b)),
            _ => None,
        }
    }

    fn finish_int(&mut self, r: Value) {
        let n = self.stack.len();
        self.stack.truncate(n - 2);
        self.stack.push(Opd::Int(r));
    }

    pub(super) fn int_op(&mut self, pc: usize) -> bool {
        let code = self.code;
        let op = &code.ops[pc];
        match op {
            Op::Num(x) if int_literal(*x) => {
                let c = self.b.ins().iconst(types::I64, *x as i64);
                self.note_i32(c);
                self.stack.push(Opd::Int(c));
                return true;
            }
            Op::GetVar(h, s) => {
                if let Ok(l) = self.local_index(pc, *h, *s) {
                    if let Some(iv) = self.ivar[l] {
                        let x = self.b.use_var(iv);
                        self.stack.push(Opd::Int(x));
                        return true;
                    }
                }
                return false;
            }
            Op::SetVar(h, s) | Op::InitVar(h, s) => {
                if let Ok(l) = self.local_index(pc, *h, *s) {
                    if let Some(iv) = self.ivar[l] {
                        let i = self.stack.len() - 1;
                        let x = self.to_int(i, pc);
                        self.b.def_var(iv, x);
                        self.stack.pop();
                        return true;
                    }
                }
                return false;
            }
            _ => {}
        }
        if self.in_select {
            return false;
        }
        match op {
            Op::Add | Op::Sub => {
                let Some((a, b)) = self.both_int() else { return false };
                let cop = if matches!(op, Op::Add) { overture_r6::Opcode::CheckAdd } else { overture_r6::Opcode::CheckSub };
                if let Some(r) = self.check_arith_i32(cop, a, b, pc) {
                    self.finish_int(r);
                    return true;
                }
                let r = if matches!(op, Op::Add) { self.b.ins().iadd(a, b) } else { self.b.ins().isub(a, b) };
                let ok = self.range_ok(r);
                self.int_guard(ok, pc);
                self.finish_int(r);
                true
            }
            Op::Mul => {
                let Some((a, b)) = self.both_int() else { return false };
                let small = |this: &Self, v: Value| this.iconst_of(v).filter(|c| *c > 0 && *c <= 512);
                if small(self, b).is_some() || small(self, a).is_some() {
                    let (x, c) = match small(self, b) {
                        Some(c) => (a, c),
                        None => (b, small(self, a).unwrap()),
                    };
                    let r = self.b.ins().imul_imm(x, c);
                    let ok = self.range_ok(r);
                    self.int_guard(ok, pc);
                    self.finish_int(r);
                    return true;
                }
                if let Some(r) = self.check_arith_i32(overture_r6::Opcode::CheckMul, a, b, pc) {
                    let or = self.b.ins().bor(a, b);
                    let nonneg = self.b.ins().icmp_imm(IntCC::SignedGreaterThanOrEqual, or, 0);
                    let nonzero = self.b.ins().icmp_imm(IntCC::NotEqual, r, 0);
                    let ok = self.b.ins().bor(nonneg, nonzero);
                    self.int_guard_kind(ok, pc, ExitKind::NegativeZero);
                    self.finish_int(r);
                    return true;
                }
                let (r, of) = self.b.ins().smul_overflow(a, b);
                let inr = self.range_ok(r);
                let noof = self.b.ins().bxor_imm_u(of, 1);
                let or = self.b.ins().bor(a, b);
                let neg = self.b.ins().icmp_imm(IntCC::SignedLessThan, or, 0);
                let zero = self.b.ins().icmp_imm(IntCC::Equal, r, 0);
                let negzero = self.b.ins().band(neg, zero);
                let okz = self.b.ins().bxor_imm_u(negzero, 1);
                let ok = self.b.ins().band(inr, noof);
                let ok = self.b.ins().band(ok, okz);
                self.int_guard(ok, pc);
                self.finish_int(r);
                true
            }
            Op::Mod => {
                let Some((a, b)) = self.both_int() else { return false };
                let pos = self.b.ins().icmp_imm(IntCC::SignedGreaterThan, b, 0);
                let nonneg = self.b.ins().icmp_imm(IntCC::SignedGreaterThanOrEqual, a, 0);
                let ok = self.b.ins().band(pos, nonneg);
                self.int_guard(ok, pc);
                let r = match self.iconst_of(b) {
                    Some(c) if c > 0 && (c & (c - 1)) == 0 => self.b.ins().band_imm(a, c - 1),
                    _ => self.b.ins().srem(a, b),
                };
                self.finish_int(r);
                true
            }
            Op::ToNumeric | Op::Plus => matches!(self.stack.last(), Some(Opd::Int(_))),
            Op::Inc | Op::Dec => {
                let i = self.stack.len() - 1;
                let Opd::Int(a) = self.stack[i] else { return false };
                if self.known_i32(a) {
                    let one = self.b.ins().iconst(types::I64, if matches!(op, Op::Inc) { 1 } else { -1 });
                    self.note_i32(one);
                    if let Some(r) = self.check_arith_i32(overture_r6::Opcode::CheckAdd, a, one, pc) {
                        self.stack[i] = Opd::Int(r);
                        return true;
                    }
                }
                let r = self.b.ins().iadd_imm_s(a, if matches!(op, Op::Inc) { 1 } else { -1 });
                let ok = self.range_ok(r);
                self.int_guard(ok, pc);
                self.stack[i] = Opd::Int(r);
                true
            }
            Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::Eq | Op::Ne | Op::StrictEq | Op::StrictNe => {
                let Some((a, b)) = self.both_int() else { return false };
                let cc = match op {
                    Op::Lt => IntCC::SignedLessThan,
                    Op::Le => IntCC::SignedLessThanOrEqual,
                    Op::Gt => IntCC::SignedGreaterThan,
                    Op::Ge => IntCC::SignedGreaterThanOrEqual,
                    Op::Eq | Op::StrictEq => IntCC::Equal,
                    _ => IntCC::NotEqual,
                };
                let r = self.b.ins().icmp(cc, a, b);
                let n = self.stack.len();
                self.stack.truncate(n - 2);
                self.stack.push(Opd::Bool(r));
                true
            }
            Op::BitAnd | Op::BitOr | Op::BitXor | Op::Shl | Op::Shr | Op::UShr => {
                let Some((a, b)) = self.both_int() else { return false };
                let x = self.b.ins().ireduce(types::I32, a);
                let y = self.b.ins().ireduce(types::I32, b);
                let (r, unsigned) = match op {
                    Op::BitAnd => (self.b.ins().band(x, y), false),
                    Op::BitOr => (self.b.ins().bor(x, y), false),
                    Op::BitXor => (self.b.ins().bxor(x, y), false),
                    Op::Shl => (self.b.ins().ishl(x, y), false),
                    Op::Shr => (self.b.ins().sshr(x, y), false),
                    _ => (self.b.ins().ushr(x, y), true),
                };
                let r64 = if unsigned { self.b.ins().uextend(types::I64, r) } else { self.b.ins().sextend(types::I64, r) };
                if !unsigned {
                    self.note_i32(r64);
                }
                self.finish_int(r64);
                true
            }
            _ => false,
        }
    }
}
