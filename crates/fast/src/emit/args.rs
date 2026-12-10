use super::{Emitter, Opd, VSZ};
use crate::argelim::Use;
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{types, InstBuilder, Value};
use overture_engine::bytecode::Op;

impl<'a, 'b> Emitter<'a, 'b> {
    pub(super) fn argelim_op(&mut self, pc: usize) -> bool {
        let Some((u, from, rest)) = self.argelim.as_ref().and_then(|a| a.get(pc).map(|u| (u, a.from, a.rest))) else { return false };
        let op = &self.code.ops[pc];
        match (u, op) {
            (Use::Init, Op::CreateArguments) => {}
            (Use::Init, _) | (Use::SpreadSkip, Op::NewArray) | (Use::Elem(_), Op::GetVar(..)) | (Use::Apply(_), Op::GetVar(..)) => self.push_placeholder(),
            (Use::Store, _) => {
                self.stack.pop();
            }
            (Use::SpreadSkip, _) => {}
            (Use::Len, _) => {
                self.stack.pop();
                let n = self.frame_len(from);
                let x = self.b.ins().fcvt_from_uint(types::F64, n);
                self.stack.push(Opd::Num(x));
            }
            (Use::ElemAt, _) => self.frame_elem(from, rest),
            (Use::Spread(_), _) => self.frame_spread(from, rest),
            (Use::Apply(_), _) => self.frame_apply(),
            (Use::VecSkip, Op::VecLoop(k, t)) => {
                let (k, t) = (*k, *t);
                self.skip_vec(k, t);
            }
            _ => return false,
        }
        true
    }

    fn skip_vec(&mut self, k: u32, t: u32) {
        self.materialize_all();
        let n = self.stack.len();
        let m = (k & 0xff) as usize;
        let r = ((k >> 8) & 0xff) as usize;
        self.drop_range(n - m, n);
        let tb = self.target(t);
        self.b.ins().jump(tb, &[]);
        let dead = self.blk();
        self.b.switch_to_block(dead);
        self.stack.truncate(n - m);
        for _ in 0..r {
            self.stack.push(Opd::Mem);
        }
    }

    fn push_placeholder(&mut self) {
        let p = self.stack.len();
        self.stack.push(Opd::Mem);
        let d = self.pos(p);
        self.store_tag(d, 0);
    }

    fn frame_len(&mut self, from: u32) -> Value {
        let argc = self.argc;
        if from == 0 {
            return argc;
        }
        let f = self.iconst32(from as i64);
        let gt = self.b.ins().icmp(IntCC::UnsignedGreaterThan, argc, f);
        let d = self.b.ins().isub(argc, f);
        let z = self.iconst32(0);
        self.b.ins().select(gt, d, z)
    }

    fn materialize_frame(&mut self, dst: Value, from: u32, rest: bool) {
        let (vm, ctx, args, argc) = (self.vm, self.ctx, self.args, self.argc);
        if rest {
            let k = self.iconst32(from as i64);
            self.call("ov_f_restargs", &[vm, args, argc, k, dst]);
        } else {
            self.call("ov_f_createargs", &[vm, ctx, args, argc, dst]);
        }
    }

    fn frame_elem(&mut self, from: u32, rest: bool) {
        let n = self.stack.len();
        let base = n - 2;
        self.materialize(n - 1);
        let ia = self.pos(n - 1);
        let dst = self.pos(base);
        let slow = {
            self.cold_on();
            let b = self.blk();
            self.cold_off();
            b
        };
        let join = self.blk();
        let isn = self.tag_eq(ia, 3);
        let c1 = self.blk();
        self.br(isn, c1, slow);
        self.b.switch_to_block(c1);
        let x = self.unbox_num(ia);
        let i = self.b.ins().fcvt_to_sint_sat(types::I64, x);
        let back = self.b.ins().fcvt_from_sint(types::F64, i);
        let exact = self.b.ins().fcmp(FloatCC::Equal, x, back);
        let len = self.frame_len(from);
        let len = self.b.ins().uextend(types::I64, len);
        let inb = self.b.ins().icmp(IntCC::UnsignedLessThan, i, len);
        let ok = self.b.ins().band(exact, inb);
        let c2 = self.blk();
        self.br(ok, c2, slow);
        self.b.switch_to_block(c2);
        let k = self.b.ins().iadd_imm_s(i, from as i64);
        let off = self.b.ins().imul_imm(k, VSZ as i64);
        let src = self.b.ins().iadd(self.args, off);
        self.copy_or_clone(dst, src);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(slow);
        self.cold_on();
        self.materialize_frame(dst, from, rest);
        let (vm, exc) = (self.vm, self.exc());
        let st = self.call("ov_f_getelem", &[vm, dst, exc]).unwrap();
        self.check(st);
        self.b.ins().jump(join, &[]);
        self.cold_off();
        self.b.switch_to_block(join);
        self.stack.truncate(base);
        self.stack.push(Opd::Mem);
    }

    fn frame_spread(&mut self, from: u32, rest: bool) {
        let n = self.stack.len();
        let base = n - 3;
        for i in base..n {
            self.materialize(i);
        }
        let a = self.pos(base);
        let (vm, ctx, args, argc, exc) = (self.vm, self.ctx, self.args, self.argc, self.exc());
        let f = self.iconst32(from as i64);
        let r = self.iconst32(rest as i64);
        let st = self.call("ov_f_call_frame", &[vm, ctx, a, args, argc, f, r, exc]).unwrap();
        self.check(st);
        self.stack.truncate(base);
        self.stack.push(Opd::Mem);
    }

    fn frame_apply(&mut self) {
        let n = self.stack.len();
        let base = n - 4;
        for i in base..n {
            self.materialize(i);
        }
        let a = self.pos(base);
        let (vm, ctx, args, argc, exc) = (self.vm, self.ctx, self.args, self.argc, self.exc());
        let st = self.call("ov_f_apply_frame", &[vm, ctx, a, args, argc, exc]).unwrap();
        self.check(st);
        self.stack.truncate(base);
        self.stack.push(Opd::Mem);
    }
}
