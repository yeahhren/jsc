// Ported from JavaScriptCore bytecode/PolymorphicAccess.cpp and ftl/FTLLowerDFGToB3.cpp (compileMultiGetByOffset), BSD-2-Clause, Copyright Apple Inc.
use super::{LowerDfgToB3, LowerResult};
use crate::ssa::r6lower::output::{rarely, unsure, usually};
use overture_engine::poly_ic::{ENT_DEPTH, ENT_HOLDER, ENT_IDX, ENT_KIND, ENT_P1, ENT_SET, ENT_SHAPE, ENT_SIZE, G_ABSENT, G_DATA, MEGA_MUL, MEGA_SHIFT, ME_E, ME_KHASH, ME_KID, ME_OP, ME_SIZE, PC_POLY, PK_ROT, POLY_ENTS, SITE_ENTS, SITE_KHASH, SITE_KID, SITE_MEGA, SITE_MTAB, SITE_SAMPLING};
use overture_engine::fast::{VM_FORIN_HINT, VM_WORDS};
use overture_engine::gc::handle::{F_OLD, F_REMEMBERED};
use overture_engine::poly_ic::{Op, S_DATA, WE_E, WE_KW, WE_OP, WE_SIZE, WORD_BITS, WORD_MUL};
use overture_engine::value::{T_OBJ, T_STR, UNDEFINED_BITS};
use crate::ssa::ir::Kind;
use overture_r6::{BlockId as B3Block, Type, ValueId};

pub(super) fn site_is_poly(site: u64) -> bool {
    site != 0 && unsafe { *((site as usize + PC_POLY as usize) as *const usize) } != 0
}

impl<'a, 'g> LowerDfgToB3<'a, 'g> {
    fn rotl64(&mut self, x: ValueId, k: u32) -> ValueId {
        let hi = self.out.shl_imm(x, k as i32);
        let lo = self.out.l_shr_imm(x, (64 - k) as i32);
        self.out.bit_or(hi, lo)
    }

    fn object_shape(&mut self, o: ValueId) -> ValueId {
        let raw = self.load_field64(|f| f.shape, o);
        let dict = self.load_field64(|f| f.dict, o);
        let none = self.out.is_zero64(raw);
        let nd = self.out.is_zero64(dict);
        let empty = self.out.z_ext32(nd);
        self.out.select(none, empty, raw)
    }

    fn ic_load64(&mut self, base: ValueId, off: i32) -> ValueId {
        let p = self.out.address(self.out.heaps.inline_caches, base, off);
        self.out.load64(p)
    }

    fn ic_load32(&mut self, base: ValueId, off: i32) -> ValueId {
        let p = self.out.address(self.out.heaps.inline_caches, base, off);
        self.out.load32(p)
    }

    fn ic_load8(&mut self, base: ValueId, off: i32) -> ValueId {
        let p = self.out.address(self.out.heaps.inline_caches, base, off);
        self.out.load8_zero_ext32(p)
    }

    fn continue_if(&mut self, cond: ValueId, miss: B3Block) {
        let next = self.out.new_block();
        self.out.branch(cond, usually(next), rarely(miss));
        self.out.append_to(next);
    }

    fn mega_probe(&mut self, ps: ValueId, sh: ValueId, pk: ValueId, op: i64, ent: ValueId, matched: B3Block, miss: B3Block) {
        let on = self.ic_load8(ps, SITE_MEGA);
        self.continue_if(on, miss);
        let kid = self.ic_load64(ps, SITE_KID);
        let has_kid = self.out.not_zero64(kid);
        self.continue_if(has_kid, miss);
        let kh = self.ic_load64(ps, SITE_KHASH);
        let tab = self.ic_load64(ps, SITE_MTAB);
        let s3 = self.out.l_shr_imm(sh, 3);
        let pr = self.rotl64(pk, PK_ROT);
        let x = self.out.bit_xor(s3, pr);
        let r = self.rotl64(kh, 17);
        let x = self.out.bit_xor(x, r);
        let x = self.out.bit_xor_imm(x, op << 7);
        let m = self.out.const_int64(MEGA_MUL as i64);
        let x = self.out.mul(x, m);
        let idx = self.out.l_shr_imm(x, MEGA_SHIFT as i32);
        let size = self.out.const_int64(ME_SIZE as i64);
        let off = self.out.mul(idx, size);
        let me = self.out.add(tab, off);
        let mop = self.ic_load8(me, ME_OP);
        let mkh = self.ic_load64(me, ME_KHASH);
        let mkid = self.ic_load64(me, ME_KID);
        let e = self.out.add_imm(me, ME_E as i64);
        let msh = self.ic_load64(e, ENT_SHAPE);
        let a1 = self.out.equal_imm(mop, op + 1);
        let a2 = self.out.equal(mkh, kh);
        let a3 = self.out.equal(mkid, kid);
        let a4 = self.out.equal(msh, sh);
        let b1 = self.out.bit_and(a1, a2);
        let b2 = self.out.bit_and(a3, a4);
        let ok = self.out.bit_and(b1, b2);
        self.continue_if(ok, miss);
        self.out.upsilon(e, ent);
        self.out.jump(matched);
    }

    pub(super) fn poly_get_probe(&mut self, a: ValueId, site: u64, phi: ValueId, join: B3Block, miss: B3Block) -> LowerResult<()> {
        let l = self.object_layout()?;
        let is_obj = self.is_cell_with_tag(a, T_OBJ);
        self.continue_if(is_obj, miss);
        let o = self.mask_cell(a);
        let named = self.load_field8(|f| f.named, o);
        self.continue_if(named, miss);
        let cache = self.out.const_int_ptr(site as usize);
        let ps = self.ic_load64(cache, PC_POLY);
        let has_site = self.out.not_zero64(ps);
        self.continue_if(has_site, miss);
        let sampling = self.ic_load32(ps, SITE_SAMPLING);
        let idle = self.out.is_zero32(sampling);
        self.continue_if(idle, miss);
        let sh = self.object_shape(o);
        let pk = self.load_field64(|f| f.proto, o);
        let ent = self.out.detached_phi(Type::Int64);
        let matched = self.out.new_block();
        for i in 0..POLY_ENTS {
            let e = self.out.add_imm(ps, (SITE_ENTS + i as i32 * ENT_SIZE) as i64);
            let s = self.ic_load64(e, ENT_SHAPE);
            let eq = self.out.equal(s, sh);
            let hit = self.out.new_block();
            let next = self.out.new_block();
            self.out.branch(eq, unsure(hit), unsure(next));
            self.out.append_to(hit);
            self.out.upsilon(e, ent);
            self.out.jump(matched);
            self.out.append_to(next);
        }
        self.mega_probe(ps, sh, pk, 0, ent, matched, miss);
        self.out.append_to(matched);
        self.out.insert(ent);
        let holder = self.out.detached_phi(Type::Int64);
        let found = self.out.new_block();
        let deep = self.out.new_block();
        let shallow = self.out.new_block();
        let depth = self.ic_load8(ent, ENT_DEPTH);
        self.out.branch(depth, unsure(deep), unsure(shallow));
        self.out.append_to(shallow);
        self.out.upsilon(o, holder);
        self.out.jump(found);
        self.out.append_to(deep);
        let set = self.ic_load64(ent, ENT_SET);
        let armed = self.out.not_zero64(set);
        self.continue_if(armed, miss);
        let want = self.ic_load64(ent, ENT_P1);
        let same = self.out.equal(pk, want);
        self.continue_if(same, miss);
        let hw = self.ic_load64(ent, ENT_HOLDER);
        let live = self.out.not_zero64(hw);
        self.continue_if(live, miss);
        let hp = self.mask_cell(hw);
        self.out.upsilon(hp, holder);
        self.out.jump(found);
        self.out.append_to(found);
        self.out.insert(holder);
        let kind = self.ic_load8(ent, ENT_KIND);
        let data = self.out.new_block();
        let other = self.out.new_block();
        let is_data = self.out.equal_imm(kind, G_DATA as i64);
        self.out.branch(is_data, usually(data), rarely(other));
        self.out.append_to(data);
        let vp = self.load_field64(|f| f.vals_ptr, holder);
        let ix = self.ic_load32(ent, ENT_IDX);
        let ix = self.out.z_ext32(ix);
        let size = self.out.const_int64(l.prop_size as i64);
        let off = self.out.mul(ix, size);
        let slot = self.out.add(vp, off);
        let p = self.out.address(self.out.heaps.properties, slot, 0);
        let w = self.out.load64(p);
        let bad = self.is_unreadable_slot(w);
        let good = self.out.new_block();
        self.out.branch(bad, rarely(miss), usually(good));
        self.out.append_to(good);
        self.out.upsilon(w, phi);
        self.out.jump(join);
        self.out.append_to(other);
        let is_absent = self.out.equal_imm(kind, G_ABSENT as i64);
        self.continue_if(is_absent, miss);
        let hproto = self.load_field64(|f| f.proto, holder);
        let ends = self.out.is_zero64(hproto);
        self.continue_if(ends, miss);
        let u = self.out.const_int64(UNDEFINED_BITS as i64);
        self.out.upsilon(u, phi);
        self.out.jump(join);
        Ok(())
    }

    fn vm_load64(&mut self, off: i32) -> ValueId {
        let p = self.out.address(self.out.heaps.vm, self.vm, off);
        self.out.load64(p)
    }

    fn slot_at(&mut self, holder: ValueId, ix: ValueId) -> LowerResult<ValueId> {
        let l = self.object_layout()?;
        let vp = self.load_field64(|f| f.vals_ptr, holder);
        let size = self.out.const_int64(l.prop_size as i64);
        let off = self.out.mul(ix, size);
        Ok(self.out.add(vp, off))
    }

    fn word_slot(&mut self, o: ValueId, kw: ValueId, sh: ValueId, op: u8, kind: u8, miss: B3Block) -> LowerResult<ValueId> {
        let words = self.vm_load64(VM_WORDS);
        let ready = self.out.not_zero64(words);
        self.continue_if(ready, miss);
        let s3 = self.out.l_shr_imm(sh, 3);
        let k3 = self.out.l_shr_imm(kw, 3);
        let kr = self.rotl64(k3, 23);
        let x = self.out.bit_xor(s3, kr);
        let x = self.out.bit_xor_imm(x, (op as i64) << 9);
        let m = self.out.const_int64(WORD_MUL as i64);
        let h = self.out.mul(x, m);
        let ix = self.out.l_shr_imm(h, (64 - WORD_BITS) as i32);
        let size = self.out.const_int64(WE_SIZE as i64);
        let off = self.out.mul(ix, size);
        let e = self.out.add(words, off);
        let mop = self.ic_load8(e, WE_OP);
        let mkw = self.ic_load64(e, WE_KW);
        let msh = self.ic_load64(e, WE_E + ENT_SHAPE);
        let mdp = self.ic_load8(e, WE_E + ENT_DEPTH);
        let mkd = self.ic_load8(e, WE_E + ENT_KIND);
        let a1 = self.out.equal_imm(mop, op as i64 + 1);
        let a2 = self.out.equal(mkw, kw);
        let a3 = self.out.equal(msh, sh);
        let a4 = self.out.is_zero32(mdp);
        let a5 = self.out.equal_imm(mkd, kind as i64);
        let b1 = self.out.bit_and(a1, a2);
        let b2 = self.out.bit_and(a3, a4);
        let b3 = self.out.bit_and(b1, b2);
        let all = self.out.bit_and(b3, a5);
        self.continue_if(all, miss);
        let ix = self.ic_load32(e, WE_E + ENT_IDX);
        let ix = self.out.z_ext32(ix);
        self.slot_at(o, ix)
    }

    fn plain_object(&mut self, a: ValueId, miss: B3Block) -> ValueId {
        let is_obj = self.is_cell_with_tag(a, T_OBJ);
        self.continue_if(is_obj, miss);
        let o = self.mask_cell(a);
        let plain = self.load_field8(|f| f.plain, o);
        self.continue_if(plain, miss);
        o
    }

    pub(super) fn string_key_get(&mut self, a: ValueId, k: ValueId, phi: ValueId, join: B3Block, other: B3Block, miss: B3Block) -> LowerResult<()> {
        let is_str = self.is_cell_with_tag(k, T_STR);
        let keyed = self.out.new_block();
        self.out.branch(is_str, unsure(keyed), unsure(other));
        self.out.append_to(keyed);
        let o = self.plain_object(a, miss);
        let sh = self.object_shape(o);
        let slot = self.out.detached_phi(Type::Int64);
        let read = self.out.new_block();
        let words = self.out.new_block();
        let in_forin = self.graph.nodes.iter().any(|n| !n.dead && matches!(n.kind, Kind::ForInNext));
        if in_forin {
            let hk = self.vm_load64(VM_FORIN_HINT + 8);
            let hs = self.vm_load64(VM_FORIN_HINT);
            let keq = self.out.equal(k, hk);
            let seq = self.out.equal(sh, hs);
            let both = self.out.bit_and(keq, seq);
            let hinted = self.out.new_block();
            self.out.branch(both, usually(hinted), unsure(words));
            self.out.append_to(hinted);
            let ix = self.vm_load64(VM_FORIN_HINT + 16);
            let s = self.slot_at(o, ix)?;
            self.out.upsilon(s, slot);
            self.out.jump(read);
        } else {
            self.out.jump(words);
        }
        self.out.append_to(words);
        let s = self.word_slot(o, k, sh, Op::Get as u8, G_DATA, miss)?;
        self.out.upsilon(s, slot);
        self.out.jump(read);
        self.out.append_to(read);
        self.out.insert(slot);
        let p = self.out.address(self.out.heaps.properties, slot, 0);
        let w = self.out.load64(p);
        let bad = self.is_unreadable_slot(w);
        let good = self.out.new_block();
        self.out.branch(bad, rarely(miss), usually(good));
        self.out.append_to(good);
        self.out.upsilon(w, phi);
        self.out.jump(join);
        Ok(())
    }

    pub(super) fn string_key_put(&mut self, a: ValueId, k: ValueId, v: ValueId, value_plain: bool, phi: ValueId, join: B3Block, other: B3Block, miss: B3Block) -> LowerResult<()> {
        let is_str = self.is_cell_with_tag(k, T_STR);
        let keyed = self.out.new_block();
        self.out.branch(is_str, unsure(keyed), unsure(other));
        self.out.append_to(keyed);
        let o = self.plain_object(a, miss);
        let sh = self.object_shape(o);
        let slot = self.word_slot(o, k, sh, Op::Set as u8, S_DATA, miss)?;
        if !value_plain {
            let p = self.out.address(self.out.heaps.object, o, -12);
            let flags = self.out.load8_zero_ext32(p);
            let tracked = self.out.bit_and_imm(flags, (F_OLD | F_REMEMBERED) as i64);
            let barrier = self.out.new_block();
            let done = self.out.new_block();
            self.out.branch(tracked, rarely(barrier), usually(done));
            self.out.append_to(barrier);
            self.call_helper("ov_f_barrier", &[o])?;
            self.out.jump(done);
            self.out.append_to(done);
        }
        let p = self.out.address(self.out.heaps.properties, slot, 0);
        self.out.store64(v, p);
        self.out.upsilon(v, phi);
        self.out.jump(join);
        Ok(())
    }
}
