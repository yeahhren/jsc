use super::{Emitter, Opd, TRUSTED};
use crate::b3emit::cl::frontend::Variable;
use crate::b3emit::cl::ir::condcodes::IntCC;
use crate::b3emit::cl::ir::{types, InstBuilder};

impl<'a, 'b> Emitter<'a, 'b> {
    fn forin_var(&mut self, i: usize) -> Variable {
        match self.forin_vars.get(&i) {
            Some(v) => *v,
            None => {
                let v = self.b.declare_var(types::I64);
                self.forin_vars.insert(i, v);
                v
            }
        }
    }

    pub(super) fn emit_forin_start(&mut self) {
        let n = self.stack.len();
        self.materialize(n - 1);
        let a = self.pos(n - 1);
        let (vm, exc) = (self.vm, self.exc());
        let tracked = self.layout.is_some() && !self.resumable;
        if tracked && overture_base::options().b3_forin_enum {
            let sp = self.call("ov_f_forin_fast", &[vm, a]).unwrap();
            let gen = self.blk();
            let ok = self.blk();
            let join = self.blk();
            let p = self.b.append_block_param(join, types::I64);
            self.b.ins().brif(sp, join, &[sp.into()], gen, &[]);
            self.b.switch_to_block(gen);
            let st = self.call("ov_f_forin_start", &[vm, a, exc]).unwrap();
            self.b.ins().brif(st, self.unwind, &[], ok, &[]);
            self.b.switch_to_block(ok);
            let z = self.b.ins().iconst(types::I64, 0);
            self.b.ins().jump(join, &[z.into()]);
            self.b.switch_to_block(join);
            self.stack[n - 1] = Opd::Mem;
            let v = self.forin_var(n - 1);
            self.b.def_var(v, p);
            return;
        }
        let st = self.call("ov_f_forin_start", &[vm, a, exc]).unwrap();
        let cont = self.blk();
        self.b.ins().brif(st, self.unwind, &[], cont, &[]);
        self.b.switch_to_block(cont);
        self.stack[n - 1] = Opd::Mem;
        if tracked {
            let sp = self.call("ov_f_forin_state", &[a]).unwrap();
            let v = self.forin_var(n - 1);
            self.b.def_var(v, sp);
        }
    }

    pub(super) fn emit_forin_next(&mut self, t: u32) {
        self.materialize_all();
        let n = self.stack.len();
        let it = self.pos(n - 1);
        let dst = self.pos(n);
        let (vm, exc) = (self.vm, self.exc());
        let slow = self.blk();
        let fin = self.blk();
        let en = overture_base::options().b3_forin_enum;
        if let (Some(v), Some(l)) = (self.forin_vars.get(&(n - 1)).copied(), self.layout) {
            use overture_engine::fast::{FI_HSHAPE, FI_INDEX, FI_KEYS, FI_LEN, FI_OBJ, FI_SHAPE, FI_SLOTS, VM_FORIN_HINT};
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
            let end = if en { self.blk() } else { slow };
            self.br(more, c2, end);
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
            self.b.ins().store(TRUSTED, kw, dst, 0);
            let (hs, slot) = if en {
                let tp = self.b.ins().load(types::I64, TRUSTED, sp, FI_SLOTS);
                let so = self.b.ins().ishl_imm(idx, 2);
                let sa = self.b.ins().iadd(tp, so);
                let s32 = self.b.ins().load(types::I32, TRUSTED, sa, 0);
                (want, self.b.ins().uextend(types::I64, s32))
            } else {
                (self.b.ins().load(types::I64, TRUSTED, sp, FI_HSHAPE), idx)
            };
            self.b.ins().store(TRUSTED, hs, vm, VM_FORIN_HINT);
            self.b.ins().store(TRUSTED, kw, vm, VM_FORIN_HINT + 8);
            self.b.ins().store(TRUSTED, slot, vm, VM_FORIN_HINT + 16);
            self.b.ins().jump(fin, &[]);
            if en {
                self.b.switch_to_block(end);
                self.call("ov_f_forin_end", &[vm, it]);
                let tb = self.target(t);
                self.b.ins().jump(tb, &[]);
            }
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
        let tb = self.target(t);
        self.b.ins().jump(tb, &[]);
        self.b.switch_to_block(cont);
        self.b.ins().jump(fin, &[]);
        self.b.switch_to_block(fin);
        self.stack.push(Opd::Mem);
    }
}
