use super::{Emitter, TRUSTED};
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, InstBuilder, Value};
use overture_engine::env::{env_inline_info, EnvInline};
use overture_engine::gc::handle::{HEADER, K_ENV, T_ENV, TAG_SHIFT};
use overture_engine::value::{EMPTY_BITS, UNDEFINED_BITS};

const MAX_INLINE_ENV: usize = 64;
const MAX_INLINE_COPY: usize = 16;

impl<'a, 'b> Emitter<'a, 'b> {
    fn env_inline(&self) -> Option<EnvInline> {
        self.layout?;
        self.alloc.gv?;
        if !overture_base::options().opt_inline_alloc {
            return None;
        }
        env_inline_info()
    }

    fn env_alloc_raw(&mut self, ei: &EnvInline, n: usize, rc: Value, parent: Value) -> (Value, Value) {
        let t = &ei.t;
        let total = HEADER + t.words as usize * 8 + n * 8;
        let q = self.alloc_cell(K_ENV, total);
        let zero = self.b.ins().iconst(types::I64, 0);
        for w in 0..t.words {
            let off = w * 8;
            if off == t.vars_ptr || off == t.vars_lencap || off == t.layout || off == t.parent {
                continue;
            }
            self.b.ins().store(TRUSTED, zero, q, off as i32);
        }
        let inl = self.b.ins().iadd_imm_s(q, t.inline as i64);
        self.b.ins().store(TRUSTED, inl, q, t.vars_ptr as i32);
        let lc = self.b.ins().iconst(types::I64, (n as i64) | ((n as i64) << 32));
        self.b.ins().store(TRUSTED, lc, q, t.vars_lencap as i32);
        let sc = self.b.ins().load(types::I64, TRUSTED, rc, 0);
        let sc1 = self.b.ins().iadd_imm_s(sc, 1);
        self.b.ins().store(TRUSTED, sc1, rc, 0);
        self.b.ins().store(TRUSTED, rc, q, t.layout as i32);
        self.b.ins().store(TRUSTED, parent, q, t.parent as i32);
        (q, inl)
    }

    fn env_word_of(&mut self, q: Value) -> Value {
        self.b.ins().bor_imm_s(q, (T_ENV << TAG_SHIFT) as i64)
    }

    fn publish_env(&mut self, w: Value) {
        let out = self.b.ins().stack_addr(types::I64, self.env_ss, 0);
        self.b.ins().store(TRUSTED, w, out, 0);
    }

    fn code_ptr(&mut self) -> Value {
        let ctx = self.ctx;
        self.b.ins().load(types::I64, TRUSTED, ctx, 0)
    }

    fn fill_tdz(&mut self, inl: Value, tdz: &[bool]) {
        let e = self.b.ins().iconst(types::I64, EMPTY_BITS as i64);
        let u = self.b.ins().iconst(types::I64, UNDEFINED_BITS as i64);
        for (i, t) in tdz.iter().enumerate() {
            self.b.ins().store(TRUSTED, if *t { e } else { u }, inl, (i * 8) as i32);
        }
    }

    pub(super) fn inline_env_push(&mut self, l: u32) -> bool {
        let Some(ei) = self.env_inline() else { return false };
        let tdz = self.code.layouts[l as usize].tdz.clone();
        if tdz.len() > MAX_INLINE_ENV {
            return false;
        }
        let code = self.code_ptr();
        let lp = self.b.ins().load(types::I64, TRUSTED, code, ei.code_layouts as i32);
        let rc = self.b.ins().load(types::I64, TRUSTED, lp, (l as i64 * 8) as i32);
        let cur = self.b.use_var(self.cur_env);
        let (q, inl) = self.env_alloc_raw(&ei, tdz.len(), rc, cur);
        self.fill_tdz(inl, &tdz);
        let w = self.env_word_of(q);
        self.publish_env(w);
        self.b.def_var(self.cur_env, w);
        true
    }

    pub(super) fn inline_env_pop(&mut self) -> bool {
        let Some(l) = self.layout else { return false };
        let cur = self.b.use_var(self.cur_env);
        let p = self.obj_ptr(cur);
        let e = self.b.ins().load(types::I64, TRUSTED, p, l.env_parent as i32);
        self.b.def_var(self.cur_env, e);
        true
    }

    pub(super) fn inline_env_enter(&mut self) -> bool {
        let c = self.code;
        if c.this_slot.is_some() || c.new_target_slot.is_some() || c.func_slot.is_some() || c.self_slot.is_some() || c.home_slot.is_some() {
            return false;
        }
        let Some(ei) = self.env_inline() else { return false };
        let tdz = c.fn_layout.tdz.clone();
        if tdz.len() > MAX_INLINE_ENV {
            return false;
        }
        let code = self.code_ptr();
        let rc = self.b.ins().load(types::I64, TRUSTED, code, ei.code_fn_layout as i32);
        let ctx = self.ctx;
        let ep = self.b.ins().load(types::I64, TRUSTED, ctx, 8);
        let parent = self.b.ins().load(types::I64, TRUSTED, ep, 0);
        let (q, inl) = self.env_alloc_raw(&ei, tdz.len(), rc, parent);
        self.fill_tdz(inl, &tdz);
        let w = self.env_word_of(q);
        self.publish_env(w);
        self.b.def_var(self.cur_env, w);
        true
    }

    pub(super) fn inline_env_copy(&mut self, pc: usize) -> bool {
        let Some(ei) = self.env_inline() else { return false };
        let Some(&sid) = self.plan.scopes[pc].last() else { return false };
        let n = if sid == crate::plan::FN_SID {
            self.code.fn_layout.tdz.len()
        } else {
            match &self.code.ops[sid] {
                overture_engine::bytecode::Op::PushScope(l) => self.code.layouts[*l as usize].tdz.len(),
                _ => return false,
            }
        };
        if n == 0 || n > MAX_INLINE_COPY {
            return false;
        }
        let t = ei.t;
        let cur = self.b.use_var(self.cur_env);
        let src = self.obj_ptr(cur);
        let slow = self.blk();
        let fast = self.blk();
        let join = self.blk();
        let r = self.b.append_block_param(join, types::I64);
        let lc = self.b.ins().load(types::I64, TRUSTED, src, t.vars_lencap as i32);
        let want = (n as i64) | ((n as i64) << 32);
        let okn = self.b.ins().icmp_imm_s(IntCC::Equal, lc, want);
        let vp = self.b.ins().load(types::I64, TRUSTED, src, t.vars_ptr as i32);
        let inl0 = self.b.ins().iadd_imm_s(src, t.inline as i64);
        let okp = self.b.ins().icmp(IntCC::Equal, vp, inl0);
        let ok = self.b.ins().band(okn, okp);
        self.br(ok, fast, slow);
        self.b.switch_to_block(fast);
        let rc = self.b.ins().load(types::I64, TRUSTED, src, t.layout as i32);
        let parent = self.b.ins().load(types::I64, TRUSTED, src, t.parent as i32);
        let (q, inl) = self.env_alloc_raw(&ei, n, rc, parent);
        for i in 0..n {
            let off = (i * 8) as i32;
            let w = self.b.ins().load(types::I64, TRUSTED, vp, off);
            let tag = self.b.ins().ushr_imm_s(w, TAG_SHIFT as i64);
            self.inc_if_heap(tag, w);
            self.b.ins().store(TRUSTED, w, inl, off);
        }
        let w = self.env_word_of(q);
        self.publish_env(w);
        self.b.ins().jump(join, &[w.into()]);
        self.b.switch_to_block(slow);
        self.b.set_cold_block(slow);
        let out = self.b.ins().stack_addr(types::I64, self.env_ss, 0);
        self.call("ov_f_env_copy", &[cur, out]);
        let e = self.b.ins().load(types::I64, TRUSTED, out, 0);
        self.b.ins().jump(join, &[e.into()]);
        self.b.switch_to_block(join);
        self.b.def_var(self.cur_env, r);
        true
    }
}
