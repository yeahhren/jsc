use super::{Lower, T};
use crate::ssa::ir::*;
use crate::PolyEnt;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{self, types, InstBuilder, Value};
use overture_engine::fast_ic::{KIND_HAS_ABSENT, KIND_HAS_OWN, KIND_HAS_PROTO, KIND_OWN_READ, KIND_OWN_WRITE, KIND_PROTO_READ, PC_H2};
use overture_engine::layout::Layout as Layout2;
use overture_engine::poly_ic::{ENT_DEPTH, ENT_HOLDER, ENT_IDX, ENT_KIND, ENT_P1, ENT_SET, ENT_SHAPE, ENT_SIZE, G_DATA, H_FALSE, H_TRUE, MEGA_MUL, MEGA_SHIFT, ME_E, ME_KHASH, ME_KID, ME_OP, ME_SIZE, PC_POLY, PK_ROT, POLY_ENTS, SITE_ENTS, SITE_KHASH, SITE_KID, SITE_MEGA, SITE_MTAB, SITE_SAMPLING, S_DATA};
use overture_engine::property::{T_ACC, WRITABLE};
use overture_engine::value::{EMPTY_BITS, TAG_SHIFT, T_BOOL, T_OBJ};

pub const MAX_ARMS: usize = POLY_ENTS;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Via {
    Own,
    Armed { addr: usize, p1: usize, holder: usize },
    Proto { holder: usize, hshape: usize },
    CacheProto,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Arm {
    pub shape: usize,
    pub idx: u32,
    pub via: Via,
    pub yes: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Get,
    Set,
    Has,
}

fn mono_arm(op: Access, c: &crate::IcSnap) -> Option<Arm> {
    if c.shape == 0 {
        return None;
    }
    let k = c.kind;
    let a = |via, yes| Some(Arm { shape: c.shape, idx: c.idx, via, yes });
    match op {
        Access::Get if k == KIND_OWN_READ => a(Via::Own, true),
        Access::Get if k == KIND_PROTO_READ && c.holder != 0 => a(Via::Proto { holder: c.holder, hshape: c.hshape }, true),
        Access::Set if k == KIND_OWN_WRITE => a(Via::Own, true),
        Access::Has if k == KIND_HAS_OWN => a(Via::Own, true),
        Access::Has if k == KIND_HAS_PROTO || k == KIND_HAS_ABSENT => a(Via::CacheProto, k == KIND_HAS_PROTO),
        _ => None,
    }
}

fn ent_arm(op: Access, e: &PolyEnt) -> Option<Arm> {
    if e.shape == 0 {
        return None;
    }
    let armed = Via::Armed { addr: e.addr, p1: e.p1, holder: e.holder };
    let a = |via, yes| Some(Arm { shape: e.shape, idx: e.idx, via, yes });
    match op {
        Access::Get if e.kind == G_DATA && e.depth == 0 => a(Via::Own, true),
        Access::Get if e.kind == G_DATA && e.armed && e.holder != 0 => a(armed, true),
        Access::Set if e.kind == S_DATA && e.depth == 0 => a(Via::Own, true),
        Access::Has if e.kind == H_TRUE && e.depth == 0 => a(Via::Own, true),
        Access::Has if (e.kind == H_TRUE || e.kind == H_FALSE) && e.armed => a(armed, e.kind == H_TRUE),
        _ => None,
    }
}

pub fn arms(op: Access, mono: Option<crate::IcSnap>, poly: Option<&crate::PolySnap>) -> Vec<Arm> {
    if poly.is_some_and(|p| p.mega) || !overture_base::options().opt_poly_inline {
        return Vec::new();
    }
    let mut v: Vec<Arm> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut add = |a: Option<Arm>| {
        if let Some(a) = a.filter(|a| seen.insert((a.shape, a.via))) {
            v.push(a);
        }
    };
    if let Some(c) = mono.filter(|c| c.shape != 0) {
        add(mono_arm(op, &c));
    }
    if let Some(p) = poly {
        for e in &p.ents {
            add(ent_arm(op, e));
        }
    }
    v.truncate(MAX_ARMS);
    v
}

pub fn shape_count(mono: Option<crate::IcSnap>, poly: Option<&crate::PolySnap>) -> usize {
    let mut seen = std::collections::HashSet::new();
    if let Some(c) = mono.filter(|c| c.shape != 0 && c.kind != 0) {
        seen.insert((c.shape, 0));
    }
    if let Some(p) = poly {
        if p.mega {
            return usize::MAX;
        }
        for e in &p.ents {
            seen.insert((e.shape, if e.depth == 0 { 0 } else { e.p1 }));
        }
    }
    seen.len()
}

pub fn arms_mono(op: Access, mono: Option<crate::IcSnap>) -> Vec<Arm> {
    mono.and_then(|c| mono_arm(op, &c)).into_iter().collect()
}

impl<'a, 'b> Lower<'a, 'b> {
    fn site_arms(&self, op: Access, site: u64) -> Vec<Arm> {
        if site == 0 {
            return Vec::new();
        }
        let mono = self.fb.peek_prop(site as usize);
        let poly = self.fb.poly(site as usize);
        if shape_count(mono, poly) < 2 {
            return Vec::new();
        }
        arms(op, mono, poly)
    }

    pub(super) fn poly_get_arms(&self, site: u64) -> Vec<Arm> {
        self.site_arms(Access::Get, site)
    }

    pub(super) fn poly_set_arms(&self, site: u64) -> Vec<Arm> {
        self.site_arms(Access::Set, site)
    }

    pub(super) fn poly_has_arms(&self, site: u64) -> Vec<Arm> {
        self.site_arms(Access::Has, site)
    }

    fn obj_head(&mut self, l: &Layout2, a: Value, slow: ir::Block, named: bool) -> (Value, Value) {
        let isobj = self.tag_is(a, T_OBJ);
        self.brto(isobj, slow);
        let o = self.obj_ptr(a);
        let fl = self.b.ins().load(types::I8, self.meta, o, if named { l.named } else { l.plain } as i32);
        self.brto(fl, slow);
        let raw = self.b.ins().load(types::I64, self.meta, o, l.shape as i32);
        let d = self.b.ins().load(types::I64, self.meta, o, l.dict as i32);
        let z = self.b.ins().icmp_imm(IntCC::Equal, raw, 0);
        let nd = self.b.ins().icmp_imm(IntCC::Equal, d, 0);
        let empty = self.b.ins().uextend(types::I64, nd);
        let sh = self.b.ins().select(z, empty, raw);
        (o, sh)
    }

    pub(super) fn poly_site(&self, site: u64) -> bool {
        site != 0 && overture_base::options().opt_poly_inline && shape_count(self.fb.peek_prop(site as usize), self.fb.poly(site as usize)) > 1
    }

    fn dyn_find(&mut self, o: Value, raw: Value, site: u64, op: i64, miss: ir::Block) -> Value {
        let small = self.b.ins().icmp_imm(IntCC::Equal, raw, 0);
        let c0 = self.b.create_block();
        self.b.ins().brif(small, miss, &[], c0, &[]);
        self.b.switch_to_block(c0);
        let cache = self.i64c(site as i64);
        let ps = self.b.ins().load(types::I64, T, cache, PC_POLY);
        self.brto(ps, miss);
        let smp = self.b.ins().load(types::I32, T, ps, SITE_SAMPLING);
        let c1 = self.b.create_block();
        self.b.ins().brif(smp, miss, &[], c1, &[]);
        self.b.switch_to_block(c1);
        let found = self.b.create_block();
        self.b.append_block_param(found, types::I64);
        let mega = self.b.create_block();
        for i in 0..POLY_ENTS {
            let e = self.b.ins().iadd_imm(ps, (SITE_ENTS + i as i32 * ENT_SIZE) as i64);
            let sh = self.b.ins().load(types::I64, T, e, ENT_SHAPE);
            let eq = self.b.ins().icmp(IntCC::Equal, sh, raw);
            let next = if i + 1 == POLY_ENTS { mega } else { self.b.create_block() };
            self.b.ins().brif(eq, found, &[e.into()], next, &[]);
            if i + 1 < POLY_ENTS {
                self.b.switch_to_block(next);
            }
        }
        self.b.switch_to_block(mega);
        let pk = self.b.ins().load(types::I64, self.meta, o, self.layout.unwrap().proto as i32);
        let on = self.b.ins().load(types::I8, T, ps, SITE_MEGA);
        self.brto(on, miss);
        let kid = self.b.ins().load(types::I64, T, ps, SITE_KID);
        self.brto(kid, miss);
        let kh = self.b.ins().load(types::I64, T, ps, SITE_KHASH);
        let tab = self.b.ins().load(types::I64, T, ps, SITE_MTAB);
        let s3 = self.b.ins().ushr_imm(raw, 3);
        let pr = self.b.ins().rotl_imm(pk, PK_ROT as i64);
        let s3 = self.b.ins().bxor(s3, pr);
        let r = self.b.ins().rotl_imm(kh, 17);
        let x = self.b.ins().bxor(s3, r);
        let x = self.b.ins().bxor_imm(x, op << 7);
        let m = self.b.ins().iconst(types::I64, MEGA_MUL as i64);
        let x = self.b.ins().imul(x, m);
        let ix = self.b.ins().ushr_imm(x, MEGA_SHIFT as i64);
        let off = self.b.ins().imul_imm(ix, ME_SIZE as i64);
        let me = self.b.ins().iadd(tab, off);
        let mop = self.b.ins().load(types::I8, T, me, ME_OP);
        let mkh = self.b.ins().load(types::I64, T, me, ME_KHASH);
        let mkid = self.b.ins().load(types::I64, T, me, ME_KID);
        let e = self.b.ins().iadd_imm(me, ME_E as i64);
        let msh = self.b.ins().load(types::I64, T, e, ENT_SHAPE);
        let a1 = self.b.ins().icmp_imm(IntCC::Equal, mop, op + 1);
        let a2 = self.b.ins().icmp(IntCC::Equal, mkh, kh);
        let a3 = self.b.ins().icmp(IntCC::Equal, mkid, kid);
        let a4 = self.b.ins().icmp(IntCC::Equal, msh, raw);
        let b1 = self.b.ins().band(a1, a2);
        let b2 = self.b.ins().band(a3, a4);
        let ok = self.b.ins().band(b1, b2);
        self.b.ins().brif(ok, found, &[e.into()], miss, &[]);
        self.b.switch_to_block(found);
        self.b.block_params(found)[0]
    }

    fn dyn_armed(&mut self, l: &Layout2, o: Value, e: Value, miss: ir::Block) {
        let set = self.b.ins().load(types::I64, T, e, ENT_SET);
        self.brto(set, miss);
        let p = self.b.ins().load(types::I64, self.meta, o, l.proto as i32);
        let want = self.b.ins().load(types::I64, T, e, ENT_P1);
        let same = self.b.ins().icmp(IntCC::Equal, p, want);
        self.brto(same, miss);
    }

    fn dyn_slot(&mut self, l: &Layout2, o: Value, raw: Value, site: u64, op: Access, miss: ir::Block) -> Value {
        let opc = match op {
            Access::Get => 0,
            Access::Set => 1,
            Access::Has => 2,
        };
        let e = self.dyn_find(o, raw, site, opc, miss);
        let kind = self.b.ins().load(types::I8, T, e, ENT_KIND);
        let depth = self.b.ins().load(types::I8, T, e, ENT_DEPTH);
        let want = if op == Access::Get { G_DATA } else { S_DATA };
        let isk = self.b.ins().icmp_imm(IntCC::Equal, kind, want as i64);
        self.brto(isk, miss);
        let ix = self.b.ins().load(types::I32, T, e, ENT_IDX);
        let ix = self.b.ins().uextend(types::I64, ix);
        let off = self.b.ins().imul_imm(ix, l.prop_size as i64);
        let shallow = self.b.create_block();
        let deep = self.b.create_block();
        let at = self.b.create_block();
        self.b.append_block_param(at, types::I64);
        self.b.ins().brif(depth, deep, &[], shallow, &[]);
        self.b.switch_to_block(shallow);
        self.b.ins().jump(at, &[o.into()]);
        self.b.switch_to_block(deep);
        if op == Access::Get {
            self.dyn_armed(l, o, e, miss);
            let hw = self.b.ins().load(types::I64, T, e, ENT_HOLDER);
            self.brto(hw, miss);
            let hp = self.obj_ptr(hw);
            self.b.ins().jump(at, &[hp.into()]);
        } else {
            self.b.ins().jump(miss, &[]);
        }
        self.b.switch_to_block(at);
        let h = self.b.block_params(at)[0];
        let vp = self.b.ins().load(types::I64, self.meta, h, l.vals_ptr as i32);
        self.b.ins().iadd(vp, off)
    }

    fn dyn_has(&mut self, l: &Layout2, o: Value, raw: Value, site: u64, miss: ir::Block) -> Value {
        let e = self.dyn_find(o, raw, site, 2, miss);
        let kind = self.b.ins().load(types::I8, T, e, ENT_KIND);
        let depth = self.b.ins().load(types::I8, T, e, ENT_DEPTH);
        let ist = self.b.ins().icmp_imm(IntCC::Equal, kind, H_TRUE as i64);
        let isf = self.b.ins().icmp_imm(IntCC::Equal, kind, H_FALSE as i64);
        let anyk = self.b.ins().bor(ist, isf);
        self.brto(anyk, miss);
        let shallow = self.b.ins().icmp_imm(IntCC::Equal, depth, 0);
        let own = self.b.ins().band(ist, shallow);
        let done = self.b.create_block();
        let deep = self.b.create_block();
        self.b.ins().brif(own, done, &[], deep, &[]);
        self.b.switch_to_block(deep);
        self.dyn_armed(l, o, e, miss);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
        let w = self.b.ins().uextend(types::I64, ist);
        self.b.ins().bor_imm(w, (T_BOOL << TAG_SHIFT) as i64)
    }

    fn arm_dispatch(&mut self, raw: Value, arms: &[Arm], slow: ir::Block) -> Vec<(ir::Block, ir::Block)> {
        if arms.is_empty() {
            self.b.ins().jump(slow, &[]);
            return Vec::new();
        }
        let mut out = Vec::with_capacity(arms.len());
        for (i, e) in arms.iter().enumerate() {
            let yes = self.b.create_block();
            let next = if i + 1 == arms.len() { slow } else { self.b.create_block() };
            let eq = self.b.ins().icmp_imm(IntCC::Equal, raw, e.shape as i64);
            self.b.ins().brif(eq, yes, &[], next, &[]);
            out.push((yes, next));
            if i + 1 < arms.len() {
                self.b.switch_to_block(next);
            }
        }
        out
    }

    fn arm_check(&mut self, l: &Layout2, o: Value, e: &Arm, slow: ir::Block, site: u64) -> Value {
        match e.via {
            Via::Own => o,
            Via::Armed { addr, p1, holder } => {
                let ea = self.i64c(addr as i64);
                let set = self.b.ins().load(types::I64, T, ea, ENT_SET);
                self.brto(set, slow);
                let p = self.b.ins().load(types::I64, self.meta, o, l.proto as i32);
                let same = self.b.ins().icmp_imm(IntCC::Equal, p, p1 as i64);
                self.brto(same, slow);
                if holder == 0 {
                    o
                } else {
                    let hw = self.i64c(holder as i64);
                    self.obj_ptr(hw)
                }
            }
            Via::Proto { holder, hshape } => {
                let prw = self.b.ins().load(types::I64, self.meta, o, l.proto as i32);
                let same = self.b.ins().icmp_imm(IntCC::Equal, prw, holder as i64);
                self.brto(same, slow);
                let pr = self.obj_ptr(prw);
                let hs = self.b.ins().load(types::I64, self.meta, pr, l.shape as i32);
                let seq = self.b.ins().icmp_imm(IntCC::Equal, hs, hshape as i64);
                self.brto(seq, slow);
                pr
            }
            Via::CacheProto => {
                let p = self.b.ins().load(types::I64, self.meta, o, l.proto as i32);
                let cache = self.i64c(site as i64);
                let want = self.b.ins().load(types::I64, T, cache, PC_H2);
                let same = self.b.ins().icmp(IntCC::Equal, p, want);
                self.brto(same, slow);
                o
            }
        }
    }

    pub(super) fn poly_get_slot(&mut self, l: &Layout2, a: Value, arms: &[Arm], slow: ir::Block, site: u64) -> Value {
        let (o, raw) = self.obj_head(l, a, slow, true);
        let hit = self.b.create_block();
        self.b.append_block_param(hit, types::I64);
        let dynb = self.b.create_block();
        let blocks = self.arm_dispatch(raw, arms, dynb);
        for (e, (blk, next)) in arms.iter().zip(blocks) {
            self.b.switch_to_block(blk);
            let h = self.arm_check(l, o, e, next, 0);
            let slot = self.snap_slot(l, h, e.idx);
            self.b.ins().jump(hit, &[slot.into()]);
        }
        self.b.switch_to_block(dynb);
        let slot = self.dyn_slot(l, o, raw, site, Access::Get, slow);
        self.b.ins().jump(hit, &[slot.into()]);
        self.b.switch_to_block(hit);
        self.b.block_params(hit)[0]
    }

    pub(super) fn poly_read(&mut self, l: &Layout2, a: Value, arms: &[Arm], slow: ir::Block, join: ir::Block, site: u64) {
        let slot = self.poly_get_slot(l, a, arms, slow, site);
        let w = self.b.ins().load(types::I64, self.heap, slot, 0);
        let isn = self.is_num(w);
        let other = self.b.create_block();
        self.b.ins().brif(isn, join, &[w.into()], other, &[]);
        self.b.switch_to_block(other);
        let issym = self.sym_or_acc(w);
        let isempty = self.b.ins().icmp_imm(IntCC::Equal, w, EMPTY_BITS as i64);
        let bad = self.b.ins().bor(issym, isempty);
        let rd = self.b.create_block();
        self.b.ins().brif(bad, slow, &[], rd, &[]);
        self.b.switch_to_block(rd);
        self.retain(w);
        self.b.ins().jump(join, &[w.into()]);
    }

    pub(super) fn poly_set_slot(&mut self, l: &Layout2, a: Value, arms: &[Arm], slow: ir::Block, site: u64) -> (Value, Value) {
        let (o, raw) = self.obj_head(l, a, slow, false);
        let hit = self.b.create_block();
        self.b.append_block_param(hit, types::I64);
        let dynb = self.b.create_block();
        let blocks = self.arm_dispatch(raw, arms, dynb);
        for (e, (blk, _)) in arms.iter().zip(blocks) {
            self.b.switch_to_block(blk);
            let slot = self.snap_slot(l, o, e.idx);
            self.b.ins().jump(hit, &[slot.into()]);
        }
        self.b.switch_to_block(dynb);
        let slot = self.dyn_slot(l, o, raw, site, Access::Set, slow);
        self.b.ins().jump(hit, &[slot.into()]);
        self.b.switch_to_block(hit);
        let slot = self.b.block_params(hit)[0];
        let old = self.b.ins().load(types::I64, self.heap, slot, 0);
        let isacc = self.tag_is(old, T_ACC);
        let data = self.b.create_block();
        self.b.ins().brif(isacc, slow, &[], data, &[]);
        self.b.switch_to_block(data);
        let fl = self.b.ins().load(types::I8, self.heap, slot, l.prop_flags as i32);
        let wr = self.b.ins().band_imm(fl, WRITABLE as i64);
        self.brto(wr, slow);
        (o, slot)
    }

    pub(super) fn inline_hasprop(&mut self, n: NodeId, idx: u32, site: u64, a: Value) -> Value {
        let l = self.layout.unwrap();
        let join = self.b.create_block();
        self.b.append_block_param(join, types::I64);
        let slow = self.b.create_block();
        self.b.set_cold_block(slow);
        let poly = self.poly_site(site);
        let arms = if poly { self.poly_has_arms(site) } else { arms_mono(Access::Has, self.snap(site)) };
        if arms.is_empty() && !poly {
            self.b.ins().jump(slow, &[]);
        } else {
            let (o, raw) = self.obj_head(&l, a, slow, true);
            let dynb = if poly { self.b.create_block() } else { slow };
            let blocks = self.arm_dispatch(raw, &arms, dynb);
            for (e, (blk, next)) in arms.iter().zip(blocks) {
                self.b.switch_to_block(blk);
                self.arm_check(&l, o, e, next, site);
                let r = self.bool_word(e.yes);
                self.b.ins().jump(join, &[r.into()]);
            }
            if poly {
                self.b.switch_to_block(dynb);
                let r = self.dyn_has(&l, o, raw, site, slow);
                self.b.ins().jump(join, &[r.into()]);
            }
        }
        self.b.switch_to_block(slow);
        if poly {
            self.poly_miss(n);
        }
        let d = self.w(0);
        self.st(a, d, 0);
        let e = self.exc_addr();
        let ic = self.i32c(idx as i64);
        let (vm, ctx) = (self.vm, self.ctx);
        let cache = self.i64c(site as i64);
        let st = self.call("ov_f_hasprop_ic", &[vm, ctx, ic, d, e, cache]).unwrap();
        self.check(st, n, Some((0, 1)));
        let d = self.w(0);
        let r = self.ld(d, 0);
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    pub(super) fn poly_miss(&mut self, n: NodeId) {
        let pc = self.g.nodes[n.idx()].pc;
        self.count_exit(pc, pc | crate::ssa::build::POLY_MISS);
    }

    fn bool_word(&mut self, v: bool) -> Value {
        self.i64c(((T_BOOL << TAG_SHIFT) | v as u64) as i64)
    }
}
