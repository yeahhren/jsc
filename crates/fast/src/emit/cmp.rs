use super::{Emitter, Opd, TRUSTED};
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{self, types, InstBuilder, MemFlagsData, Value};
use overture_engine::bytecode::Op;
use overture_engine::value::{EMPTY_BITS, NULL_BITS, NUM_LIMIT, TAG_SHIFT, T_BIG, T_BOOL, T_OBJ, T_STR, T_SYM, UNDEFINED_BITS};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum TyName {
    Undefined,
    Object,
    Boolean,
    Number,
    String,
    Symbol,
    BigInt,
    Function,
    Never,
}

#[derive(Clone, Copy)]
enum Konst {
    Undef,
    Null,
    Bool(bool),
    Num(f64),
}

const OBJ_OBJECT: i64 = 0;
const OBJ_FUNCTION: i64 = 1;
const OBJ_DDA: i64 = 2;

pub(super) fn eq_kind(op: &Op) -> Option<(bool, bool)> {
    match op {
        Op::StrictEq => Some((true, false)),
        Op::StrictNe => Some((true, true)),
        Op::Eq => Some((false, false)),
        Op::Ne => Some((false, true)),
        _ => None,
    }
}

impl<'a, 'b> Emitter<'a, 'b> {
    fn ty_name(&self, k: u32) -> TyName {
        let s = &self.code.strs[k as usize];
        let is = |name: &str| s.units().iter().copied().eq(name.encode_utf16());
        [
            ("undefined", TyName::Undefined),
            ("object", TyName::Object),
            ("boolean", TyName::Boolean),
            ("number", TyName::Number),
            ("string", TyName::String),
            ("symbol", TyName::Symbol),
            ("bigint", TyName::BigInt),
            ("function", TyName::Function),
        ]
        .into_iter()
        .find(|(n, _)| is(n))
        .map(|(_, t)| t)
        .unwrap_or(TyName::Never)
    }

    fn calm(&self, from: usize, to: usize) -> bool {
        to < self.code.ops.len() && (from..=to).all(|q| !self.plan.leaders[q] && self.plan.depth[q] >= 0 && !self.blocks.contains_key(&q))
    }

    pub(super) fn try_typeof_fused(&mut self, pc: usize) -> bool {
        let ops = &self.code.ops;
        match &ops[pc] {
            Op::Typeof | Op::TypeofGlobal(_) => {
                let (Some(Op::Str(k)), Some(eq)) = (ops.get(pc + 1), ops.get(pc + 2)) else { return false };
                let Some((_, neg)) = eq_kind(eq) else { return false };
                if !self.calm(pc + 1, pc + 2) {
                    return false;
                }
                let t = self.ty_name(*k);
                if let Op::TypeofGlobal(g) = ops[pc] {
                    self.push_global_or_undef(g);
                }
                self.finish_typeof(t, neg);
                self.skip_to = Some(pc + 2);
                true
            }
            Op::Str(k) => {
                let k = *k;
                let (Some(src), Some(mid), Some(eq)) = (ops.get(pc + 1), ops.get(pc + 2), ops.get(pc + 3)) else { return false };
                let Some((_, neg)) = eq_kind(eq) else { return false };
                let t = self.ty_name(k);
                match (src, mid) {
                    (Op::TypeofGlobal(g), _) => {
                        if !self.calm(pc + 1, pc + 2) {
                            return false;
                        }
                        let Some((_, neg)) = eq_kind(mid) else { return false };
                        let g = *g;
                        self.cur_pc = pc + 1;
                        self.unwind = self.catch_block(pc + 1);
                        self.push_global_or_undef(g);
                        self.finish_typeof(t, neg);
                        self.skip_to = Some(pc + 2);
                        true
                    }
                    (Op::GetVar(..) | Op::GetArg(_), Op::Typeof) => {
                        if !self.calm(pc + 1, pc + 3) {
                            return false;
                        }
                        self.cur_pc = pc + 1;
                        self.op(pc + 1);
                        self.cur_pc = pc + 2;
                        self.unwind = self.catch_block(pc + 2);
                        self.finish_typeof(t, neg);
                        self.skip_to = Some(pc + 3);
                        true
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    pub(super) fn try_str_eq(&mut self, pc: usize) -> bool {
        let ops = &self.code.ops;
        let Op::Str(k) = ops[pc] else { return false };
        if self.pure_self.is_some() {
            return false;
        }
        let (eq_pc, reverse) = match (ops.get(pc + 1), ops.get(pc + 2)) {
            (Some(o), _) if eq_kind(o).is_some() && !self.stack.is_empty() => (pc + 1, false),
            (Some(Op::GetVar(..) | Op::GetArg(_)), Some(o)) if eq_kind(o).is_some() => (pc + 2, true),
            _ => return false,
        };
        let Some((strict, neg)) = eq_kind(&ops[eq_pc]) else { return false };
        if !self.calm(pc + 1, eq_pc) || (reverse && !strict) {
            return false;
        }
        if !reverse && !strict && !matches!(self.stack.last(), Some(Opd::Mem | Opd::Ref(..))) {
            return false;
        }
        if reverse {
            self.cur_pc = pc + 1;
            self.op(pc + 1);
        }
        self.cur_pc = eq_pc;
        self.unwind = self.catch_block(eq_pc);
        let xi = self.stack.len() - 1;
        let r = match self.stack[xi] {
            Opd::Num(_) | Opd::Int(_) | Opd::Bool(_) => self.b.ins().iconst(types::I8, 0),
            x => {
                let a = match x {
                    Opd::Ref(_, src) => src,
                    _ => self.pos(xi),
                };
                let w = self.b.ins().load(types::I64, TRUSTED, a, 0);
                let is_str = self.tag_is(w, T_STR);
                let sb = self.blk();
                let other = self.blk();
                let join = self.blk();
                self.b.append_block_param(join, types::I8);
                self.b.ins().brif(is_str, sb, &[], other, &[]);
                self.b.switch_to_block(sb);
                let ctx = self.ctx;
                let kv = self.iconst32(k as i64);
                let f = self.hrefs["ov_f_str_eq"];
                let c = self.b.ins().call(f, &[ctx, kv, a]);
                let e = self.b.inst_results(c)[0];
                let e8 = self.b.ins().ireduce(types::I8, e);
                if let Opd::Mem = x {
                    self.drop_at(a);
                }
                self.b.ins().jump(join, &[e8.into()]);
                self.b.switch_to_block(other);
                if strict {
                    if let Opd::Mem = x {
                        self.drop_at(a);
                    }
                    let z = self.b.ins().iconst(types::I8, 0);
                    self.b.ins().jump(join, &[z.into()]);
                } else {
                    let own = self.pos(xi);
                    if let Opd::Ref(_, src) = x {
                        self.copy_or_clone(own, src);
                    }
                    let kd = self.pos(xi + 1);
                    let kv = self.iconst32(k as i64);
                    self.call("ov_f_str", &[ctx, kv, kd]);
                    let (vm, exc) = (self.vm, self.exc());
                    let code = self.iconst32(0);
                    let r = self.call("ov_f_cmp", &[vm, code, own, kd, exc]).unwrap();
                    let err = self.b.ins().icmp_imm(IntCC::Equal, r, 2);
                    let okb = self.blk();
                    self.b.ins().brif(err, self.unwind, &[], okb, &[]);
                    self.b.switch_to_block(okb);
                    let r8 = self.b.ins().ireduce(types::I8, r);
                    self.b.ins().jump(join, &[r8.into()]);
                }
                self.b.switch_to_block(join);
                self.b.block_params(join)[0]
            }
        };
        let r = if neg { self.b.ins().bxor_imm_u(r, 1) } else { r };
        self.stack.pop();
        self.stack.push(Opd::Bool(r));
        self.skip_to = Some(eq_pc);
        true
    }

    pub(super) fn try_typeof_value(&mut self) -> bool {
        if self.pure_self.is_some() || self.stack.is_empty() {
            return false;
        }
        let i = self.stack.len() - 1;
        let x = self.stack[i];
        let idx = match x {
            Opd::Num(_) | Opd::Int(_) => self.b.ins().iconst(types::I64, 3),
            Opd::Bool(_) => self.b.ins().iconst(types::I64, 2),
            Opd::Mem | Opd::Ref(..) => {
                let a = match x {
                    Opd::Ref(_, src) => src,
                    _ => self.pos(i),
                };
                let w = self.b.ins().load(types::I64, TRUSTED, a, 0);
                let r = self.typeof_index(a, w);
                if let Opd::Mem = x {
                    self.drop_at(a);
                }
                r
            }
        };
        let vm = self.vm;
        let table = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_TYPEOFS);
        let off = self.b.ins().ishl_imm(idx, 3);
        let src = self.b.ins().iadd(table, off);
        let dst = self.pos(i);
        self.copy_val(dst, src);
        let sp = self.load_ptr(src);
        let rc = self.b.ins().load(types::I64, TRUSTED, sp, 0);
        let rc1 = self.b.ins().iadd_imm_s(rc, 1);
        self.b.ins().store(TRUSTED, rc1, sp, 0);
        self.stack[i] = Opd::Mem;
        true
    }

    fn typeof_index(&mut self, a: Value, w: Value) -> Value {
        let join = self.blk();
        self.b.append_block_param(join, types::I64);
        let num = self.b.ins().icmp_imm(IntCC::UnsignedLessThan, w, NUM_LIMIT as i64);
        let three = self.b.ins().iconst(types::I64, 3);
        let tagged = self.blk();
        self.b.ins().brif(num, join, &[three.into()], tagged, &[]);
        self.b.switch_to_block(tagged);
        let t = self.b.ins().ushr_imm(w, TAG_SHIFT as i64);
        let one = self.b.ins().iconst(types::I64, 1);
        let objb = self.blk();
        let prim = self.blk();
        let is_obj = self.b.ins().icmp_imm(IntCC::Equal, t, T_OBJ as i64);
        self.b.ins().brif(is_obj, objb, &[], prim, &[]);
        self.b.switch_to_block(prim);
        let mut r = self.b.ins().iconst(types::I64, 0);
        for (tag, k) in [(T_BOOL, 2), (T_STR, 4), (T_SYM, 5), (T_BIG, 6)] {
            let hit = self.b.ins().icmp_imm(IntCC::Equal, t, tag as i64);
            let kv = self.b.ins().iconst(types::I64, k);
            r = self.b.ins().select(hit, kv, r);
        }
        let isnull = self.b.ins().icmp_imm(IntCC::Equal, w, NULL_BITS as i64);
        let r = self.b.ins().select(isnull, one, r);
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(objb);
        let cls = self.layout.filter(|l| l.ty_fn != u32::MAX).map(|l| (l.ty_cls, l.ty_fn, l.ty_px));
        if let Some((off, ft, pt)) = cls {
            let o = self.mask_ptr(w);
            let d = self.b.ins().load(types::I8, TRUSTED, o, off as i32);
            let d = self.b.ins().uextend(types::I32, d);
            let isf = self.b.ins().icmp_imm(IntCC::Equal, d, ft as i64);
            let isp = self.b.ins().icmp_imm(IntCC::Equal, d, pt as i64);
            let special = self.b.ins().bor(isf, isp);
            let slow = self.blk();
            self.b.set_cold_block(slow);
            self.b.ins().brif(special, slow, &[], join, &[one.into()]);
            self.b.switch_to_block(slow);
        }
        let k = self.typeof_obj_call(a);
        let k = self.b.ins().uextend(types::I64, k);
        let seven = self.b.ins().iconst(types::I64, 7);
        let zero = self.b.ins().iconst(types::I64, 0);
        let isfn = self.b.ins().icmp_imm(IntCC::Equal, k, OBJ_FUNCTION);
        let isdda = self.b.ins().icmp_imm(IntCC::Equal, k, OBJ_DDA);
        let r = self.b.ins().select(isfn, seven, one);
        let r = self.b.ins().select(isdda, zero, r);
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn push_global_or_undef(&mut self, g: u32) {
        let p = self.stack.len();
        self.stack.push(Opd::Mem);
        let dst = self.pos(p);
        let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
        let k = self.iconst32(g as i64);
        let st = self.call("ov_f_typeofglobal", &[vm, ctx, k, dst, exc]).unwrap();
        self.check(st);
    }

    fn finish_typeof(&mut self, t: TyName, neg: bool) {
        let i = self.stack.len() - 1;
        let r = self.typeof_test(i, t);
        let r = if neg { self.b.ins().bxor_imm_u(r, 1) } else { r };
        self.stack.pop();
        self.stack.push(Opd::Bool(r));
    }

    fn typeof_test(&mut self, i: usize, t: TyName) -> Value {
        match self.stack[i] {
            Opd::Num(_) | Opd::Int(_) => self.b.ins().iconst(types::I8, (t == TyName::Number) as i64),
            Opd::Bool(_) => self.b.ins().iconst(types::I8, (t == TyName::Boolean) as i64),
            Opd::Ref(_, src) => self.typeof_at(src, t),
            Opd::Mem => {
                let a = self.pos(i);
                let r = self.typeof_at(a, t);
                self.drop_at(a);
                r
            }
        }
    }

    fn tag_is(&mut self, w: Value, tag: u64) -> Value {
        let t = self.b.ins().ushr_imm(w, TAG_SHIFT as i64);
        self.b.ins().icmp_imm(IntCC::Equal, t, tag as i64)
    }

    fn typeof_at(&mut self, a: Value, t: TyName) -> Value {
        let w = self.b.ins().load(types::I64, TRUSTED, a, 0);
        match t {
            TyName::Never => self.b.ins().iconst(types::I8, 0),
            TyName::Number => self.b.ins().icmp_imm(IntCC::UnsignedLessThan, w, NUM_LIMIT as i64),
            TyName::Boolean => self.tag_is(w, T_BOOL),
            TyName::String => self.tag_is(w, T_STR),
            TyName::Symbol => self.tag_is(w, T_SYM),
            TyName::BigInt => self.tag_is(w, T_BIG),
            TyName::Undefined => {
                let u = self.b.ins().icmp_imm(IntCC::Equal, w, UNDEFINED_BITS as i64);
                let e = self.b.ins().icmp_imm(IntCC::Equal, w, EMPTY_BITS as i64);
                let inl = self.b.ins().bor(u, e);
                self.obj_test(a, w, inl, OBJ_DDA)
            }
            TyName::Object => {
                let inl = self.b.ins().icmp_imm(IntCC::Equal, w, NULL_BITS as i64);
                self.obj_test(a, w, inl, OBJ_OBJECT)
            }
            TyName::Function => {
                let inl = self.b.ins().iconst(types::I8, 0);
                self.obj_test(a, w, inl, OBJ_FUNCTION)
            }
        }
    }

    fn loose_nullish_at(&mut self, a: Value) -> Value {
        let w = self.b.ins().load(types::I64, TRUSTED, a, 0);
        let u = self.b.ins().icmp_imm(IntCC::Equal, w, UNDEFINED_BITS as i64);
        let n = self.b.ins().icmp_imm(IntCC::Equal, w, NULL_BITS as i64);
        let inl = self.b.ins().bor(u, n);
        self.obj_test(a, w, inl, OBJ_DDA)
    }

    fn obj_test(&mut self, a: Value, w: Value, inl: Value, want: i64) -> Value {
        let is_obj = self.tag_is(w, T_OBJ);
        let objb = self.blk();
        let join = self.blk();
        self.b.append_block_param(join, types::I8);
        self.b.ins().brif(is_obj, objb, &[], join, &[inl.into()]);
        self.b.switch_to_block(objb);
        let cls = self.layout.filter(|l| l.ty_fn != u32::MAX).map(|l| (l.ty_cls, l.ty_fn, l.ty_px));
        if let Some((off, ft, pt)) = cls {
            let o = self.mask_ptr(w);
            let d = self.b.ins().load(types::I8, TRUSTED, o, off as i32);
            let d = self.b.ins().uextend(types::I32, d);
            let isf = self.b.ins().icmp_imm(IntCC::Equal, d, ft as i64);
            let special = if want == OBJ_DDA {
                isf
            } else {
                let isp = self.b.ins().icmp_imm(IntCC::Equal, d, pt as i64);
                self.b.ins().bor(isf, isp)
            };
            let slow = self.blk();
            self.b.set_cold_block(slow);
            let plain = self.b.ins().iconst(types::I8, (want == OBJ_OBJECT) as i64);
            self.b.ins().brif(special, slow, &[], join, &[plain.into()]);
            self.b.switch_to_block(slow);
        }
        let r = self.typeof_obj_call(a);
        let hit = self.b.ins().icmp_imm(IntCC::Equal, r, want);
        self.b.ins().jump(join, &[hit.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn typeof_obj_call(&mut self, a: Value) -> Value {
        let f = self.hrefs["ov_f_typeof_obj"];
        let c = self.b.ins().call(f, &[a]);
        self.b.inst_results(c)[0]
    }

    fn imm_i8(&self, v: Value) -> Option<i64> {
        match self.b.func.dfg.value_def(v) {
            ir::ValueDef::Result(inst, _) => match self.b.func.dfg.insts[inst] {
                ir::InstructionData::UnaryImm { imm, .. } => Some(imm.bits()),
                _ => None,
            },
            _ => None,
        }
    }

    fn producer(&self, pc: usize, idx: usize) -> Option<usize> {
        let ops = &self.code.ops;
        let mut q = pc;
        while q > 0 {
            if self.plan.leaders[q] {
                return None;
            }
            q -= 1;
            let d = self.plan.depth[q];
            if d < 0 {
                return None;
            }
            let d = d as usize;
            let (pops, pushes) = crate::plan::effect(&ops[q])?;
            if d < pops || d - pops <= idx {
                return (pops == 0 && pushes == 1 && d == idx).then_some(q);
            }
        }
        None
    }

    fn konst_at(&self, pc: usize, idx: usize) -> Option<Konst> {
        match self.stack[idx] {
            Opd::Bool(v) => self.imm_i8(v).map(|c| Konst::Bool(c & 1 != 0)),
            Opd::Num(v) => self.const_f64(v).map(Konst::Num),
            Opd::Mem => match &self.code.ops[self.producer(pc, idx)?] {
                Op::Null => Some(Konst::Null),
                Op::Undefined => Some(Konst::Undef),
                _ => None,
            },
            _ => None,
        }
    }

    pub(super) fn try_const_eq(&mut self, pc: usize, op: &Op) -> bool {
        let Some((strict, neg)) = eq_kind(op) else { return false };
        let n = self.stack.len();
        if n < 2 {
            return false;
        }
        let pick = |c: Option<Konst>, other: Opd| c.filter(|c| !(matches!(c, Konst::Num(_)) && matches!(other, Opd::Num(_))));
        let (xi, c) = if let Some(c) = pick(self.konst_at(pc, n - 1), self.stack[n - 2]) {
            (n - 2, c)
        } else if let Some(c) = pick(self.konst_at(pc, n - 2), self.stack[n - 1]) {
            (n - 1, c)
        } else {
            return false;
        };
        let x = self.stack[xi];
        if matches!(x, Opd::Int(_)) {
            return false;
        }
        let r = match (strict, c, x) {
            (_, Konst::Undef | Konst::Null, Opd::Num(_) | Opd::Bool(_)) => self.b.ins().iconst(types::I8, 0),
            (true, Konst::Bool(_), Opd::Num(_)) | (true, Konst::Num(_), Opd::Bool(_)) => self.b.ins().iconst(types::I8, 0),
            (true, Konst::Bool(b), Opd::Bool(v)) => self.b.ins().icmp_imm(IntCC::Equal, v, b as i64),
            (true, _, Opd::Mem | Opd::Ref(..)) => {
                let a = match x {
                    Opd::Ref(_, src) => src,
                    _ => self.pos(xi),
                };
                let w = self.b.ins().load(types::I64, TRUSTED, a, 0);
                match c {
                    Konst::Undef => self.b.ins().icmp_imm(IntCC::Equal, w, UNDEFINED_BITS as i64),
                    Konst::Null => self.b.ins().icmp_imm(IntCC::Equal, w, NULL_BITS as i64),
                    Konst::Bool(b) => self.b.ins().icmp_imm(IntCC::Equal, w, ((T_BOOL << TAG_SHIFT) | b as u64) as i64),
                    Konst::Num(f) => {
                        let isn = self.b.ins().icmp_imm(IntCC::UnsignedLessThan, w, NUM_LIMIT as i64);
                        let df = self.b.ins().bitcast(types::F64, MemFlagsData::new(), w);
                        let lo = self.b.ins().ireduce(types::I32, w);
                        let fi = self.b.ins().fcvt_from_sint(types::F64, lo);
                        let isint = self.b.ins().icmp_imm(IntCC::UnsignedGreaterThanOrEqual, w, overture_engine::value::INT_BASE as i64);
                        let xf = self.b.ins().select(isint, fi, df);
                        let k = self.b.ins().f64const(f);
                        let eq = self.b.ins().fcmp(FloatCC::Equal, xf, k);
                        self.b.ins().band(isn, eq)
                    }
                }
            }
            (false, Konst::Undef | Konst::Null, Opd::Mem | Opd::Ref(..)) => {
                let a = match x {
                    Opd::Ref(_, src) => src,
                    _ => self.pos(xi),
                };
                self.loose_nullish_at(a)
            }
            _ => return false,
        };
        if let Opd::Mem = x {
            if !matches!(self.konst_at(pc, xi), Some(Konst::Undef | Konst::Null)) {
                let a = self.pos(xi);
                self.drop_at(a);
            }
        }
        let r = if neg { self.b.ins().bxor_imm_u(r, 1) } else { r };
        self.stack.truncate(n - 2);
        self.stack.push(Opd::Bool(r));
        true
    }

    pub(super) fn strict_eq_inline(&mut self, a: Value, b: Value, neg: bool, join: ir::Block, call: ir::Block) {
        let wa = self.b.ins().load(types::I64, TRUSTED, a, 0);
        let wb = self.b.ins().load(types::I64, TRUSTED, b, 0);
        let yes = self.blk();
        let no = self.blk();
        let diff = self.blk();
        let na = self.b.ins().icmp_imm(IntCC::UnsignedLessThan, wa, NUM_LIMIT as i64);
        let nb = self.b.ins().icmp_imm(IntCC::UnsignedLessThan, wb, NUM_LIMIT as i64);
        let same = self.b.ins().icmp(IntCC::Equal, wa, wb);
        let sameb = self.blk();
        self.b.ins().brif(same, sameb, &[], diff, &[]);
        self.b.switch_to_block(sameb);
        self.b.ins().brif(na, call, &[], yes, &[]);
        self.b.switch_to_block(diff);
        let anynum = self.b.ins().bor(na, nb);
        let numb = self.blk();
        let rest = self.blk();
        self.b.ins().brif(anynum, numb, &[], rest, &[]);
        self.b.switch_to_block(numb);
        let both = self.b.ins().band(na, nb);
        self.b.ins().brif(both, call, &[], no, &[]);
        self.b.switch_to_block(rest);
        let ba = self.tag_is(wa, T_BIG);
        let bb = self.tag_is(wb, T_BIG);
        let anybig = self.b.ins().bor(ba, bb);
        let r2 = self.blk();
        self.b.ins().brif(anybig, call, &[], r2, &[]);
        self.b.switch_to_block(r2);
        let sa = self.tag_is(wa, T_STR);
        let sb = self.tag_is(wb, T_STR);
        let bothstr = self.b.ins().band(sa, sb);
        let strb = self.blk();
        self.b.ins().brif(bothstr, strb, &[], no, &[]);
        self.b.switch_to_block(strb);
        let pa = self.mask_ptr(wa);
        let pb = self.mask_ptr(wb);
        let la = self.b.ins().load(types::I32, TRUSTED, pa, 8);
        let lb = self.b.ins().load(types::I32, TRUSTED, pb, 8);
        let leq = self.b.ins().icmp(IntCC::Equal, la, lb);
        let s2 = self.blk();
        self.b.ins().brif(leq, s2, &[], no, &[]);
        self.b.switch_to_block(s2);
        let ma = self.b.ins().load(types::I32, TRUSTED, pa, 12);
        let mb = self.b.ins().load(types::I32, TRUSTED, pb, 12);
        let m = self.b.ins().band(ma, mb);
        let atoms = self.b.ins().band_imm(m, 1);
        self.b.ins().brif(atoms, no, &[], call, &[]);
        for (blk, v) in [(yes, 1i64), (no, 0i64)] {
            self.b.switch_to_block(blk);
            self.drop_at(a);
            self.drop_at(b);
            let r = self.b.ins().iconst(types::I8, if neg { 1 - v } else { v });
            self.b.ins().jump(join, &[r.into()]);
        }
    }
}
