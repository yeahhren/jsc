use super::{Emitter, TRUSTED};
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, InstBuilder, Value};
use overture_engine::bytecode::Op;
use overture_engine::fast::{GC_KIND, GK_DICT, GK_LEX};

impl<'a, 'b> Emitter<'a, 'b> {
    fn sibling_get(&self, idx: u32) -> Option<usize> {
        let name = &self.code.strs[idx as usize];
        self.code.ops.iter().enumerate().position(|(q, o)| self.plan.depth[q] >= 0 && matches!(o, Op::GetGlobal(j) if self.code.strs[*j as usize] == *name))
    }

    pub(super) fn emit_setglobal(&mut self, idx: u32, src: Value) {
        let found = match self.layout {
            Some(l) if self.pure_self.is_none() => self.sibling_get(idx).map(|g| (l, g)),
            _ => None,
        };
        let Some((l, gpc)) = found else {
            self.helper_stmt("ov_f_setglobal", &[idx as i64], src, true);
            return;
        };
        let saved = self.cur_pc;
        self.cur_pc = gpc;
        let cache = self.site(false);
        self.cur_pc = saved;
        let slow = self.blk();
        let join = self.blk();
        let (ok, slot) = self.global_guard(cache);
        let c1 = self.blk();
        self.br(ok, c1, slow);
        self.b.switch_to_block(c1);
        let kind = self.b.ins().load(types::I32, TRUSTED, cache, GC_KIND);
        let lex = self.blk();
        let notlex = self.blk();
        let dict = self.blk();
        let is_lex = self.b.ins().icmp_imm(IntCC::Equal, kind, GK_LEX as i64);
        self.br(is_lex, lex, notlex);
        self.b.switch_to_block(notlex);
        let is_dict = self.b.ins().icmp_imm(IntCC::Equal, kind, GK_DICT as i64);
        self.br(is_dict, dict, slow);

        self.b.switch_to_block(lex);
        let vt = self.load_tag(slot);
        let w = self.b.ins().load(types::I64, TRUSTED, slot, 0);
        let live = self.b.ins().icmp_imm(IntCC::NotEqual, w, overture_engine::value::EMPTY_BITS as i64);
        let wl = self.blk();
        self.br(live, wl, slow);
        self.b.switch_to_block(wl);
        self.drop_known(slot, vt);
        self.copy_val(slot, src);
        self.store_tag(src, 0);
        self.b.ins().jump(join, &[]);

        self.b.switch_to_block(dict);
        let fl = self.b.ins().load(types::I8, TRUSTED, slot, l.prop_flags as i32);
        let wr = self.b.ins().band_imm(fl, overture_engine::property::WRITABLE as i64);
        let dvt = self.load_tag(slot);
        let data = self.b.ins().icmp_imm(IntCC::NotEqual, dvt, overture_engine::property::T_ACC as i64);
        let wr = self.b.ins().icmp_imm(IntCC::NotEqual, wr, 0);
        let both = self.b.ins().band(wr, data);
        let wd = self.blk();
        self.br(both, wd, slow);
        self.b.switch_to_block(wd);
        let vm = self.vm;
        let g = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_GLOBAL);
        let g = self.obj_ptr(g);
        self.gc_barrier(g);
        self.drop_known(slot, dvt);
        self.copy_val(slot, src);
        self.store_tag(src, 0);
        self.b.ins().jump(join, &[]);

        self.b.switch_to_block(slow);
        self.helper_stmt("ov_f_setglobal", &[idx as i64], src, true);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(join);
    }
}
