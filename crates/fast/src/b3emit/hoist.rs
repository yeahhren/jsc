use super::{Emitter, Opd};
use crate::b3emit::cl::ir::{types, InstBuilder};
use crate::b3emit::cl::frontend::Variable;
use overture_engine::bytecode::Op;

#[derive(Clone, Copy)]
pub(super) struct HasMemo {
    pub valid: Variable,
    pub res: Variable,
}

const MAX_HAS_MEMOS: usize = 32;

impl<'a, 'b> Emitter<'a, 'b> {
    fn has_site_local(&self, p: usize) -> Option<(usize, u32)> {
        let Op::HasProp(idx) = self.code.ops.get(p)? else { return None };
        let Op::GetVar(h, s) = self.code.ops.get(p.checked_sub(1)?)? else { return None };
        let l = self.local_index(p - 1, *h, *s).ok()?;
        (self.mem_of[l].is_some() && self.var_s[l].is_none()).then_some((l, *idx))
    }

    fn assigned_in(&self, l: usize, h: usize, j: usize) -> bool {
        (h..=j).any(|q| match &self.code.ops[q] {
            Op::SetVar(hh, s) | Op::InitVar(hh, s) => self.local_index(q, *hh, *s) == Ok(l),
            _ => false,
        })
    }

    pub(super) fn declare_has_memos(&mut self) {
        if !self.spec {
            return;
        }
        let n = self.code.ops.len();
        let z8 = self.b.ins().iconst(types::I8, 0);
        for p in 0..n {
            if self.plan.depth[p] < 0 || self.hmemo.len() >= MAX_HAS_MEMOS {
                continue;
            }
            let Some(k) = self.has_site_local(p) else { continue };
            if self.hmemo.contains_key(&k) {
                continue;
            }
            let m = HasMemo { valid: self.b.declare_var(types::I8), res: self.b.declare_var(types::I8) };
            self.b.def_var(m.valid, z8);
            self.b.def_var(m.res, z8);
            self.hmemo.insert(k, m);
        }
        if self.hmemo.is_empty() {
            return;
        }
        for j in 0..n {
            if self.plan.depth[j] < 0 {
                continue;
            }
            if let Op::Jump(t) = self.code.ops[j] {
                let t = t as usize;
                if t <= j {
                    let e = self.loop_latch.entry(t).or_insert(j);
                    *e = (*e).max(j);
                }
            }
        }
    }

    pub(super) fn emit_has_memo(&mut self, idx: u32, i: usize, m: HasMemo) {
        let valid = self.b.use_var(m.valid);
        let hit = self.blk();
        let miss = self.blk();
        let join = self.blk();
        self.b.append_block_param(join, types::I8);
        self.br(valid, hit, miss);
        self.b.switch_to_block(hit);
        let r = self.b.use_var(m.res);
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(miss);
        self.materialize(i);
        self.emit_has(Some(idx), i, Some(m));
        let Some(Opd::Bool(v)) = self.stack.last().copied() else { unreachable!() };
        self.b.ins().jump(join, &[v.into()]);
        self.b.switch_to_block(join);
        let v = self.b.block_params(join)[0];
        self.stack.truncate(i);
        self.stack.push(Opd::Bool(v));
    }

    pub(super) fn preheader(&mut self, h: usize) {
        if self.hmemo.is_empty() {
            return;
        }
        let Some(j) = self.loop_latch.get(&h).copied() else { return };
        let mut sites: Vec<(usize, usize, HasMemo)> = Vec::new();
        for p in h..=j {
            if self.plan.depth[p] < 0 {
                continue;
            }
            let Some(k) = self.has_site_local(p) else { continue };
            let Some(m) = self.hmemo.get(&k).copied() else { continue };
            if sites.iter().any(|s| s.1 == k.0 && s.2.valid == m.valid) || self.assigned_in(k.0, h, j) {
                continue;
            }
            sites.push((p, k.0, m));
        }
        for (p, l, m) in sites {
            let a = self.mem_local(l);
            let saved = self.cur_pc;
            self.cur_pc = p;
            let cache = self.prop_site();
            let (cold, own_only, _) = self.has_cold();
            self.cur_pc = saved;
            if cold {
                continue;
            }
            let hit = self.blk();
            self.b.append_block_param(hit, types::I8);
            let done = self.blk();
            self.has_probe(a, None, cache, hit, done, own_only);
            self.b.switch_to_block(hit);
            let r = self.b.block_params(hit)[0];
            let one = self.b.ins().iconst(types::I8, 1);
            self.b.def_var(m.valid, one);
            self.b.def_var(m.res, r);
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(done);
        }
    }
}
