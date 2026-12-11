use super::{fast_sig, Emitter, TRUSTED, VSZ};
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{self, types, InstBuilder, StackSlotData, StackSlotKind, Value};
use overture_engine::layout::Layout;
use overture_engine::poly_ic::{ME_E, ME_KHASH, ME_KID, ME_OP, ME_SIZE, MEGA_MUL, MEGA_SHIFT, PK_ROT, SITE_KHASH, SITE_KID, SITE_MEGA, SITE_MTAB, ACC_GET, ACC_SET, ENT_CHAIN, ENT_DEPTH, ENT_HOLDER, ENT_IDX, ENT_KIND, ENT_P1, ENT_SET, ENT_SHAPE, ENT_SIZE, G_ABSENT, G_DATA, G_GETTER, H_FALSE, H_TRUE, PC_POLY, POLY_ENTS, SITE_ENTS, SITE_SAMPLING, S_DATA, S_SETTER};

impl<'a, 'b> Emitter<'a, 'b> {
    pub(super) fn poly_on(&self) -> bool {
        !self.compact && self.layout.is_some() && overture_base::options().opt_poly_inline
    }

    fn poly_find(&mut self, l: &Layout, a: Value, cache: Value, named: bool, miss: ir::Block) -> (Value, Value, Value) {
        let tag = self.load_tag(a);
        let isobj = self.tag_cmp(tag, 7);
        let c0 = self.blk();
        self.br(isobj, c0, miss);
        self.b.switch_to_block(c0);
        let o = self.load_obj(a);
        let nm = self.b.ins().load(types::I8, TRUSTED, o, if named { l.named } else { l.plain } as i32);
        let c1 = self.blk();
        self.br(nm, c1, miss);
        self.b.switch_to_block(c1);
        let ps = self.b.ins().load(types::I64, TRUSTED, cache, PC_POLY);
        let c2 = self.blk();
        self.br(ps, c2, miss);
        self.b.switch_to_block(c2);
        let smp = self.b.ins().load(types::I32, TRUSTED, ps, SITE_SAMPLING);
        let c3 = self.blk();
        self.br(smp, miss, c3);
        self.b.switch_to_block(c3);
        let sh = self.load_shape(o, l);
        let pk = self.b.ins().load(types::I64, TRUSTED, o, l.proto as i32);
        let lp = self.blk();
        self.b.append_block_param(lp, types::I64);
        let body = self.blk();
        let mega = self.blk();
        let fail = self.blk();
        self.b.append_block_param(fail, types::I64);
        let walk = self.blk();
        self.b.append_block_param(walk, types::I64);
        self.b.append_block_param(walk, types::I64);
        let found = self.blk();
        self.b.append_block_param(found, types::I64);
        self.b.append_block_param(found, types::I64);
        let zero = self.b.ins().iconst(types::I64, 0);
        self.b.ins().jump(lp, &[zero.into()]);
        self.b.switch_to_block(lp);
        let i = self.b.block_params(lp)[0];
        let end = self.b.ins().icmp_imm(IntCC::Equal, i, POLY_ENTS as i64);
        self.br(end, mega, body);
        self.b.switch_to_block(body);
        let off = self.b.ins().imul_imm(i, ENT_SIZE as i64);
        let e = self.b.ins().iadd(ps, off);
        let e = self.b.ins().iadd_imm_s(e, SITE_ENTS as i64);
        let s = self.b.ins().load(types::I64, TRUSTED, e, ENT_SHAPE);
        let eq = self.b.ins().icmp(IntCC::Equal, s, sh);
        self.b.ins().brif(eq, walk, &[e.into(), i.into()], fail, &[i.into()]);
        self.b.switch_to_block(fail);
        let fi = self.b.block_params(fail)[0];
        let i1 = self.b.ins().iadd_imm_s(fi, 1);
        let over = self.b.ins().icmp_imm(IntCC::UnsignedGreaterThan, i1, POLY_ENTS as i64);
        self.b.ins().brif(over, miss, &[], lp, &[i1.into()]);
        self.b.switch_to_block(mega);
        self.mega_probe(ps, sh, pk, if named { 0 } else { 1 }, walk, miss);
        self.b.switch_to_block(walk);
        let we = self.b.block_params(walk)[0];
        let wi = self.b.block_params(walk)[1];
        self.poly_holder(l, o, we, wi, fail, found);
        self.b.switch_to_block(found);
        let fe = self.b.block_params(found)[0];
        let fh = self.b.block_params(found)[1];
        (o, fe, fh)
    }

    fn poly_match(&mut self, l: &Layout, a: Value, cache: Value, named: bool, op: i64, miss: ir::Block) -> (Value, Value) {
        let tag = self.load_tag(a);
        let isobj = self.tag_cmp(tag, 7);
        let c0 = self.blk();
        self.br(isobj, c0, miss);
        self.b.switch_to_block(c0);
        let o = self.load_obj(a);
        let nm = self.b.ins().load(types::I8, TRUSTED, o, if named { l.named } else { l.plain } as i32);
        let c1 = self.blk();
        self.br(nm, c1, miss);
        self.b.switch_to_block(c1);
        let ps = self.b.ins().load(types::I64, TRUSTED, cache, PC_POLY);
        let c2 = self.blk();
        self.br(ps, c2, miss);
        self.b.switch_to_block(c2);
        let smp = self.b.ins().load(types::I32, TRUSTED, ps, SITE_SAMPLING);
        let c3 = self.blk();
        self.br(smp, miss, c3);
        self.b.switch_to_block(c3);
        let sh = self.load_shape(o, l);
        let pk = self.b.ins().load(types::I64, TRUSTED, o, l.proto as i32);
        let matched = self.blk();
        self.b.append_block_param(matched, types::I64);
        self.b.append_block_param(matched, types::I64);
        let mega = self.blk();
        for i in 0..POLY_ENTS {
            let e = self.b.ins().iadd_imm_s(ps, (SITE_ENTS + i as i32 * ENT_SIZE) as i64);
            let s = self.b.ins().load(types::I64, TRUSTED, e, ENT_SHAPE);
            let eq = self.b.ins().icmp(IntCC::Equal, s, sh);
            let next = if i + 1 == POLY_ENTS { mega } else { self.blk() };
            let ix = self.b.ins().iconst(types::I64, i as i64);
            self.b.ins().brif(eq, matched, &[e.into(), ix.into()], next, &[]);
            if i + 1 < POLY_ENTS {
                self.b.switch_to_block(next);
            }
        }
        self.b.switch_to_block(mega);
        self.mega_probe(ps, sh, pk, op, matched, miss);
        self.b.switch_to_block(matched);
        let e = self.b.block_params(matched)[0];
        (o, e)
    }

    fn mega_probe(&mut self, ps: Value, sh: Value, pk: Value, op: i64, walk: ir::Block, miss: ir::Block) {
        let on = self.b.ins().load(types::I8, TRUSTED, ps, SITE_MEGA);
        let kid = self.b.ins().load(types::I64, TRUSTED, ps, SITE_KID);
        let c0 = self.blk();
        let c1 = self.blk();
        self.br(on, c0, miss);
        self.b.switch_to_block(c0);
        self.br(kid, c1, miss);
        self.b.switch_to_block(c1);
        let kh = self.b.ins().load(types::I64, TRUSTED, ps, SITE_KHASH);
        let tab = self.b.ins().load(types::I64, TRUSTED, ps, SITE_MTAB);
        let s3 = self.b.ins().ushr_imm(sh, 3);
        let pr = self.b.ins().rotl_imm(pk, PK_ROT as i64);
        let s3 = self.b.ins().bxor(s3, pr);
        let r = self.b.ins().rotl_imm(kh, 17);
        let x = self.b.ins().bxor(s3, r);
        let x = self.b.ins().bxor_imm(x, op << 7);
        let m = self.b.ins().iconst(types::I64, MEGA_MUL as i64);
        let x = self.b.ins().imul(x, m);
        let idx = self.b.ins().ushr_imm(x, MEGA_SHIFT as i64);
        let off = self.b.ins().imul_imm(idx, ME_SIZE as i64);
        let me = self.b.ins().iadd(tab, off);
        let mop = self.b.ins().load(types::I8, TRUSTED, me, ME_OP);
        let mkh = self.b.ins().load(types::I64, TRUSTED, me, ME_KHASH);
        let mkid = self.b.ins().load(types::I64, TRUSTED, me, ME_KID);
        let e = self.b.ins().iadd_imm_s(me, ME_E as i64);
        let msh = self.b.ins().load(types::I64, TRUSTED, e, ENT_SHAPE);
        let a1 = self.b.ins().icmp_imm(IntCC::Equal, mop, op + 1);
        let a2 = self.b.ins().icmp(IntCC::Equal, mkh, kh);
        let a3 = self.b.ins().icmp(IntCC::Equal, mkid, kid);
        let a4 = self.b.ins().icmp(IntCC::Equal, msh, sh);
        let b1 = self.b.ins().band(a1, a2);
        let b2 = self.b.ins().band(a3, a4);
        let ok = self.b.ins().band(b1, b2);
        let last = self.b.ins().iconst(types::I64, POLY_ENTS as i64);
        self.b.ins().brif(ok, walk, &[e.into(), last.into()], miss, &[]);
    }

    fn poly_holder(&mut self, l: &Layout, o: Value, e: Value, i: Value, fail: ir::Block, found: ir::Block) {
        let d8 = self.b.ins().load(types::I8, TRUSTED, e, ENT_DEPTH);
        let depth = self.b.ins().uextend(types::I64, d8);
        let hdr = self.blk();
        self.b.append_block_param(hdr, types::I64);
        self.b.append_block_param(hdr, types::I64);
        let zero = self.b.ins().iconst(types::I64, 0);
        let deep = self.blk();
        self.b.ins().brif(depth, deep, &[], found, &[e.into(), o.into()]);
        self.b.switch_to_block(deep);
        let set = self.b.ins().load(types::I64, TRUSTED, e, ENT_SET);
        let armed = self.blk();
        let walk = self.blk();
        self.b.ins().brif(set, armed, &[], walk, &[]);
        self.b.switch_to_block(armed);
        let p = self.b.ins().load(types::I64, TRUSTED, o, l.proto as i32);
        let want = self.b.ins().load(types::I64, TRUSTED, e, ENT_P1);
        let same = self.b.ins().icmp(IntCC::Equal, p, want);
        let a1 = self.blk();
        self.b.ins().brif(same, a1, &[], fail, &[i.into()]);
        self.b.switch_to_block(a1);
        let hw = self.b.ins().load(types::I64, TRUSTED, e, ENT_HOLDER);
        let a2 = self.blk();
        self.b.ins().brif(hw, a2, &[], fail, &[i.into()]);
        self.b.switch_to_block(a2);
        let hp = self.obj_ptr(hw);
        self.b.ins().jump(found, &[e.into(), hp.into()]);
        self.b.switch_to_block(walk);
        self.b.ins().jump(hdr, &[o.into(), zero.into()]);
        self.b.switch_to_block(hdr);
        let cur = self.b.block_params(hdr)[0];
        let j = self.b.block_params(hdr)[1];
        let done = self.b.ins().icmp(IntCC::Equal, j, depth);
        let step = self.blk();
        self.b.ins().brif(done, found, &[e.into(), cur.into()], step, &[]);
        self.b.switch_to_block(step);
        let p = self.b.ins().load(types::I64, TRUSTED, cur, l.proto as i32);
        let s1 = self.blk();
        self.b.ins().brif(p, s1, &[], fail, &[i.into()]);
        self.b.switch_to_block(s1);
        let pp = self.obj_ptr(p);
        let nm = self.b.ins().load(types::I8, TRUSTED, pp, l.named as i32);
        let s2 = self.blk();
        self.b.ins().brif(nm, s2, &[], fail, &[i.into()]);
        self.b.switch_to_block(s2);
        let psh = self.load_shape(pp, l);
        let off = self.b.ins().ishl_imm(j, 3);
        let ea = self.b.ins().iadd(e, off);
        let want = self.b.ins().load(types::I64, TRUSTED, ea, ENT_CHAIN);
        let eq = self.b.ins().icmp(IntCC::Equal, psh, want);
        let j1 = self.b.ins().iadd_imm_s(j, 1);
        self.b.ins().brif(eq, hdr, &[pp.into(), j1.into()], fail, &[i.into()]);
    }

    fn poly_slot(&mut self, l: &Layout, holder: Value, e: Value) -> Value {
        let vp = self.b.ins().load(types::I64, TRUSTED, holder, l.vals_ptr as i32);
        let ix = self.b.ins().load(types::I32, TRUSTED, e, ENT_IDX);
        let ix = self.b.ins().uextend(types::I64, ix);
        let off = self.b.ins().imul_imm(ix, l.prop_size as i64);
        self.b.ins().iadd(vp, off)
    }

    pub(super) fn poly_get(&mut self, a: Value, dst: Value, cache: Value, hit: ir::Block, post: ir::Block, want_num: bool, miss: ir::Block) {
        let l = self.layout.unwrap();
        let (_o, e, holder) = self.poly_find(&l, a, cache, true, miss);
        let kind = self.b.ins().load(types::I8, TRUSTED, e, ENT_KIND);
        let slot = self.poly_slot(&l, holder, e);
        let isdata = self.b.ins().icmp_imm(IntCC::Equal, kind, G_DATA as i64);
        let data = self.blk();
        let acc = self.blk();
        self.br(isdata, data, acc);
        self.b.switch_to_block(data);
        let vt = self.load_tag(slot);
        if want_num {
            let isn = self.tag_cmp(vt, 3);
            let rd = self.blk();
            self.br(isn, rd, miss);
            self.b.switch_to_block(rd);
            let x = self.unbox_num(slot);
            self.b.ins().jump(hit, &[x.into()]);
        } else {
            let ok = self.value_ok_at(vt, slot);
            let rd = self.blk();
            self.br(ok, rd, miss);
            self.b.switch_to_block(rd);
            let w = self.b.ins().load(types::I64, TRUSTED, slot, 0);
            self.inc_if_heap(vt, w);
            self.b.ins().store(TRUSTED, w, dst, 0);
            self.b.ins().jump(hit, &[]);
        }
        self.b.switch_to_block(acc);
        let isget = self.b.ins().icmp_imm(IntCC::Equal, kind, G_GETTER as i64);
        let gb = self.blk();
        let nb = self.blk();
        self.br(isget, gb, nb);
        self.b.switch_to_block(nb);
        let isabs = self.b.ins().icmp_imm(IntCC::Equal, kind, G_ABSENT as i64);
        let ab = self.blk();
        self.br(isabs, ab, miss);
        self.b.switch_to_block(ab);
        if want_num {
            self.b.ins().jump(miss, &[]);
        } else {
            let hp = self.b.ins().load(types::I64, TRUSTED, holder, l.proto as i32);
            let ub = self.blk();
            self.br(hp, miss, ub);
            self.b.switch_to_block(ub);
            let u = self.b.ins().iconst(types::I64, overture_engine::value::UNDEFINED_BITS as i64);
            self.b.ins().store(TRUSTED, u, dst, 0);
            self.b.ins().jump(hit, &[]);
        }
        self.b.switch_to_block(gb);
        if !self.can_link() {
            self.b.ins().jump(miss, &[]);
            return;
        }
        let tmp = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 2 * VSZ as u32, 3));
        let ta = self.b.ins().stack_addr(types::I64, tmp, 0);
        self.copy_val(ta, a);
        let out = self.b.ins().iadd_imm_s(ta, VSZ as i64);
        self.accessor_call(slot, ACC_GET, ta, out, None, miss);
        let w = self.b.ins().load(types::I64, TRUSTED, out, 0);
        self.b.ins().store(TRUSTED, w, dst, 0);
        self.b.ins().jump(post, &[]);
    }

    pub(super) fn poly_has(&mut self, a: Value, cache: Value, hit: ir::Block, miss: ir::Block) {
        let l = self.layout.unwrap();
        let (o, e) = self.poly_match(&l, a, cache, true, 2, miss);
        let kind = self.b.ins().load(types::I8, TRUSTED, e, ENT_KIND);
        let ist = self.b.ins().icmp_imm(IntCC::Equal, kind, H_TRUE as i64);
        let isf = self.b.ins().icmp_imm(IntCC::Equal, kind, H_FALSE as i64);
        let d8 = self.b.ins().load(types::I8, TRUSTED, e, ENT_DEPTH);
        let shallow = self.b.ins().icmp_imm(IntCC::Equal, d8, 0);
        let own = self.b.ins().band(ist, shallow);
        let ownb = self.blk();
        let deep = self.blk();
        self.br(own, ownb, deep);
        self.b.switch_to_block(ownb);
        let one = self.b.ins().iconst(types::I8, 1);
        self.b.ins().jump(hit, &[one.into()]);
        self.b.switch_to_block(deep);
        let set = self.b.ins().load(types::I64, TRUSTED, e, ENT_SET);
        let armed = self.b.ins().icmp_imm(IntCC::NotEqual, set, 0);
        let anyk = self.b.ins().bor(ist, isf);
        let go = self.b.ins().band(armed, anyk);
        let c1 = self.blk();
        self.br(go, c1, miss);
        self.b.switch_to_block(c1);
        let p = self.b.ins().load(types::I64, TRUSTED, o, l.proto as i32);
        let want = self.b.ins().load(types::I64, TRUSTED, e, ENT_P1);
        let same = self.b.ins().icmp(IntCC::Equal, p, want);
        let c2 = self.blk();
        self.br(same, c2, miss);
        self.b.switch_to_block(c2);
        self.b.ins().jump(hit, &[ist.into()]);
    }

    fn value_ok_at(&mut self, vt: Value, slot: Value) -> Value {
        use overture_engine::value::*;
        let vm2 = self.b.ins().bor_imm(vt, (T_SYM ^ overture_engine::property::T_ACC) as i64);
        let ns = self.b.ins().icmp_imm(IntCC::NotEqual, vm2, overture_engine::property::T_ACC as i64);
        let w = self.load_word(slot);
        let k = self.b.ins().iconst(types::I64, EMPTY_BITS as i64);
        let ne = self.b.ins().icmp(IntCC::NotEqual, w, k);
        self.b.ins().band(ns, ne)
    }

    fn accessor_call(&mut self, slot: Value, which: i32, this: Value, out: Value, arg: Option<Value>, miss: ir::Block) {
        let vt = self.load_tag(slot);
        let isacc = self.b.ins().icmp_imm(IntCC::Equal, vt, overture_engine::property::T_ACC as i64);
        let c0 = self.blk();
        self.br(isacc, c0, miss);
        self.b.switch_to_block(c0);
        let w = self.b.ins().load(types::I64, TRUSTED, slot, 0);
        let ap = self.mask_ptr(w);
        let g = self.b.ins().load(types::I64, TRUSTED, ap, which);
        let c1 = self.blk();
        self.br(g, c1, miss);
        self.b.switch_to_block(c1);
        let t = self.closure_target(g, miss, false);
        let vm = self.vm;
        let depth = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_DEPTH);
        let max = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_MAX_DEPTH);
        let room = self.b.ins().icmp(IntCC::UnsignedLessThan, depth, max);
        let c2 = self.blk();
        self.br(room, c2, miss);
        self.b.switch_to_block(c2);
        let d1 = self.b.ins().iadd_imm_s(depth, 1);
        self.b.ins().store(TRUSTED, d1, vm, overture_engine::fast::VM_DEPTH);
        let cx = self.b.ins().stack_addr(types::I64, self.ctx_ss, 0);
        self.b.ins().store(TRUSTED, t.code, cx, 0);
        self.b.ins().store(TRUSTED, t.env, cx, 8);
        self.b.ins().store(TRUSTED, this, cx, 16);
        let keep = self.b.ins().iadd_imm_s(cx, 40);
        self.b.ins().store(TRUSTED, keep, cx, 24);
        let zero = self.b.ins().iconst(types::I64, 0);
        self.b.ins().store(TRUSTED, zero, cx, 32);
        self.b.ins().store(TRUSTED, g, cx, 40);
        let (args, argc) = match arg {
            Some(p) => (p, self.iconst32(1)),
            None => (out, self.iconst32(0)),
        };
        self.pre_call();
        let sig = self.b.import_signature(fast_sig(self.cc));
        let c = self.b.ins().call_indirect(sig, t.ff, &[vm, cx, args, argc, out]);
        let st = self.b.inst_results(c)[0];
        self.b.ins().store(TRUSTED, depth, vm, overture_engine::fast::VM_DEPTH);
        let err = self.blk();
        let okb = self.blk();
        self.b.ins().brif(st, err, &[], okb, &[]);
        self.b.switch_to_block(err);
        let exc = self.exc();
        self.copy_val(exc, out);
        self.store_tag(out, 0);
        if let Some(p) = arg {
            self.drop_at(p);
        }
        self.b.ins().jump(self.unwind, &[]);
        self.b.switch_to_block(okb);
    }

    pub(super) fn poly_set(&mut self, a: Value, ab: Value, vi: usize, cache: Value, stmt: bool, join: ir::Block, miss: ir::Block) {
        let l = self.layout.unwrap();
        let v = self.pos(vi);
        let (_o, e, holder) = self.poly_find(&l, ab, cache, false, miss);
        let kind = self.b.ins().load(types::I8, TRUSTED, e, ENT_KIND);
        let slot = self.poly_slot(&l, holder, e);
        let isdata = self.b.ins().icmp_imm(IntCC::Equal, kind, S_DATA as i64);
        let data = self.blk();
        let acc = self.blk();
        self.br(isdata, data, acc);
        self.b.switch_to_block(data);
        let d8 = self.b.ins().load(types::I8, TRUSTED, e, ENT_DEPTH);
        let own = self.b.ins().icmp_imm(IntCC::Equal, d8, 0);
        let d0 = self.blk();
        self.br(own, d0, miss);
        self.b.switch_to_block(d0);
        let vt = self.load_tag(slot);
        let isd = self.b.ins().icmp_imm(IntCC::NotEqual, vt, overture_engine::property::T_ACC as i64);
        let d1 = self.blk();
        self.br(isd, d1, miss);
        self.b.switch_to_block(d1);
        let fl = self.b.ins().load(types::I8, TRUSTED, slot, l.prop_flags as i32);
        let wr = self.b.ins().band_imm(fl, overture_engine::property::WRITABLE as i64);
        let d2 = self.blk();
        self.br(wr, d2, miss);
        self.b.switch_to_block(d2);
        self.drop_at(slot);
        let cell = self.load_obj(ab);
        self.gc_barrier(cell);
        self.copy_val(slot, v);
        self.store_tag(v, 0);
        if stmt {
            self.store_tag(a, 0);
        } else {
            self.copy_or_clone(a, slot);
        }
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(acc);
        let isset = self.b.ins().icmp_imm(IntCC::Equal, kind, S_SETTER as i64);
        let sb = self.blk();
        self.br(isset, sb, miss);
        self.b.switch_to_block(sb);
        if !self.can_link() {
            self.b.ins().jump(miss, &[]);
            return;
        }
        let tmp = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 2 * VSZ as u32, 3));
        let ta = self.b.ins().stack_addr(types::I64, tmp, 0);
        self.copy_val(ta, ab);
        let out = self.b.ins().iadd_imm_s(ta, VSZ as i64);
        self.accessor_call(slot, ACC_SET, ta, out, Some(v), miss);
        self.drop_at(out);
        if stmt {
            self.drop_at(v);
            self.store_tag(a, 0);
        } else {
            self.copy_val(a, v);
            self.store_tag(v, 0);
        }
        self.b.ins().jump(join, &[]);
    }
}
