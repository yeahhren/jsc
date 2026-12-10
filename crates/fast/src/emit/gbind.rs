use super::{Emitter, Pool, TRUSTED};
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, InstBuilder, Value};
use overture_engine::bytecode::Op;
use overture_engine::fast::{GC_KIND, GK_DICT, GK_LEX};

impl<'a, 'b> Emitter<'a, 'b> {
    fn sibling_get(&self, idx: u32) -> Option<usize> {
        let name = &self.code.strs[idx as usize];
        self.code.ops.iter().enumerate().position(|(q, o)| self.plan.depth[q] >= 0 && matches!(o, Op::GetGlobal(j) if self.code.strs[*j as usize] == *name))
    }

    fn write_site(&mut self) -> Option<Value> {
        let pc = self.cur_pc;
        let k = crate::write_globals(self.code).iter().position(|&q| q == pc)?;
        let rank = self.code.ops.iter().filter(|o| matches!(o, Op::GetGlobal(_))).count() + k;
        let s = match self.global_sites.as_ref() {
            Some(p @ Pool::Packed(..)) => p.at(rank, "cache"),
            Some(p @ Pool::Addrs(v)) if rank < v.len() => p.at(rank, "cache"),
            Some(_) => return None,
            None => super::Site::Addr(overture_engine::fast::new_global_cache() as i64),
        };
        Some(self.site_value(s))
    }

    pub(super) fn emit_setglobal(&mut self, idx: u32, src: Value) {
        let Some(l) = self.layout.filter(|_| self.pure_self.is_none()) else {
            self.helper_stmt("ov_f_setglobal", &[idx as i64], src, true);
            return;
        };
        let (cache, own) = match self.sibling_get(idx) {
            Some(gpc) => {
                let saved = self.cur_pc;
                self.cur_pc = gpc;
                let c = self.site(false);
                self.cur_pc = saved;
                (c, false)
            }
            None => match self.write_site() {
                Some(c) => (c, true),
                None => {
                    self.helper_stmt("ov_f_setglobal", &[idx as i64], src, true);
                    return;
                }
            },
        };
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
        if own {
            let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
            let iv = self.iconst32(idx as i64);
            let st = self.call("ov_f_setglobal_cached", &[vm, ctx, iv, src, exc, cache]).unwrap();
            self.check(st);
        } else {
            self.helper_stmt("ov_f_setglobal", &[idx as i64], src, true);
        }
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(join);
    }
}
