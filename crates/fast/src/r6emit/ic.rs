use super::{Emitter, Opd, TRUSTED, VSZ};
use crate::r6emit::cl::ir::condcodes::{FloatCC, IntCC};
use crate::r6emit::cl::ir::{self, types, InstBuilder, Value};
use overture_engine::fast_ic::{PC_H2, PC_H2SHAPE, PC_HOLDER, PC_HSHAPE, PC_IDX, PC_KIND, PC_SHAPE, PC_TO};
use overture_engine::bytecode::Op;
use overture_engine::layout::Layout;
use crate::ssa::exit_profile::ExitKind;

#[derive(Clone, Copy)]
pub(super) enum Key {
    F(Value),
    G(Value),
    I(Value),
}

pub(super) const KIND_OWN_READ: i64 = 1;
pub(super) const KIND_PROTO_READ: i64 = 2;
pub(super) const KIND_OWN_WRITE: i64 = 3;
const KIND_ADD_PLAIN: i64 = 6;
pub(super) const KIND_ADD_CHECKED: i64 = 4;
pub(super) const KIND_STR_PROTO: i64 = 7;
pub(super) const KIND_ABSENT: i64 = 9;
pub(super) const KIND_PROTO_DEEP: i64 = overture_engine::fast_ic::KIND_PROTO_DEEP as i64;
const KIND_HAS_OWN: i64 = overture_engine::fast_ic::KIND_HAS_OWN as i64;
const KIND_HAS_PROTO: i64 = overture_engine::fast_ic::KIND_HAS_PROTO as i64;
const KIND_HAS_ABSENT: i64 = overture_engine::fast_ic::KIND_HAS_ABSENT as i64;

impl<'a, 'b> Emitter<'a, 'b> {
    pub(super) fn blk(&mut self) -> ir::Block {
        let b = self.b.create_block();
        if self.cold > 0 {
            self.b.set_cold_block(b);
        }
        b
    }

    pub(super) fn cold_on(&mut self) {
        self.cold += 1;
    }

    pub(super) fn cold_off(&mut self) {
        self.cold -= 1;
    }

    pub(super) fn br(&mut self, c: Value, t: ir::Block, f: ir::Block) {
        self.b.ins().brif(c, t, &[], f, &[]);
    }

    fn drop_obj_in(&mut self, _a: Value, _o: Value) {}

    pub(super) fn value_ok(&mut self, vt: Value, a: Value) -> Value {
        use overture_engine::value::*;
        let vm2 = self.b.ins().bor_imm(vt, (T_SYM ^ overture_engine::property::T_ACC) as i64);
        let ns = self.b.ins().icmp_imm(IntCC::NotEqual, vm2, overture_engine::property::T_ACC as i64);
        let w = self.load_word(a);
        let k = self.b.ins().iconst(types::I64, EMPTY_BITS as i64);
        let ne = self.b.ins().icmp(IntCC::NotEqual, w, k);
        self.b.ins().band(ns, ne)
    }

    fn slot_addr(&mut self, l: &Layout, holder: Value, cache: Value) -> Value {
        let vp = self.b.ins().load(types::I64, TRUSTED, holder, l.vals_ptr as i32);
        let ix = self.b.ins().load(types::I32, TRUSTED, cache, PC_IDX);
        let ix = self.b.ins().uextend(types::I64, ix);
        let off = self.b.ins().imul_imm(ix, l.prop_size as i64);
        self.b.ins().iadd(vp, off)
    }

    pub(super) fn is_obj_tag(&mut self, a: Value) -> Value {
        let tag = self.load_tag(a);
        self.tag_cmp(tag, 7)
    }

    pub(super) fn fb_own(&self, want: u32) -> Option<(u64, u32)> {
        if !self.tier2 {
            let sp = self.pred.as_ref()?.props.get(&self.cur_pc)?;
            if sp.write != (want == KIND_OWN_WRITE as u32) || self.shape_tab.is_none() {
                return None;
            }
            return Some((crate::predict::sym(sp.shape), sp.idx));
        }
        let Some(super::Site::Addr(a)) = self.memo.get(&(2u8, self.cur_pc)).copied() else { return None };
        let s = self.prop_fb(a);
        if s.shape == 0 || s.kind != want {
            return None;
        }
        Some((s.shape as u64, s.idx))
    }

    pub(super) fn prop_fb(&self, a: i64) -> crate::IcSnap {
        self.fb.as_ref().map(|f| f.prop(a as usize)).unwrap_or_default()
    }

    pub(super) fn t2_prop_snap(&self) -> Option<crate::IcSnap> {
        if !self.tier2 {
            return None;
        }
        let Some(super::Site::Addr(a)) = self.memo.get(&(2u8, self.cur_pc)).copied() else { return None };
        self.fb.as_ref().and_then(|f| f.peek_prop(a as usize))
    }

    pub(super) fn t2_call_snap(&self) -> Option<crate::CallSnap> {
        if !self.tier2 {
            return None;
        }
        let Some(super::Site::Addr(a)) = self.memo.get(&(1u8, self.cur_pc)).copied() else { return None };
        self.fb.as_ref().and_then(|f| f.peek_call(a as usize))
    }

    pub(super) fn call_fb(&self, a: i64) -> crate::CallSnap {
        self.fb.as_ref().map(|f| f.call(a as usize)).unwrap_or_default()
    }

    fn t2_bail_block(&mut self, dst: Value, src: Value) -> ir::Block {
        let cur = self.b.current_block().unwrap();
        self.cold_on();
        let bb = self.blk();
        self.b.switch_to_block(bb);
        self.copy_val(dst, src);
        let resume = self.cur_pc;
        self.emit_bail_ex(resume, false);
        self.cold_off();
        self.b.switch_to_block(cur);
        bb
    }

    pub(super) fn load_num_checked(&mut self, slot: Value, bad: ir::Block) -> Value {
        let x = self.unbox_num(slot);
        let ok = self.blk();
        self.cold_on();
        let nanb = self.blk();
        self.cold_off();
        let ord = self.b.ins().fcmp(FloatCC::Ordered, x, x);
        self.b.ins().brif(ord, ok, &[], nanb, &[]);
        self.b.switch_to_block(nanb);
        let tag = self.load_tag(slot);
        let isn = self.tag_cmp(tag, 3);
        self.b.ins().brif(isn, ok, &[], bad, &[]);
        self.b.switch_to_block(ok);
        x
    }

    pub(super) fn load_f64_nohole(&mut self, addr: Value, bad: ir::Block) -> Value {
        let x = self.b.ins().load(types::F64, TRUSTED, addr, 0);
        let ok = self.blk();
        self.cold_on();
        let nanb = self.blk();
        self.cold_off();
        let ord = self.b.ins().fcmp(FloatCC::Ordered, x, x);
        self.b.ins().brif(ord, ok, &[], nanb, &[]);
        self.b.switch_to_block(nanb);
        let bits = self.b.ins().load(types::I64, TRUSTED, addr, 0);
        let hole = self.b.ins().icmp_imm(IntCC::Equal, bits, overture_engine::elems::HOLE_BITS as i64);
        self.b.ins().brif(hole, bad, &[], ok, &[]);
        self.b.switch_to_block(ok);
        x
    }

    fn t2_require(&mut self, ok: Value, di: usize, src: Value, kind: ExitKind, bb: &mut Option<ir::Block>) {
        let resume = self.cur_pc;
        if self.exit_guard_clone(ok, resume, kind, di, src) {
            return;
        }
        let fail = match *bb {
            Some(b) => b,
            None => {
                let dst = self.pos(di);
                let b = self.t2_bail_block(dst, src);
                *bb = Some(b);
                b
            }
        };
        let cont = self.blk();
        self.br(ok, cont, fail);
        self.b.switch_to_block(cont);
    }

    fn t2_known_vp(&mut self, rl: usize, shape: u64, a: Value, di: usize, l: &Layout) -> Value {
        if let Some((k, vp)) = self.known.get(&rl).copied() {
            if k == shape {
                return vp;
            }
        }
        let ready = self.memo_ready.contains(&rl);
        let mjoin = self.blk();
        self.b.append_block_param(mjoin, types::I64);
        if ready {
            let m0 = self.obj_memo(rl);
            let mvalid = self.b.use_var(m0.valid);
            let msh = self.b.use_var(m0.sh);
            let meq = self.shape_eq(msh, shape);
            let mhit = self.b.ins().band(mvalid, meq);
            let mh = self.blk();
            let full = self.blk();
            self.b.ins().brif(mhit, mh, &[], full, &[]);
            self.b.switch_to_block(mh);
            let mvp = self.b.use_var(m0.vp);
            self.b.ins().jump(mjoin, &[mvp.into()]);
            self.b.switch_to_block(full);
        }
        let mut bb = None;
        let isobj = self.is_obj_tag(a);
        self.t2_require(isobj, di, a, ExitKind::BadType, &mut bb);
        let o = self.load_obj(a);
        let sh = self.load_shape(o, &l);
        let eq = self.shape_eq(sh, shape);
        self.t2_require(eq, di, a, ExitKind::BadCache, &mut bb);
        let plain = self.b.ins().load(types::I8, TRUSTED, o, l.plain as i32);
        self.t2_require(plain, di, a, ExitKind::BadCache, &mut bb);
        let vp = self.b.ins().load(types::I64, TRUSTED, o, l.vals_ptr as i32);
        if ready {
            let m = self.obj_memo(rl);
            let one = self.b.ins().iconst(types::I8, 1);
            self.b.def_var(m.valid, one);
            self.b.def_var(m.sh, sh);
            self.b.def_var(m.vp, vp);
        }
        self.b.ins().jump(mjoin, &[vp.into()]);
        self.b.switch_to_block(mjoin);
        let vp = self.b.block_params(mjoin)[0];
        self.fwd.retain(|k, _| k.0 != rl);
        self.known.insert(rl, (shape, vp));
        self.wchk.remove(&rl);
        vp
    }

    fn fb_multi(&self) -> Option<Vec<(usize, u32)>> {
        if !self.tier2 {
            return None;
        }
        let Some(super::Site::Addr(a)) = self.memo.get(&(2u8, self.cur_pc)).copied() else { return None };
        let f = self.fb.as_ref()?;
        let v = f.multi.get(&(a as usize))?.clone();
        let _ = f.prop(a as usize);
        Some(v)
    }

    fn try_multiget_t2(&mut self, i: usize, a: Value, l: &Layout, want_num: bool) -> bool {
        let Some(cases) = self.fb_multi() else { return false };
        if cases.is_empty() || cases.len() > overture_engine::poly_ic::POLY {
            return false;
        }
        let mut groups: Vec<(u32, Vec<usize>)> = Vec::new();
        for (s, ix) in cases {
            match groups.iter_mut().find(|g| g.0 == ix) {
                Some(g) => g.1.push(s),
                None => groups.push((ix, vec![s])),
            }
        }
        self.cur_ref = None;
        let dst = self.pos(i);
        let bb = self.t2_bail_block(dst, a);
        let isobj = self.is_obj_tag(a);
        let c1 = self.blk();
        self.br(isobj, c1, bb);
        self.b.switch_to_block(c1);
        let o = self.load_obj(a);
        let plain = self.b.ins().load(types::I8, TRUSTED, o, l.plain as i32);
        let c2 = self.blk();
        self.br(plain, c2, bb);
        self.b.switch_to_block(c2);
        let sh = self.load_shape(o, l);
        let got = self.blk();
        self.b.append_block_param(got, types::I64);
        let n = groups.len();
        for (k, (ix, shapes)) in groups.into_iter().enumerate() {
            let mut hit: Option<Value> = None;
            for s in shapes {
                let eq = self.shape_eq(sh, s as u64);
                hit = Some(match hit {
                    Some(h) => self.b.ins().bor(h, eq),
                    None => eq,
                });
            }
            let off = self.b.ins().iconst(types::I64, ix as i64 * l.prop_size as i64);
            let next = if k + 1 == n { bb } else { self.blk() };
            self.b.ins().brif(hit.unwrap(), got, &[off.into()], next, &[]);
            if k + 1 < n {
                self.b.switch_to_block(next);
            }
        }
        self.b.switch_to_block(got);
        let off = self.b.block_params(got)[0];
        let vp = self.b.ins().load(types::I64, TRUSTED, o, l.vals_ptr as i32);
        let sa = self.b.ins().iadd(vp, off);
        if want_num {
            let x = self.load_num_checked(sa, bb);
            self.stack[i] = Opd::Num(x);
        } else {
            let tag = self.load_tag(sa);
            let okv = self.value_ok(tag, sa);
            let ok = self.blk();
            self.br(okv, ok, bb);
            self.b.switch_to_block(ok);
            let w = self.b.ins().load(types::I64, TRUSTED, sa, 0);
            self.b.ins().store(TRUSTED, w, dst, 0);
        }
        true
    }

    fn try_getprop_t2(&mut self, idx: u32, i: usize, borrowed: Option<Value>, want_num: bool) -> bool {
        if !self.t2like() || !self.spec || self.is_length(idx) {
            return false;
        }
        let (Some(a), Some(rl), Some(l)) = (borrowed, self.cur_ref, self.layout) else { return false };
        let _ = self.prop_site();
        if self.try_multiget_t2(i, a, &l, want_num) {
            return true;
        }
        let Some((shape, ix)) = self.fb_own(KIND_OWN_READ as u32) else { return false };
        self.cur_ref = None;
        let dst = self.pos(i);
        let vp = self.t2_known_vp(rl, shape, a, i, &l);
        let off = (ix as i64 * l.prop_size as i64) as i32;
        if want_num {
            if let Some(f) = self.fwd.get(&(rl, ix)).copied() {
                if f.shape == shape {
                    self.stack[i] = Opd::Num(f.x);
                    return true;
                }
            }
        }
        let sa = self.b.ins().iadd_imm_s(vp, off as i64);
        if want_num {
            let bb = self.t2_bail_block(dst, a);
            let x = self.load_num_checked(sa, bb);
            self.fwd.insert((rl, ix), super::Fwd { shape, x, wok: false });
            self.stack[i] = Opd::Num(x);
        } else {
            let tag = self.load_tag(sa);
            let okv = self.value_ok(tag, sa);
            self.t2_require(okv, i, a, ExitKind::BadType, &mut None);
            let w = self.b.ins().load(types::I64, TRUSTED, sa, 0);
            self.b.ins().store(TRUSTED, w, dst, 0);
        }
        true
    }

    fn try_setprop_t2(&mut self, idx: u32, n: usize, stmt: bool, borrowed: Option<Value>) -> bool {
        if !self.t2like() || !self.spec || self.is_length(idx) || self.code.strs[idx as usize].units().iter().copied().eq("push".encode_utf16()) {
            return false;
        }
        let (Some(ab), Some(rl), Some(l)) = (borrowed, self.cur_ref, self.layout) else { return false };
        let Opd::Num(x) = self.stack[n - 1] else { return false };
        let _ = self.prop_site();
        let Some((shape, ix)) = self.fb_own(KIND_OWN_WRITE as u32) else { return false };
        self.kill_if_math_shape(shape);
        self.cur_ref = None;
        let a = self.pos(n - 2);
        let vp = self.t2_known_vp(rl, shape, ab, n - 2, &l);
        let off = (ix as i64 * l.prop_size as i64) as i32;
        let sa = self.b.ins().iadd_imm_s(vp, off as i64);
        let prior = self.fwd.get(&(rl, ix)).copied().filter(|f| f.shape == shape);
        if prior.is_none() {
            let isn = self.tag_eq(sa, 3);
            self.t2_require(isn, n - 2, ab, ExitKind::BadType, &mut None);
        }
        self.wchk.insert(rl);
        let slot = sa;
        self.box_num(slot, x);
        self.fwd.retain(|k, f| !(f.shape == shape && k.1 == ix && k.0 != rl));
        self.fwd.insert((rl, ix), super::Fwd { shape, x, wok: true });
        if !stmt {
            self.copy_val(a, slot);
        }
        true
    }

    fn guard_plain_shape(&mut self, l: &Layout, a: Value, cache: Value, slow: ir::Block, fb: Option<(u64, u32)>, named: bool) -> (Value, Value) {
        let c1 = self.blk();
        let isobj = self.is_obj_tag(a);
        self.br(isobj, c1, slow);
        self.b.switch_to_block(c1);
        let o = self.load_obj(a);
        let sh = self.load_shape(o, &l);
        let eq = match fb {
            Some((k, _)) => self.shape_eq(sh, k),
            None => {
                let cs = self.b.ins().load(types::I64, TRUSTED, cache, PC_SHAPE);
                self.b.ins().icmp(IntCC::Equal, sh, cs)
            }
        };
        let c2 = self.blk();
        self.br(eq, c2, slow);
        self.b.switch_to_block(c2);
        let plain = self.b.ins().load(types::I8, TRUSTED, o, if named { l.named } else { l.plain } as i32);
        let c3 = self.blk();
        self.br(plain, c3, slow);
        self.b.switch_to_block(c3);
        (o, sh)
    }

    fn proto_guard(&mut self, l: &Layout, o: Value, cache: Value, slow: ir::Block) -> ir::Block {
        let pr = self.b.ins().load(types::I64, TRUSTED, o, l.proto as i32);
        let want = self.b.ins().load(types::I64, TRUSTED, cache, PC_H2);
        let same = self.b.ins().icmp(IntCC::Equal, pr, want);
        let g2 = self.blk();
        self.br(same, g2, slow);
        g2
    }

    pub(super) fn has_cold(&self) -> (bool, bool, bool) {
        let snap = self.t2_prop_snap();
        let cold = self.compact || snap.is_some_and(|s| s.shape == 0 && s.kind == 0 && s.poly == 0);
        let own_only = snap.is_some_and(|s| s.kind as i64 == KIND_HAS_OWN);
        let poly_ok = !self.compact && snap.is_none_or(|s| s.poly != 0);
        (cold, own_only, poly_ok)
    }

    pub(super) fn has_probe(&mut self, a: Value, key: Option<Value>, cache: Value, hit: ir::Block, miss: ir::Block, own_only: bool) {
        let Some(l) = self.layout else {
            self.b.ins().jump(miss, &[]);
            return;
        };
        let c1 = self.blk();
        let isobj = self.is_obj_tag(a);
        let go = match key {
            Some(k) => {
                let kw = self.b.ins().load(types::I64, TRUSTED, k, 0);
                let want = self.b.ins().load(types::I64, TRUSTED, cache, PC_TO);
                let same = self.b.ins().icmp(IntCC::Equal, kw, want);
                self.b.ins().band(isobj, same)
            }
            None => isobj,
        };
        self.br(go, c1, miss);
        self.b.switch_to_block(c1);
        let o = self.load_obj(a);
        let sh = self.load_shape(o, &l);
        let cs = self.b.ins().load(types::I64, TRUSTED, cache, PC_SHAPE);
        let eq = self.b.ins().icmp(IntCC::Equal, sh, cs);
        let c2 = self.blk();
        self.br(eq, c2, miss);
        self.b.switch_to_block(c2);
        let named = self.b.ins().load(types::I8, TRUSTED, o, l.named as i32);
        let c3 = self.blk();
        self.br(named, c3, miss);
        self.b.switch_to_block(c3);
        let kind = self.b.ins().load(types::I32, TRUSTED, cache, PC_KIND);
        let own = self.b.ins().icmp_imm(IntCC::Equal, kind, KIND_HAS_OWN);
        let ownb = self.blk();
        let notown = if own_only { miss } else { self.blk() };
        self.br(own, ownb, notown);
        self.b.switch_to_block(ownb);
        let one = self.b.ins().iconst(types::I8, 1);
        self.b.ins().jump(hit, &[one.into()]);
        if own_only {
            return;
        }
        self.b.switch_to_block(notown);
        let isp = self.b.ins().icmp_imm(IntCC::Equal, kind, KIND_HAS_PROTO);
        let isa = self.b.ins().icmp_imm(IntCC::Equal, kind, KIND_HAS_ABSENT);
        let anyk = self.b.ins().bor(isp, isa);
        let p1 = self.blk();
        self.br(anyk, p1, miss);
        self.b.switch_to_block(p1);
        let p2 = self.proto_guard(&l, o, cache, miss);
        self.b.switch_to_block(p2);
        self.b.ins().jump(hit, &[isp.into()]);
    }

    pub(super) fn emit_has(&mut self, idx: Option<u32>, i: usize, memo: Option<super::hoist::HasMemo>) {
        let dst = self.pos(i);
        let a = if idx.is_some() { dst } else { self.pos(i + 1) };
        let cache = self.prop_site();
        let (cold, own_only, poly_ok) = self.has_cold();
        let slow = self.blk();
        let hit = self.blk();
        self.b.append_block_param(hit, types::I8);
        let join = self.blk();
        self.b.append_block_param(join, types::I8);
        let cases = if cold || idx.is_none() { None } else { self.has_cases() };
        if cold {
            self.b.ins().jump(slow, &[]);
        } else if let Some(cases) = cases {
            self.access_has(a, cache, cases, hit, slow);
        } else {
            self.has_probe(a, if idx.is_none() { Some(dst) } else { None }, cache, hit, slow, own_only);
        }
        self.b.switch_to_block(hit);
        let r = self.b.block_params(hit)[0];
        if let Some(m) = memo {
            let one = self.b.ins().iconst(types::I8, 1);
            self.b.def_var(m.valid, one);
            self.b.def_var(m.res, r);
        }
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(slow);
        if idx.is_some() && self.poly_on() && poly_ok && !cold {
            let helper = self.blk();
            self.poly_has(a, cache, hit, helper);
            self.b.switch_to_block(helper);
        } else {
            self.b.set_cold_block(slow);
        }
        self.cold_on();
        let (vm, exc) = (self.vm, self.exc());
        let st = match idx {
            Some(k) => {
                let ctx = self.ctx;
                let k = self.iconst32(k as i64);
                self.call("ov_f_hasprop_ic", &[vm, ctx, k, dst, exc, cache]).unwrap()
            }
            None => self.call("ov_f_in_ic", &[vm, dst, exc, cache]).unwrap(),
        };
        self.check(st);
        let r = self.b.ins().load(types::I8, TRUSTED, dst, 0);
        self.b.ins().jump(join, &[r.into()]);
        self.cold_off();
        self.b.switch_to_block(join);
        let v = self.b.block_params(join)[0];
        self.stack.truncate(i);
        self.stack.push(Opd::Bool(v));
    }

    pub(super) fn emit_getprop(&mut self, idx: u32, i: usize, borrowed: Option<Value>, want_num: bool) {
        if self.try_getprop_t2(idx, i, borrowed, want_num) {
            return;
        }
        let dst = self.pos(i);
        let a = borrowed.unwrap_or(dst);
        let memo_l = self.cur_ref.take().filter(|r| self.spec && borrowed.is_some() && self.layout.is_some() && self.memo_ready.contains(r));
        let Some(l) = self.layout.filter(|_| !self.compact) else {
            if borrowed.is_some() {
                self.copy_val(dst, a);
            }
            self.helper_ic("ov_f_getprop_ic", idx, dst);
            return;
        };
        let cache = self.prop_site();
        let snap = self.t2_prop_snap();
        let is_len = self.code.strs[idx as usize].units().iter().copied().eq("length".encode_utf16());
        let cold_site = !is_len && snap.is_some_and(|s| s.shape == 0 && s.kind == 0 && s.poly == 0);
        let str_ok = snap.is_none_or(|s| s.kind as i64 == KIND_STR_PROTO);
        let poly_ok = snap.is_none_or(|s| s.poly != 0);
        let fb = self.fb_own(KIND_OWN_READ as u32);
        let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
        let slow = self.blk();
        let join = self.blk();
        if want_num {
            self.b.append_block_param(join, types::F64);
        }
        if cold_site {
            self.b.ins().jump(slow, &[]);
            self.emit_getprop_slow(idx, dst, a, borrowed, cache, slow, join, want_num, false);
            if want_num {
                self.stack[i] = Opd::Num(self.b.block_params(join)[0]);
            }
            return;
        }
        if !is_len {
            if let Some(cases) = self.get_cases(want_num) {
                self.access_get(idx, i, dst, a, borrowed, cache, &l, want_num, cases, slow, join);
                return;
            }
        }
        if memo_l.is_none() && !is_len && self.ic_pp_on() {
            self.pp_getprop(idx, i, dst, a, borrowed, cache, &l, fb, want_num, str_ok, poly_ok, join);
            return;
        }
        let hit = self.blk();
        self.b.append_block_param(hit, types::I64);
        let fm = if want_num { memo_l.and_then(|rl| self.fc_key(rl, idx)) } else { None };
        if let Some(fm) = fm {
            let fv = self.b.use_var(fm.valid);
            let fhit = self.blk();
            let fmiss = self.blk();
            self.br(fv, fhit, fmiss);
            self.b.switch_to_block(fhit);
            let fslot = self.b.use_var(fm.slot);
            let fnum = if self.trusted() { self.b.ins().iconst(types::I8, 1) } else { self.tag_eq(fslot, 3) };
            let frd = self.blk();
            self.br(fnum, frd, fmiss);
            self.b.switch_to_block(frd);
            let fx = self.unbox_num(fslot);
            self.b.ins().jump(join, &[fx.into()]);
            self.b.switch_to_block(fmiss);
        }
        if is_len {
            let strb = self.blk();
            let objb = self.blk();
            let isstr = self.tag_eq(a, 5);
            self.br(isstr, strb, objb);
            self.b.switch_to_block(strb);
            let sp = self.load_ptr(a);
            let len = self.b.ins().load(types::I32, TRUSTED, sp, overture_engine::string::LEN_OFF);
            let lenf = self.b.ins().fcvt_from_uint(types::F64, len);
            if want_num {
                self.b.ins().jump(join, &[lenf.into()]);
            } else {
                self.box_num(dst, lenf);
                self.b.ins().jump(join, &[]);
            }
            self.b.switch_to_block(objb);
            if borrowed.is_some() {
                let nonarr = self.blk();
                let c1 = self.blk();
                let isobj = self.is_obj_tag(a);
                self.br(isobj, c1, nonarr);
                self.b.switch_to_block(c1);
                let ao = self.load_obj(a);
                let af = self.b.ins().load(types::I8, TRUSTED, ao, l.array as i32);
                let c2 = self.blk();
                self.br(af, c2, nonarr);
                self.b.switch_to_block(c2);
                let ad = self.b.ins().load(types::I64, TRUSTED, ao, l.dict as i32);
                let c3 = self.blk();
                self.b.ins().brif(ad, nonarr, &[], c3, &[]);
                self.b.switch_to_block(c3);
                let avp = self.b.ins().load(types::I64, TRUSTED, ao, l.vals_ptr as i32);
                let ax = self.unbox_num(avp);
                if want_num {
                    self.b.ins().jump(join, &[ax.into()]);
                } else {
                    self.box_num(dst, ax);
                    self.b.ins().jump(join, &[]);
                }
                self.b.switch_to_block(nonarr);
            }
        }
        else if !want_num && str_ok {
            self.emit_str_proto_read(&l, a, dst, borrowed, cache, slow, join);
        }
        let full = self.blk();
        if let Some(rl) = memo_l {
            let m = self.obj_memo(rl);
            let valid = self.b.use_var(m.valid);
            let mh = self.blk();
            self.br(valid, mh, full);
            self.b.switch_to_block(mh);
            let msh = self.b.use_var(m.sh);
            let meq = match fb {
                Some((k, _)) => self.shape_eq(msh, k),
                None => {
                    let mcs = self.b.ins().load(types::I64, TRUSTED, cache, PC_SHAPE);
                    self.b.ins().icmp(IntCC::Equal, msh, mcs)
                }
            };
            let m2 = self.blk();
            self.br(meq, m2, full);
            self.b.switch_to_block(m2);
            let m3 = self.blk();
            if fb.is_some() {
                self.b.ins().jump(m3, &[]);
            } else {
                let mk = self.b.ins().load(types::I32, TRUSTED, cache, PC_KIND);
                let mown = self.b.ins().icmp_imm(IntCC::Equal, mk, KIND_OWN_READ);
                self.br(mown, m3, full);
            }
            self.b.switch_to_block(m3);
            let mvp = self.b.use_var(m.vp);
            let mslot = match fb {
                Some((_, idx)) => self.b.ins().iadd_imm_s(mvp, idx as i64 * l.prop_size as i64),
                None => {
                    let mix = self.b.ins().load(types::I32, TRUSTED, cache, PC_IDX);
                    let mix = self.b.ins().uextend(types::I64, mix);
                    let moff = self.b.ins().imul_imm(mix, l.prop_size as i64);
                    self.b.ins().iadd(mvp, moff)
                }
            };
            if let Some(fm) = fm {
                let one = self.b.ins().iconst(types::I8, 1);
                self.b.def_var(fm.valid, one);
                self.b.def_var(fm.slot, mslot);
            }
            self.b.ins().jump(hit, &[mslot.into()]);
        } else {
            self.b.ins().jump(full, &[]);
        }
        self.b.switch_to_block(full);
        let dynb = if fb.is_some() { self.blk() } else { slow };
        let o = self.getprop_guarded(&l, a, dst, borrowed, cache, dynb, slow, join, hit, fb, memo_l, fm, want_num);
        if fb.is_some() {
            self.b.switch_to_block(dynb);
            self.getprop_guarded(&l, a, dst, borrowed, cache, slow, slow, join, hit, None, memo_l, fm, want_num);
        }

        self.b.switch_to_block(hit);
        let slot = self.b.block_params(hit)[0];
        if want_num {
            let x = self.load_num_checked(slot, slow);
            if borrowed.is_none() {
                self.drop_obj_in(a, o);
            }
            self.b.ins().jump(join, &[x.into()]);
            self.emit_getprop_slow(idx, dst, a, borrowed, cache, slow, join, true, poly_ok);
            self.stack[i] = Opd::Num(self.b.block_params(join)[0]);
            return;
        }
        let vt = self.load_tag(slot);
        let ok = self.value_ok(vt, slot);
        let rd = self.blk();
        self.br(ok, rd, slow);
        self.b.switch_to_block(rd);
        let w0 = self.b.ins().load(types::I64, TRUSTED, slot, 0);
        if borrowed.is_none() {
            self.drop_obj_in(a, o);
        }
        self.b.ins().store(TRUSTED, w0, dst, 0);
        self.b.ins().jump(join, &[]);

        self.emit_getprop_slow(idx, dst, a, borrowed, cache, slow, join, false, poly_ok);
    }

    #[allow(clippy::too_many_arguments)]
    fn getprop_guarded(&mut self, l: &Layout, a: Value, dst: Value, borrowed: Option<Value>, cache: Value, miss: ir::Block, slow: ir::Block, join: ir::Block, hit: ir::Block, fb: Option<(u64, u32)>, memo_l: Option<usize>, fm: Option<super::FieldMemo>, want_num: bool) -> Value {
        let (o, osh) = self.guard_plain_shape(l, a, cache, miss, fb, true);
        let kind = match fb {
            Some(_) => self.b.ins().iconst(types::I32, KIND_OWN_READ),
            None => self.b.ins().load(types::I32, TRUSTED, cache, PC_KIND),
        };
        let own = self.b.ins().icmp_imm(IntCC::Equal, kind, KIND_OWN_READ);
        let ownb = self.blk();
        let notown = self.blk();
        self.br(own, ownb, notown);
        self.b.switch_to_block(ownb);
        let vp = self.b.ins().load(types::I64, TRUSTED, o, l.vals_ptr as i32);
        if let Some(rl) = memo_l {
            let m = self.obj_memo(rl);
            let one = self.b.ins().iconst(types::I8, 1);
            self.b.def_var(m.valid, one);
            self.b.def_var(m.sh, osh);
            self.b.def_var(m.vp, vp);
        }
        let oslot = match fb {
            Some((_, idx)) => self.b.ins().iadd_imm_s(vp, idx as i64 * l.prop_size as i64),
            None => {
                let ix = self.b.ins().load(types::I32, TRUSTED, cache, PC_IDX);
                let ix = self.b.ins().uextend(types::I64, ix);
                let off = self.b.ins().imul_imm(ix, l.prop_size as i64);
                self.b.ins().iadd(vp, off)
            }
        };
        if let Some(fm) = fm {
            let one = self.b.ins().iconst(types::I8, 1);
            self.b.def_var(fm.valid, one);
            self.b.def_var(fm.slot, oslot);
        }
        self.b.ins().jump(hit, &[oslot.into()]);
        self.b.switch_to_block(notown);
        let isproto = self.b.ins().icmp_imm(IntCC::Equal, kind, KIND_PROTO_READ);
        let isdeep = self.b.ins().icmp_imm(IntCC::Equal, kind, KIND_PROTO_DEEP);
        let anyp = self.b.ins().bor(isproto, isdeep);
        let p1 = self.blk();
        let notp = self.blk();
        self.br(anyp, p1, notp);
        self.b.switch_to_block(notp);
        let absb = self.blk();
        if want_num {
            self.b.ins().jump(slow, &[]);
        } else {
            let isabs = self.b.ins().icmp_imm(IntCC::Equal, kind, KIND_ABSENT);
            self.br(isabs, absb, slow);
        }
        self.b.switch_to_block(p1);
        let p2 = self.proto_guard(l, o, cache, slow);
        self.b.switch_to_block(p2);
        let hw = self.b.ins().load(types::I64, TRUSTED, cache, PC_HOLDER);
        let hp = self.obj_ptr(hw);
        let pslot = self.slot_addr(l, hp, cache);
        self.b.ins().jump(hit, &[pslot.into()]);
        self.b.switch_to_block(absb);
        if !want_num {
            let a2 = self.proto_guard(l, o, cache, slow);
            self.b.switch_to_block(a2);
            if borrowed.is_none() {
                self.drop_obj_in(a, o);
            }
            self.store_tag(dst, 0);
            self.b.ins().jump(join, &[]);
        } else {
            self.b.ins().jump(slow, &[]);
        }
        o
    }

    fn emit_str_proto_read(&mut self, l: &Layout, a: Value, dst: Value, _borrowed: Option<Value>, cache: Value, slow: ir::Block, join: ir::Block) {
        let strb = self.blk();
        let objb = self.blk();
        let isstr = self.tag_eq(a, 5);
        self.br(isstr, strb, objb);
        self.b.switch_to_block(strb);
        let kind = self.b.ins().load(types::I32, TRUSTED, cache, PC_KIND);
        let ks = self.b.ins().icmp_imm(IntCC::Equal, kind, KIND_STR_PROTO);
        let s1 = self.blk();
        self.br(ks, s1, slow);
        self.b.switch_to_block(s1);
        let prw = self.b.ins().load(types::I64, TRUSTED, cache, PC_HOLDER);
        let pr = self.obj_ptr(prw);
        let slot = self.slot_addr(l, pr, cache);
        let vt = self.load_tag(slot);
        let ok = self.value_ok(vt, slot);
        let s3 = self.blk();
        self.br(ok, s3, slow);
        self.b.switch_to_block(s3);
        let w = self.b.ins().load(types::I64, TRUSTED, slot, 0);
        self.b.ins().store(TRUSTED, w, dst, 0);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(objb);
    }

    pub(super) fn emit_getprop_slow(&mut self, idx: u32, dst: Value, a: Value, borrowed: Option<Value>, cache: Value, slow: ir::Block, join: ir::Block, want_num: bool, poly_ok: bool) {
        self.b.switch_to_block(slow);
        let poly = self.poly_on() && poly_ok;
        self.cold_on();
        let post = if poly && want_num { self.blk() } else { join };
        if poly {
            let helper = self.blk();
            self.cold_off();
            self.poly_get(a, dst, cache, join, post, want_num, helper);
            self.cold_on();
            self.b.switch_to_block(helper);
        } else {
            self.b.set_cold_block(slow);
        }
        let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
        if borrowed.is_some() {
            self.copy_val(dst, a);
        }
        let k = self.iconst32(idx as i64);
        let st = self.call("ov_f_getprop_ic", &[vm, ctx, k, dst, exc, cache]).unwrap();
        self.check(st);
        if want_num {
            if post != join {
                self.b.ins().jump(post, &[]);
                self.b.switch_to_block(post);
            }
            let t = self.tag_eq(dst, 3);
            let numb = self.blk();
            let bailb = self.blk();
            self.br(t, numb, bailb);
            self.b.switch_to_block(bailb);
            let resume = self.cur_pc + 1;
            self.emit_bail(resume);
            self.b.switch_to_block(numb);
            let x = self.unbox_num(dst);
            self.b.ins().jump(join, &[x.into()]);
        } else {
            self.b.ins().jump(join, &[]);
        }
        self.cold_off();
        self.b.switch_to_block(join);
    }

    pub(super) fn store_set_value(&mut self, slot: Value, vi: usize, v: Value, holder: Value) {
        match self.stack[vi] {
            Opd::Num(x) => self.box_num(slot, x),
            Opd::Bool(x) => self.store_bool(slot, x),
            _ => {
                let cell = self.load_obj(holder);
                self.gc_barrier(cell);
                self.copy_val(slot, v);
                self.store_tag(v, 0);
            }
        }
    }

    pub(super) fn setprop_tail(&mut self, a: Value, o: Value, slot: Value, owned_base: bool, stmt: bool) {
        if owned_base {
            self.drop_obj_in(a, o);
        }
        if stmt {
            self.store_tag(a, 0);
        } else {
            self.copy_val(a, slot);
        }
    }

    pub(super) fn emit_setprop(&mut self, idx: u32, n: usize, stmt: bool, borrowed: Option<Value>) {
        let is_length = self.code.strs[idx as usize].units().iter().copied().eq("length".encode_utf16());
        if !is_length && self.try_setprop_t2(idx, n, stmt, borrowed) {
            return;
        }
        self.fwd.clear();
        let a = self.pos(n - 2);
        let v = self.pos(n - 1);
        let ab = borrowed.unwrap_or(a);
        let memo_l = self.cur_ref.take().filter(|r| self.spec && borrowed.is_some() && self.layout.is_some() && self.memo_ready.contains(r));
        let layout = if is_length || self.compact { None } else { self.layout };
        let Some(l) = layout else {
            if borrowed.is_some() {
                self.copy_val(a, ab);
            }
            self.materialize(n - 1);
            self.helper_ic("ov_f_setprop_ic", idx, a);
            if stmt {
                self.store_tag(a, 0);
            }
            return;
        };
        if self.spec && (self.code.strs[idx as usize].units().iter().copied().eq("length".encode_utf16()) || self.code.strs[idx as usize].units().iter().copied().eq("push".encode_utf16())) {
            self.kill_memos();
        }
        let cache = self.prop_site();
        let snap = self.t2_prop_snap();
        let cold_site = snap.is_some_and(|s| s.shape == 0 && s.kind == 0 && s.poly == 0);
        let add_ok = snap.is_none_or(|s| s.kind as i64 == KIND_ADD_CHECKED);
        let poly_ok = snap.is_none_or(|s| s.poly != 0);
        let fb = self.fb_own(KIND_OWN_WRITE as u32);
        if let Some((shape, _)) = fb {
            self.kill_if_math_shape(shape);
        }
        let slow = self.blk();
        let join = self.blk();
        if cold_site {
            self.kill_memos();
            self.b.ins().jump(slow, &[]);
            self.emit_setprop_slow(idx, n, stmt, borrowed, a, ab, cache, slow, join, false);
            return;
        }
        if let Some(cases) = self.put_cases() {
            self.access_put(idx, n, stmt, borrowed, a, ab, cache, &l, cases, slow, join);
            return;
        }
        if memo_l.is_none() && matches!(self.stack[n - 1], Opd::Num(_) | Opd::Bool(_) | Opd::Mem) && self.ic_pp_on() {
            self.pp_setprop(idx, n, stmt, borrowed, a, ab, v, cache, &l, fb, add_ok, poly_ok, join);
            return;
        }
        if let (Some(fm), Opd::Num(x)) = (memo_l.and_then(|rl| self.fc_key(rl, idx)), self.stack[n - 1]) {
            let fv = self.b.use_var(fm.valid);
            let sfast = self.blk();
            let sdo = self.blk();
            let sfull = self.blk();
            let fw = self.b.ins().icmp_imm(IntCC::Equal, fv, 2);
            self.br(fw, sfast, sfull);
            self.b.switch_to_block(sfast);
            let fslot = self.b.use_var(fm.slot);
            let ft = self.load_tag(fslot);
            let okt = self.b.ins().icmp_imm(IntCC::UnsignedLessThan, ft, overture_engine::value::T_STR as i64);
            self.br(okt, sdo, sfull);
            self.b.switch_to_block(sdo);
            self.box_num(fslot, x);
            self.setprop_tail(a, fslot, fslot, false, stmt);
            self.b.ins().jump(join, &[]);
            self.b.switch_to_block(sfull);
        }
        let wb = self.blk();
        self.b.append_block_param(wb, types::I64);
        let full = self.blk();
        if let Some(rl) = memo_l {
            let m = self.obj_memo(rl);
            let valid = self.b.use_var(m.valid);
            let mh = self.blk();
            self.br(valid, mh, full);
            self.b.switch_to_block(mh);
            let msh = self.b.use_var(m.sh);
            let meq = match fb {
                Some((k, _)) => self.shape_eq(msh, k),
                None => {
                    let mcs = self.b.ins().load(types::I64, TRUSTED, cache, PC_SHAPE);
                    self.b.ins().icmp(IntCC::Equal, msh, mcs)
                }
            };
            let m2 = self.blk();
            self.br(meq, m2, full);
            self.b.switch_to_block(m2);
            let m3 = self.blk();
            if fb.is_some() {
                self.b.ins().jump(m3, &[]);
            } else {
                let mk = self.b.ins().load(types::I32, TRUSTED, cache, PC_KIND);
                let mown = self.b.ins().icmp_imm(IntCC::Equal, mk, KIND_OWN_WRITE);
                self.br(mown, m3, full);
            }
            self.b.switch_to_block(m3);
            let mvp = self.b.use_var(m.vp);
            let mslot = match fb {
                Some((_, idx)) => self.b.ins().iadd_imm_s(mvp, idx as i64 * l.prop_size as i64),
                None => {
                    let mix = self.b.ins().load(types::I32, TRUSTED, cache, PC_IDX);
                    let mix = self.b.ins().uextend(types::I64, mix);
                    let moff = self.b.ins().imul_imm(mix, l.prop_size as i64);
                    self.b.ins().iadd(mvp, moff)
                }
            };
            self.b.ins().jump(wb, &[mslot.into()]);
        } else {
            self.b.ins().jump(full, &[]);
        }
        self.b.switch_to_block(full);
        let fb = if let Some((_, pidx)) = fb {
            let dynb = self.blk();
            let (po, psh) = self.guard_plain_shape(&l, ab, cache, dynb, fb, false);
            let pvp = self.b.ins().load(types::I64, TRUSTED, po, l.vals_ptr as i32);
            if let Some(rl) = memo_l {
                let m = self.obj_memo(rl);
                let one = self.b.ins().iconst(types::I8, 1);
                self.b.def_var(m.valid, one);
                self.b.def_var(m.sh, psh);
                self.b.def_var(m.vp, pvp);
            }
            let pslot = self.b.ins().iadd_imm_s(pvp, pidx as i64 * l.prop_size as i64);
            self.b.ins().jump(wb, &[pslot.into()]);
            self.b.switch_to_block(dynb);
            None
        } else {
            None
        };
        let (o, osh) = self.guard_plain_shape(&l, ab, cache, slow, fb, false);
        let kind = match fb {
            Some(_) => self.b.ins().iconst(types::I32, KIND_OWN_WRITE),
            None => self.b.ins().load(types::I32, TRUSTED, cache, PC_KIND),
        };
        let own = self.b.ins().icmp_imm(IntCC::Equal, kind, KIND_OWN_WRITE);
        let c4 = self.blk();
        let addb = self.blk();
        self.br(own, c4, addb);
        self.b.switch_to_block(c4);
        let vp = self.b.ins().load(types::I64, TRUSTED, o, l.vals_ptr as i32);
        if let Some(rl) = memo_l {
            let m = self.obj_memo(rl);
            let one = self.b.ins().iconst(types::I8, 1);
            self.b.def_var(m.valid, one);
            self.b.def_var(m.sh, osh);
            self.b.def_var(m.vp, vp);
        }
        let cslot = match fb {
            Some((_, idx)) => self.b.ins().iadd_imm_s(vp, idx as i64 * l.prop_size as i64),
            None => {
                let ix = self.b.ins().load(types::I32, TRUSTED, cache, PC_IDX);
                let ix = self.b.ins().uextend(types::I64, ix);
                let off = self.b.ins().imul_imm(ix, l.prop_size as i64);
                self.b.ins().iadd(vp, off)
            }
        };
        self.b.ins().jump(wb, &[cslot.into()]);
        self.b.switch_to_block(wb);
        let slot = self.b.block_params(wb)[0];
        self.store_set_value(slot, n - 1, v, ab);
        if let Some(fm) = memo_l.and_then(|rl| self.fc_key(rl, idx)) {
                let two = self.b.ins().iconst(types::I8, 2);
                self.b.def_var(fm.valid, two);
                self.b.def_var(fm.slot, slot);
        }
        self.setprop_tail(a, o, slot, borrowed.is_none(), stmt);
        self.b.ins().jump(join, &[]);

        self.b.switch_to_block(addb);
        self.kill_memos();
        if !add_ok {
            self.b.ins().jump(slow, &[]);
            self.emit_setprop_slow(idx, n, stmt, borrowed, a, ab, cache, slow, join, poly_ok);
            return;
        }
        let isadd = self.b.ins().icmp_imm(IntCC::Equal, kind, KIND_ADD_CHECKED);
        let a1 = self.blk();
        self.br(isadd, a1, slow);
        self.b.switch_to_block(a1);
        let ext = self.b.ins().load(types::I8, TRUSTED, o, l.extensible as i32);
        let a2 = self.blk();
        self.br(ext, a2, slow);
        self.b.switch_to_block(a2);
        let dict = self.b.ins().load(types::I64, TRUSTED, o, l.dict as i32);
        let nodict = self.b.ins().icmp_imm(IntCC::Equal, dict, 0);
        let a3 = self.blk();
        self.br(nodict, a3, slow);
        self.b.switch_to_block(a3);
        let proto = self.b.ins().load(types::I64, TRUSTED, o, l.proto as i32);
        let holder = self.b.ins().load(types::I64, TRUSTED, cache, PC_HOLDER);
        let pok = self.b.ins().icmp(IntCC::Equal, proto, holder);
        let a4 = self.blk();
        self.br(pok, a4, slow);
        self.b.switch_to_block(a4);
        let holder_p = self.obj_ptr(holder);
        let hsh = self.b.ins().load(types::I64, TRUSTED, holder_p, l.shape as i32);
        let chs = self.b.ins().load(types::I64, TRUSTED, cache, PC_HSHAPE);
        let hok = self.b.ins().icmp(IntCC::Equal, hsh, chs);
        let a5 = self.blk();
        self.br(hok, a5, slow);
        self.b.switch_to_block(a5);
        let hp = self.b.ins().load(types::I64, TRUSTED, holder_p, l.proto as i32);
        let ch2 = self.b.ins().load(types::I64, TRUSTED, cache, PC_H2);
        let h2ok = self.b.ins().icmp(IntCC::Equal, hp, ch2);
        let a6 = self.blk();
        self.br(h2ok, a6, slow);
        self.b.switch_to_block(a6);
        let two = self.b.ins().icmp_imm(IntCC::NotEqual, ch2, 0);
        let a7 = self.blk();
        let a8 = self.blk();
        self.br(two, a7, a8);
        self.b.switch_to_block(a7);
        let ch2_p = self.obj_ptr(ch2);
        let osh = self.b.ins().load(types::I64, TRUSTED, ch2_p, l.shape as i32);
        let cosh = self.b.ins().load(types::I64, TRUSTED, cache, PC_H2SHAPE);
        let ook = self.b.ins().icmp(IntCC::Equal, osh, cosh);
        self.br(ook, a8, slow);
        self.b.switch_to_block(a8);
        let len = self.b.ins().load(types::I64, TRUSTED, o, l.vals_len as i32);
        let cap = self.b.ins().load(types::I64, TRUSTED, o, l.vals_cap as i32);
        let room = self.b.ins().icmp(IntCC::UnsignedLessThan, len, cap);
        let a9 = self.blk();
        self.br(room, a9, slow);
        self.b.switch_to_block(a9);
        let ptr = self.b.ins().load(types::I64, TRUSTED, o, l.vals_ptr as i32);
        let off = self.b.ins().imul_imm(len, l.prop_size as i64);
        let slot = self.b.ins().iadd(ptr, off);
        self.store_set_value(slot, n - 1, v, ab);
        let nl = self.b.ins().iadd_imm_s(len, 1);
        self.b.ins().store(TRUSTED, nl, o, l.vals_len as i32);
        let to = self.b.ins().load(types::I64, TRUSTED, cache, PC_TO);
        self.b.ins().store(TRUSTED, to, o, l.shape as i32);
        self.setprop_tail(a, o, slot, borrowed.is_none(), stmt);
        self.b.ins().jump(join, &[]);
        self.emit_setprop_slow(idx, n, stmt, borrowed, a, ab, cache, slow, join, poly_ok);
    }

    pub(super) fn emit_setprop_slow(&mut self, idx: u32, n: usize, stmt: bool, borrowed: Option<Value>, a: Value, ab: Value, cache: Value, slow: ir::Block, join: ir::Block, poly_ok: bool) {
        self.b.switch_to_block(slow);
        if self.poly_on() && poly_ok {
            self.spill_key(n - 1);
            self.cold_on();
            let helper = self.blk();
            self.cold_off();
            self.poly_set(a, ab, n - 1, cache, stmt, join, helper);
            self.b.switch_to_block(helper);
        } else {
            self.b.set_cold_block(slow);
        }
        self.cold_on();
        let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
        self.spill_key(n - 1);
        if borrowed.is_some() {
            self.copy_val(a, ab);
        }
        let k = self.iconst32(idx as i64);
        let st = self.call("ov_f_setprop_ic", &[vm, ctx, k, a, exc, cache]).unwrap();
        self.check(st);
        if stmt {
            self.store_tag(a, 0);
        }
        self.b.ins().jump(join, &[]);
        self.cold_off();
        self.b.switch_to_block(join);
    }

    fn cur_env_raw(&mut self) -> Value {
        match self.env_ovr {
            Some(ep) => self.b.ins().load(types::I64, TRUSTED, ep, 0),
            None => self.b.use_var(self.cur_env),
        }
    }

    pub(super) fn env_at(&mut self, l: &Layout, hops: u32) -> Value {
        self.env_cell_at(l, hops).1
    }

    fn env_cell_at(&mut self, l: &Layout, hops: u32) -> (Value, Value) {
        let mut e = if self.env_mode {
            self.b.use_var(self.cur_env)
        } else if let Some(ep) = self.env_ovr {
            self.b.ins().load(types::I64, TRUSTED, ep, 0)
        } else {
            let ep = self.b.ins().load(types::I64, TRUSTED, self.ctx, 8);
            self.b.ins().load(types::I64, TRUSTED, ep, 0)
        };
        for _ in 0..hops {
            let p = self.obj_ptr(e);
            e = self.b.ins().load(types::I64, TRUSTED, p, l.env_parent as i32);
        }
        let p = self.obj_ptr(e);
        let vars = self.b.ins().load(types::I64, TRUSTED, p, l.env_vars_ptr as i32);
        (p, vars)
    }

    pub(super) fn emit_getouter(&mut self, hops: u32, slot: u32, dst: Value) {
        let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
        let hv = self.iconst32(hops as i64);
        let sv = self.iconst32(slot as i64);
        let Some(l) = self.layout else {
            let st = self.call("ov_f_getouter", &[vm, ctx, hv, sv, dst, exc]).unwrap();
            self.check(st);
            return;
        };
        let cur = self.cur_env_raw();
        let slow = self.blk();
        let join = self.blk();
        let vars = self.env_at(&l, hops);
        let addr = self.b.ins().iadd_imm_s(vars, slot as i64 * VSZ as i64);
        let vt = self.load_tag(addr);
        let ok = self.value_ok(vt, addr);
        let rd = self.blk();
        self.br(ok, rd, slow);
        self.b.switch_to_block(rd);
        let w = self.b.ins().load(types::I64, TRUSTED, addr, 0);
        self.b.ins().store(TRUSTED, w, dst, 0);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(slow);
        let st = if self.env_mode || self.env_ovr.is_some() {
            self.call("ov_f_getvar_env", &[vm, cur, hv, sv, dst, exc]).unwrap()
        } else {
            self.call("ov_f_getouter", &[vm, ctx, hv, sv, dst, exc]).unwrap()
        };
        self.check(st);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(join);
    }

    pub(super) fn emit_getouter_num(&mut self, hops: u32, slot: u32, dst: Value) -> Value {
        let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
        let hv = self.iconst32(hops as i64);
        let sv = self.iconst32(slot as i64);
        let l = self.layout.expect("layout");
        let cur = self.cur_env_raw();
        let slow = self.blk();
        let join = self.blk();
        self.b.append_block_param(join, types::F64);
        let key = if self.spec && !self.env_mode && self.env_ovr.is_some() { self.evkey } else { None };
        let cached = self.evc_vars(key);
        if let Some((_, vv, vk)) = cached {
            let ok = self.b.use_var(vk);
            let hitb = self.blk();
            let missb = self.blk();
            self.br(ok, hitb, missb);
            self.b.switch_to_block(hitb);
            let cv = self.b.use_var(vv);
            self.b.ins().jump(join, &[cv.into()]);
            self.b.switch_to_block(missb);
        }
        let vars = self.env_at(&l, hops);
        let addr = self.b.ins().iadd_imm_s(vars, slot as i64 * VSZ as i64);
        let isn = if self.trusted() { self.b.ins().iconst(types::I8, 1) } else { self.tag_eq(addr, 3) };
        let rd = self.blk();
        self.br(isn, rd, slow);
        self.b.switch_to_block(rd);
        let x = self.unbox_num(addr);
        if let Some((va, vv, vk)) = cached {
            let one = self.b.ins().iconst(types::I8, 1);
            self.b.def_var(va, addr);
            self.b.def_var(vv, x);
            self.b.def_var(vk, one);
        }
        self.b.ins().jump(join, &[x.into()]);
        self.b.switch_to_block(slow);
        let st = if self.env_mode || self.env_ovr.is_some() {
            self.call("ov_f_getvar_env", &[vm, cur, hv, sv, dst, exc]).unwrap()
        } else {
            self.call("ov_f_getouter", &[vm, ctx, hv, sv, dst, exc]).unwrap()
        };
        self.check(st);
        let t = self.tag_eq(dst, 3);
        let numb = self.blk();
        let bailb = self.blk();
        self.br(t, numb, bailb);
        self.b.switch_to_block(bailb);
        let resume = self.cur_pc + 1;
        self.emit_bail(resume);
        self.b.switch_to_block(numb);
        let y = self.unbox_num(dst);
        self.b.ins().jump(join, &[y.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    pub(super) fn emit_setouter_num(&mut self, hops: u32, slot: u32, x: Value, src: Value) {
        let l = self.layout.expect("layout");
        let fastb = self.blk();
        let slowb = self.blk();
        let join = self.blk();
        let key = if self.spec && !self.env_mode && self.env_ovr.is_some() { self.evkey } else { None };
        self.evc_kill(key);
        let cached = self.evc_vars(key);
        if let Some((va, vv, vk)) = cached {
            let v = self.b.use_var(vk);
            let hitb = self.blk();
            let chk = self.blk();
            self.br(v, hitb, chk);
            self.b.switch_to_block(hitb);
            let ea = self.b.use_var(va);
            self.box_num(ea, x);
            self.b.def_var(vv, x);
            self.b.ins().jump(join, &[]);
            self.b.switch_to_block(chk);
        }
        let vars = self.env_at(&l, hops);
        let addr = self.b.ins().iadd_imm_s(vars, slot as i64 * VSZ as i64);
        let vt = self.load_tag(addr);
        let lo = self.b.ins().icmp_imm(IntCC::UnsignedLessThan, vt, overture_engine::value::T_STR as i64);
        let em = self.word_eq(addr, overture_engine::value::EMPTY_BITS);
        let ne = self.b.ins().bxor_imm_u(em, 1);
        let ok = self.b.ins().band(lo, ne);
        self.br(ok, fastb, slowb);
        self.b.switch_to_block(fastb);
        self.box_num(addr, x);
        if let Some((va, vv, vk)) = cached {
            let one = self.b.ins().iconst(types::I8, 1);
            self.b.def_var(va, addr);
            self.b.def_var(vv, x);
            self.b.def_var(vk, one);
        }
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(slowb);
        if let Some((_, _, vk)) = cached {
            let z = self.b.ins().iconst(types::I8, 0);
            self.b.def_var(vk, z);
        }
        self.box_num(src, x);
        self.emit_setouter(hops, slot, src);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(join);
    }

    pub(super) fn emit_initouter(&mut self, hops: u32, slot: u32, src: Value) {
        let l = self.layout.expect("env mode layout");
        self.evc_kill(None);
        let (ecell, vars) = self.env_cell_at(&l, hops);
        let addr = self.b.ins().iadd_imm_s(vars, slot as i64 * VSZ as i64);
        self.gc_barrier(ecell);
        self.copy_val(addr, src);
        self.store_tag(src, 0);
    }

    pub(super) fn emit_setouter(&mut self, hops: u32, slot: u32, src: Value) {
        let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
        let hv = self.iconst32(hops as i64);
        let sv = self.iconst32(slot as i64);
        let Some(l) = self.layout else {
            let st = self.call("ov_f_setouter", &[vm, ctx, hv, sv, src, exc]).unwrap();
            self.check(st);
            return;
        };
        self.evc_kill(None);
        let cur = self.cur_env_raw();
        let slow = self.blk();
        let join = self.blk();
        let (ecell, vars) = self.env_cell_at(&l, hops);
        let addr = self.b.ins().iadd_imm_s(vars, slot as i64 * VSZ as i64);
        let em = self.word_eq(addr, overture_engine::value::EMPTY_BITS);
        let init = self.b.ins().bxor_imm_u(em, 1);
        let wr = self.blk();
        self.br(init, wr, slow);
        self.b.switch_to_block(wr);
        self.gc_barrier(ecell);
        self.copy_val(addr, src);
        self.store_tag(src, 0);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(slow);
        let st = if self.env_mode || self.env_ovr.is_some() {
            self.call("ov_f_setvar_env", &[vm, cur, hv, sv, src, exc]).unwrap()
        } else {
            self.call("ov_f_setouter", &[vm, ctx, hv, sv, src, exc]).unwrap()
        };
        self.check(st);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(join);
    }

    pub(super) fn global_guard(&mut self, cache: Value) -> (Value, Value) {
        let l = self.layout.unwrap();
        let vm = self.vm;
        let slot = self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast::GC_SLOT);
        let nz = self.b.ins().icmp_imm(IntCC::NotEqual, slot, 0);
        let g = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_GLOBAL);
        let g = self.obj_ptr(g);
        let gg = self.b.ins().load(types::I32, TRUSTED, g, l.gen as i32);
        let cg = self.b.ins().load(types::I32, TRUSTED, cache, overture_engine::fast::GC_GEN);
        let e1 = self.b.ins().icmp(IntCC::Equal, gg, cg);
        let ep = self.b.ins().load(types::I32, TRUSTED, vm, overture_engine::fast::VM_EPOCH);
        let cep = self.b.ins().load(types::I32, TRUSTED, cache, overture_engine::fast::GC_EPOCH);
        let e2 = self.b.ins().icmp(IntCC::Equal, ep, cep);
        let rl = self.b.ins().load(types::I32, TRUSTED, vm, overture_engine::fast::VM_REALM);
        let crl = self.b.ins().load(types::I32, TRUSTED, cache, overture_engine::fast::GC_REALM);
        let e3 = self.b.ins().icmp(IntCC::Equal, rl, crl);
        let a1 = self.b.ins().band(e1, e2);
        let a2 = self.b.ins().band(a1, e3);
        let ok = self.b.ins().band(a2, nz);
        (ok, slot)
    }

    pub(super) fn emit_getglobal(&mut self, idx: u32, p: usize) {
        let dst = self.pos(p);
        let cache = self.site(false);
        let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
        let Some(l) = self.layout.filter(|_| !self.compact) else {
            let k = self.iconst32(idx as i64);
            let st = self.call("ov_f_getglobal_cached", &[vm, ctx, k, dst, exc, cache]).unwrap();
            self.check(st);
            return;
        };
        let slow = self.blk();
        let join = self.blk();
        let (ok, slot) = self.global_guard(cache);
        let c1 = self.blk();
        self.br(ok, c1, slow);
        self.b.switch_to_block(c1);
        let vt = self.load_tag(slot);
        let vok = self.value_ok(vt, slot);
        let rd = self.blk();
        self.br(vok, rd, slow);
        self.b.switch_to_block(rd);
        let w = self.b.ins().load(types::I64, TRUSTED, slot, 0);
        self.b.ins().store(TRUSTED, w, dst, 0);
        self.b.ins().jump(join, &[]);

        self.b.switch_to_block(slow);
        let k = self.iconst32(idx as i64);
        let st = self.call("ov_f_getglobal_cached", &[vm, ctx, k, dst, exc, cache]).unwrap();
        self.check(st);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(join);
    }

    pub(super) fn emit_initprop(&mut self, idx: u32, n: usize) {
        let a = self.pos(n - 2);
        let Some(l) = self.layout.filter(|_| !self.compact) else {
            self.helper_ic("ov_f_initprop_ic", idx, a);
            return;
        };
        let cache = self.prop_site();
        let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
        let slow = self.blk();
        let join = self.blk();
        let (o, osh) = self.guard_plain_shape(&l, a, cache, slow, None, false);
        let kind = self.b.ins().load(types::I32, TRUSTED, cache, PC_KIND);
        let isadd = self.b.ins().icmp_imm(IntCC::Equal, kind, KIND_ADD_PLAIN);
        let c4 = self.blk();
        self.br(isadd, c4, slow);
        self.b.switch_to_block(c4);
        let dict = self.b.ins().load(types::I64, TRUSTED, o, l.dict as i32);
        let nodict = self.b.ins().icmp_imm(IntCC::Equal, dict, 0);
        let c5 = self.blk();
        self.br(nodict, c5, slow);
        self.b.switch_to_block(c5);
        let len = self.b.ins().load(types::I64, TRUSTED, o, l.vals_len as i32);
        let cap = self.b.ins().load(types::I64, TRUSTED, o, l.vals_cap as i32);
        let room = self.b.ins().icmp(IntCC::UnsignedLessThan, len, cap);
        let c6 = self.blk();
        self.br(room, c6, slow);
        self.b.switch_to_block(c6);
        let ptr = self.b.ins().load(types::I64, TRUSTED, o, l.vals_ptr as i32);
        let off = self.b.ins().imul_imm(len, l.prop_size as i64);
        let slot = self.b.ins().iadd(ptr, off);
        let v = self.pos(n - 1);
        let sv = self.stack[n - 1];
        self.gc_barrier_if_ref(o, sv);
        self.copy_val(slot, v);
        let nl = self.b.ins().iadd_imm_s(len, 1);
        self.b.ins().store(TRUSTED, nl, o, l.vals_len as i32);
        self.store_tag(v, 0);
        let to = self.b.ins().load(types::I64, TRUSTED, cache, PC_TO);
        self.b.ins().store(TRUSTED, to, o, l.shape as i32);
        self.b.ins().jump(join, &[]);

        self.b.switch_to_block(slow);
        let k = self.iconst32(idx as i64);
        let st = self.call("ov_f_initprop_ic", &[vm, ctx, k, a, exc, cache]).unwrap();
        self.check(st);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(join);
    }

    fn key_integral(&self) -> bool {
        let pc = self.cur_pc;
        if !self.plan.spec || self.env_mode || pc < 3 || !overture_base::options().opt_integral_index {
            return false;
        }
        let ints = |l: usize| self.plan.idx_class.get(l).copied().unwrap_or(false);
        let var = |q: usize| match &self.code.ops[q] {
            Op::GetVar(h, s) => self.local_index(q, *h, *s).map(|l| ints(l)).unwrap_or(false),
            _ => false,
        };
        let lit = |q: usize| matches!(&self.code.ops[q], Op::Num(x) if x.fract() == 0.0 && x.abs() < 2147483648.0);
        let calm = |a: usize, b: usize| (a..=b).all(|q| !self.plan.leaders[q]);
        if !calm(pc, pc) {
            return false;
        }
        if var(pc - 1) {
            return true;
        }
        if matches!(self.code.ops[pc - 1], Op::Add | Op::Sub) && calm(pc - 2, pc - 1) {
            let (a, b) = (pc - 3, pc - 2);
            return (var(a) && lit(b)) || (matches!(self.code.ops[pc - 1], Op::Add) && lit(a) && var(b));
        }
        false
    }

    pub(super) fn num_key(&mut self, ki: usize, slow: ir::Block) -> Key {
        self.materialize_ref(ki);
        let g = self.key_integral();
        match self.stack[ki] {
            Opd::Int(x) => Key::I(x),
            Opd::Num(x) if g => Key::G(x),
            Opd::Num(x) => Key::F(x),
            Opd::Mem => {
                let k = self.pos(ki);
                let w = self.b.ins().load(types::I64, TRUSTED, k, 0);
                let join = self.b.create_block();
                self.b.append_block_param(join, types::I64);
                let ib = self.b.create_block();
                let db = self.blk();
                let isint = self.is_int_word(w);
                self.b.ins().brif(isint, ib, &[], db, &[]);
                self.b.switch_to_block(ib);
                let i = self.int_word_value(w);
                self.b.ins().jump(join, &[i.into()]);
                self.b.switch_to_block(db);
                let t = self.tag_eq(k, 3);
                let c = self.blk();
                self.br(t, c, slow);
                self.b.switch_to_block(c);
                let x = self.b.ins().bitcast(types::F64, ir::MemFlagsData::new(), w);
                let ii = self.b.ins().fcvt_to_sint_sat(types::I64, x);
                if !g {
                    let back = self.b.ins().fcvt_from_sint(types::F64, ii);
                    let exact = self.b.ins().fcmp(FloatCC::Equal, back, x);
                    let c1 = self.blk();
                    self.br(exact, c1, slow);
                    self.b.switch_to_block(c1);
                }
                self.b.ins().jump(join, &[ii.into()]);
                self.b.switch_to_block(join);
                Key::I(self.b.block_params(join)[0])
            }
            Opd::Bool(_) | Opd::Ref(..) => {
                let c = self.blk();
                self.b.ins().jump(slow, &[]);
                self.b.switch_to_block(c);
                Key::F(self.b.ins().f64const(0.0))
            }
        }
    }

    pub(super) fn spill_key(&mut self, ki: usize) {
        if let Opd::Int(x) = self.stack[ki] {
            let k = self.pos(ki);
            self.box_int(k, x);
        } else if let Opd::Num(x) = self.stack[ki] {
            let k = self.pos(ki);
            self.box_num(k, x);
        } else if let Opd::Bool(x) = self.stack[ki] {
            let k = self.pos(ki);
            self.store_bool(k, x);
        }
    }

    pub(super) fn elem_idx(&mut self, l: &Layout, o: Value, key: Key, slow: ir::Block) -> (Value, Value) {
        let ii = match key {
            Key::I(i) => i,
            Key::G(key) => self.b.ins().fcvt_to_sint_sat(types::I64, key),
            Key::F(key) => {
                let ii = self.b.ins().fcvt_to_sint_sat(types::I64, key);
                let back = self.b.ins().fcvt_from_sint(types::F64, ii);
                let exact = self.b.ins().fcmp(FloatCC::Equal, back, key);
                let c1 = self.blk();
                self.br(exact, c1, slow);
                self.b.switch_to_block(c1);
                ii
            }
        };
        let len = self.b.ins().load(types::I64, TRUSTED, o, l.elems_len as i32);
        let inr = self.b.ins().icmp(IntCC::UnsignedLessThan, ii, len);
        let c2 = self.blk();
        self.br(inr, c2, slow);
        self.b.switch_to_block(c2);
        let ep = self.b.ins().load(types::I64, TRUSTED, o, l.elems_ptr as i32);
        (ii, ep)
    }

    fn elem_addr(&mut self, l: &Layout, o: Value, key: Key, slow: ir::Block) -> Value {
        let (ii, ep) = self.elem_idx(l, o, key, slow);
        let kind = self.b.ins().load(types::I8, TRUSTED, o, l.elems_kind as i32);
        let c = self.blk();
        self.b.ins().brif(kind, slow, &[], c, &[]);
        self.b.switch_to_block(c);
        let off = self.b.ins().imul_imm(ii, VSZ as i64);
        self.b.ins().iadd(ep, off)
    }

    pub(super) fn typed_read(&mut self, ii: Value, ep: Value, kind: Value, a: Value, slow: ir::Block, join: ir::Block, wn: bool) {
        let kd = self.blk();
        let kb = self.blk();
        let isd = self.b.ins().icmp_imm(IntCC::Equal, kind, 1);
        let kn = self.blk();
        let ki = self.blk();
        self.b.ins().brif(isd, kd, &[], kn, &[]);
        self.b.switch_to_block(kd);
        let off = self.b.ins().imul_imm(ii, 8);
        let addr = self.b.ins().iadd(ep, off);
        let x = self.load_f64_nohole(addr, slow);
        if wn {
            self.b.ins().jump(join, &[x.into()]);
        } else {
            self.box_num(a, x);
            self.b.ins().jump(join, &[]);
        }
        self.b.switch_to_block(kn);
        let isi = self.b.ins().icmp_imm(IntCC::Equal, kind, 3);
        self.b.ins().brif(isi, ki, &[], kb, &[]);
        self.b.switch_to_block(ki);
        let off = self.b.ins().imul_imm(ii, 4);
        let addr = self.b.ins().iadd(ep, off);
        let xi = self.b.ins().load(types::I32, TRUSTED, addr, 0);
        let hole = self.b.ins().icmp_imm(IntCC::Equal, xi, overture_engine::elems::HOLE_INT as i64);
        let rdi = self.blk();
        self.b.ins().brif(hole, slow, &[], rdi, &[]);
        self.b.switch_to_block(rdi);
        if wn {
            let xf = self.b.ins().fcvt_from_sint(types::F64, xi);
            self.b.ins().jump(join, &[xf.into()]);
        } else {
            self.box_i32(a, xi);
            self.b.ins().jump(join, &[]);
        }
        self.b.switch_to_block(kb);
        if wn {
            self.b.ins().jump(slow, &[]);
            return;
        }
        let addr = self.b.ins().iadd(ep, ii);
        let bx = self.b.ins().load(types::I8, TRUSTED, addr, 0);
        let hole = self.b.ins().icmp_imm(IntCC::Equal, bx, overture_engine::elems::HOLE_BOOL as i64);
        let rd = self.blk();
        self.b.ins().brif(hole, slow, &[], rd, &[]);
        self.b.switch_to_block(rd);
        self.store_bool(a, bx);
        self.b.ins().jump(join, &[]);
    }

    pub(super) fn guard_plain(&mut self, l: &Layout, a: Value, slow: ir::Block) -> Value {
        let c1 = self.blk();
        let isobj = self.is_obj_tag(a);
        self.br(isobj, c1, slow);
        self.b.switch_to_block(c1);
        let o = self.load_obj(a);
        let plain = self.b.ins().load(types::I8, TRUSTED, o, l.plain as i32);
        let c2 = self.blk();
        self.br(plain, c2, slow);
        self.b.switch_to_block(c2);
        o
    }

    pub(super) fn guard_plain_memo(&mut self, l: &Layout, a: Value, slow: ir::Block) -> Value {
        let Some(rl) = self.elem_ref.take() else { return self.guard_plain(l, a, slow) };
        if !self.spec || self.mem_of[rl].is_none() || self.var_s[rl].is_some() {
            return self.guard_plain(l, a, slow);
        }
        let Some((vv, ov)) = self.elmemo.get(&rl).copied() else { return self.guard_plain(l, a, slow) };
        let valid = self.b.use_var(vv);
        let hit = self.blk();
        let miss = self.blk();
        let join = self.blk();
        self.b.append_block_param(join, types::I64);
        self.b.ins().brif(valid, hit, &[], miss, &[]);
        self.b.switch_to_block(hit);
        let o = self.b.use_var(ov);
        self.b.ins().jump(join, &[o.into()]);
        self.b.switch_to_block(miss);
        let o = self.guard_plain(l, a, slow);
        self.b.def_var(ov, o);
        let one = self.b.ins().iconst(types::I8, 1);
        self.b.def_var(vv, one);
        self.b.ins().jump(join, &[o.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn ivar_at(&self, q: usize) -> bool {
        match self.code.ops.get(q) {
            Some(Op::GetVar(h, s)) | Some(Op::SetVar(h, s)) | Some(Op::InitVar(h, s)) => self.local_index(q, *h, *s).ok().and_then(|l| self.ivar.get(l).copied().flatten()).is_some(),
            _ => false,
        }
    }

    fn want_int(&self, n: usize) -> bool {
        if !self.has_ints || !self.spec {
            return false;
        }
        let pc = self.cur_pc;
        let Some((c, idx)) = crate::plan::consumer(self.code, pc) else { return false };
        let lit = |q: usize| matches!(self.code.ops.get(q), Some(Op::Num(x)) if x.fract() == 0.0 && x.abs() < 2147483648.0 && !(*x == 0.0 && x.is_sign_negative()));
        match &self.code.ops[c] {
            Op::BitAnd | Op::BitOr | Op::BitXor | Op::Shl | Op::Shr | Op::UShr => true,
            Op::SetVar(..) | Op::InitVar(..) => c == pc + 1 && self.ivar_at(c),
            Op::Add | Op::Sub | Op::Mul | Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::StrictEq | Op::StrictNe => {
                if idx == 1 {
                    c == pc + 1 && n >= 3 && matches!(self.stack[n - 3], Opd::Int(_))
                } else {
                    c == pc + 2 && !self.plan.leaders[pc + 1] && (lit(pc + 1) || self.ivar_at(pc + 1))
                }
            }
            _ => false,
        }
    }

    fn want_cond(&self) -> bool {
        let pc = self.cur_pc;
        if !self.spec || !overture_base::options().opt_elem_cond || pc + 1 >= self.code.ops.len() || self.plan.leaders[pc + 1] {
            return false;
        }
        matches!(self.code.ops[pc + 1], Op::JumpIfFalse(_) | Op::JumpIfTrue(_) | Op::Not)
    }

    fn emit_getelem_cond(&mut self, n: usize, a: Value, ab: Value, borrowed: Option<Value>, l: &Layout) {
        let slow = self.blk();
        let j = self.blk();
        self.b.append_block_param(j, types::I8);
        let o = if borrowed.is_some() { self.guard_plain_memo(l, ab, slow) } else { self.guard_plain(l, ab, slow) };
        let key = self.num_key(n - 1, slow);
        let (ii, ep) = self.elem_idx(l, o, key, slow);
        let kind = self.b.ins().load(types::I8, TRUSTED, o, l.elems_kind as i32);
        let kbb = self.blk();
        let n1 = self.blk();
        let isb = self.b.ins().icmp_imm(IntCC::Equal, kind, 2);
        self.b.ins().brif(isb, kbb, &[], n1, &[]);
        self.b.switch_to_block(kbb);
        let addr = self.b.ins().iadd(ep, ii);
        let bx = self.b.ins().load(types::I8, TRUSTED, addr, 0);
        let hole = self.b.ins().icmp_imm(IntCC::Equal, bx, overture_engine::elems::HOLE_BOOL as i64);
        let rb = self.blk();
        self.b.ins().brif(hole, slow, &[], rb, &[]);
        self.b.switch_to_block(rb);
        self.b.ins().jump(j, &[bx.into()]);
        self.b.switch_to_block(n1);
        let kib = self.blk();
        let n2 = self.blk();
        let isi = self.b.ins().icmp_imm(IntCC::Equal, kind, 3);
        self.b.ins().brif(isi, kib, &[], n2, &[]);
        self.b.switch_to_block(kib);
        let off = self.b.ins().imul_imm(ii, 4);
        let addr = self.b.ins().iadd(ep, off);
        let xi = self.b.ins().load(types::I32, TRUSTED, addr, 0);
        let hole = self.b.ins().icmp_imm(IntCC::Equal, xi, overture_engine::elems::HOLE_INT as i64);
        let ri = self.blk();
        self.b.ins().brif(hole, slow, &[], ri, &[]);
        self.b.switch_to_block(ri);
        let t = self.b.ins().icmp_imm(IntCC::NotEqual, xi, 0);
        self.b.ins().jump(j, &[t.into()]);
        self.b.switch_to_block(n2);
        let kdb = self.blk();
        let kvb = self.blk();
        let isd = self.b.ins().icmp_imm(IntCC::Equal, kind, 1);
        self.b.ins().brif(isd, kdb, &[], kvb, &[]);
        self.b.switch_to_block(kdb);
        let off = self.b.ins().imul_imm(ii, 8);
        let addr = self.b.ins().iadd(ep, off);
        let x = self.load_f64_nohole(addr, slow);
        let z = self.b.ins().f64const(0.0);
        let t = self.b.ins().fcmp(FloatCC::OrderedNotEqual, x, z);
        self.b.ins().jump(j, &[t.into()]);
        self.b.switch_to_block(kvb);
        let off = self.b.ins().imul_imm(ii, VSZ as i64);
        let el = self.b.ins().iadd(ep, off);
        let w = self.b.ins().load(types::I64, TRUSTED, el, 0);
        let vt = self.load_tag(el);
        let vb = self.blk();
        let v1 = self.blk();
        let isbool = self.tag_cmp(vt, 2);
        self.b.ins().brif(isbool, vb, &[], v1, &[]);
        self.b.switch_to_block(vb);
        let b8 = self.b.ins().ireduce(types::I8, w);
        self.b.ins().jump(j, &[b8.into()]);
        self.b.switch_to_block(v1);
        let vi = self.blk();
        let v2 = self.blk();
        let isint = self.is_int_word(w);
        self.b.ins().brif(isint, vi, &[], v2, &[]);
        self.b.switch_to_block(vi);
        let w32 = self.b.ins().ireduce(types::I32, w);
        let t = self.b.ins().icmp_imm(IntCC::NotEqual, w32, 0);
        self.b.ins().jump(j, &[t.into()]);
        self.b.switch_to_block(v2);
        let vd = self.blk();
        let isnum = self.tag_cmp(vt, 3);
        self.br(isnum, vd, slow);
        self.b.switch_to_block(vd);
        let xd = self.b.ins().bitcast(types::F64, ir::MemFlagsData::new(), w);
        let z = self.b.ins().f64const(0.0);
        let t = self.b.ins().fcmp(FloatCC::OrderedNotEqual, xd, z);
        self.b.ins().jump(j, &[t.into()]);

        self.b.switch_to_block(slow);
        self.b.set_cold_block(slow);
        self.cold_on();
        self.spill_key(n - 1);
        if borrowed.is_some() {
            self.copy_val(a, ab);
        }
        let (vm, exc) = (self.vm, self.exc());
        let st = self.call("ov_f_getelem_ic", &[vm, a, exc]).unwrap();
        self.check(st);
        let r = self.call("ov_f_truthy", &[a]).unwrap();
        let r8 = self.b.ins().ireduce(types::I8, r);
        self.b.ins().jump(j, &[r8.into()]);
        self.cold_off();

        self.b.switch_to_block(j);
        let p = self.b.block_params(j)[0];
        self.stack[n - 2] = Opd::Bool(p);
    }

    fn emit_getelem_int(&mut self, n: usize, a: Value, ab: Value, borrowed: Option<Value>, l: &Layout) {
        let pc = self.cur_pc;
        let slow = self.blk();
        let ij = self.blk();
        self.b.append_block_param(ij, types::I64);
        let fj = self.blk();
        self.b.append_block_param(fj, types::F64);
        let o = if borrowed.is_some() { self.guard_plain_memo(l, ab, slow) } else { self.guard_plain(l, ab, slow) };
        let key = self.num_key(n - 1, slow);
        let (ii, ep) = self.elem_idx(l, o, key, slow);
        let kind = self.b.ins().load(types::I8, TRUSTED, o, l.elems_kind as i32);
        let kib = self.blk();
        let nk = self.blk();
        let isi = self.b.ins().icmp_imm(IntCC::Equal, kind, 3);
        self.b.ins().brif(isi, kib, &[], nk, &[]);
        self.b.switch_to_block(kib);
        let off = self.b.ins().imul_imm(ii, 4);
        let addr = self.b.ins().iadd(ep, off);
        let xi = self.b.ins().load(types::I32, TRUSTED, addr, 0);
        let hole = self.b.ins().icmp_imm(IntCC::Equal, xi, overture_engine::elems::HOLE_INT as i64);
        let rdi = self.blk();
        self.b.ins().brif(hole, slow, &[], rdi, &[]);
        self.b.switch_to_block(rdi);
        let x64 = self.b.ins().sextend(types::I64, xi);
        self.b.ins().jump(ij, &[x64.into()]);
        self.b.switch_to_block(nk);
        let kdb = self.blk();
        let nk2 = self.blk();
        let kvb = self.blk();
        let isd = self.b.ins().icmp_imm(IntCC::Equal, kind, 1);
        self.b.ins().brif(isd, kdb, &[], nk2, &[]);
        self.b.switch_to_block(nk2);
        self.b.ins().brif(kind, slow, &[], kvb, &[]);
        self.b.switch_to_block(kdb);
        let off = self.b.ins().imul_imm(ii, 8);
        let addr = self.b.ins().iadd(ep, off);
        let x = self.load_f64_nohole(addr, slow);
        self.b.ins().jump(fj, &[x.into()]);
        self.b.switch_to_block(kvb);
        let off = self.b.ins().imul_imm(ii, VSZ as i64);
        let el = self.b.ins().iadd(ep, off);
        let w = self.b.ins().load(types::I64, TRUSTED, el, 0);
        let vi = self.blk();
        let vd = self.blk();
        let isint = self.is_int_word(w);
        self.b.ins().brif(isint, vi, &[], vd, &[]);
        self.b.switch_to_block(vi);
        let wi = self.int_word_value(w);
        self.b.ins().jump(ij, &[wi.into()]);
        self.b.switch_to_block(vd);
        let vt = self.load_tag(el);
        let ok = self.tag_cmp(vt, 3);
        let vdn = self.blk();
        self.br(ok, vdn, slow);
        self.b.switch_to_block(vdn);
        let xd = self.b.ins().bitcast(types::F64, ir::MemFlagsData::new(), w);
        self.b.ins().jump(fj, &[xd.into()]);

        self.b.switch_to_block(slow);
        self.b.set_cold_block(slow);
        self.cold_on();
        self.spill_key(n - 1);
        if borrowed.is_some() {
            self.copy_val(a, ab);
        }
        self.typed_get_try(n, a, true, fj);
        let (vm, exc) = (self.vm, self.exc());
        let st = self.call("ov_f_getelem_ic", &[vm, a, exc]).unwrap();
        self.check(st);
        let rw = self.b.ins().load(types::I64, TRUSTED, a, 0);
        let si = self.blk();
        let sd = self.blk();
        let risint = self.is_int_word(rw);
        self.b.ins().brif(risint, si, &[], sd, &[]);
        self.b.switch_to_block(si);
        let ri = self.int_word_value(rw);
        self.b.ins().jump(ij, &[ri.into()]);
        self.b.switch_to_block(sd);
        let t = self.tag_eq(a, 3);
        let numb = self.blk();
        let bailb = self.blk();
        self.br(t, numb, bailb);
        self.b.switch_to_block(bailb);
        self.emit_bail_ex(pc + 1, true);
        self.b.switch_to_block(numb);
        let rx = self.b.ins().bitcast(types::F64, ir::MemFlagsData::new(), rw);
        self.b.ins().jump(fj, &[rx.into()]);
        self.cold_off();

        self.b.switch_to_block(fj);
        let fx = self.b.block_params(fj)[0];
        let (r, ok) = self.exact_int_of(fx);
        let fb = self.blk();
        self.b.set_cold_block(fb);
        self.b.ins().brif(ok, ij, &[r.into()], fb, &[]);
        self.b.switch_to_block(fb);
        self.cold_on();
        self.box_num(a, fx);
        let saved = self.stack.clone();
        self.stack[n - 2] = Opd::Mem;
        self.stack.truncate(n - 1);
        self.emit_ibail(pc + 1);
        self.stack = saved;
        self.cold_off();

        self.b.switch_to_block(ij);
        let p = self.b.block_params(ij)[0];
        self.stack[n - 2] = Opd::Int(p);
    }

    pub(super) fn emit_getelem(&mut self, n: usize, borrowed: Option<Value>, wn: bool) {
        self.materialize_ref(n - 1);
        let a = self.pos(n - 2);
        let ab = borrowed.unwrap_or(a);
        let Some(l) = self.layout.filter(|_| !self.compact) else {
            if borrowed.is_some() {
                self.copy_val(a, ab);
            }
            self.materialize(n - 1);
            if self.hof_skip.is_some() {
                self.hof_slow(n, a);
                return;
            }
            self.helper_stmt("ov_f_getelem_ic", &[], a, false);
            return;
        };
        if wn && self.forin_vars.is_empty() && self.hof_skip.is_none() && self.want_int(n) {
            self.emit_getelem_int(n, a, ab, borrowed, &l);
            return;
        }
        if !wn && self.forin_vars.is_empty() && self.hof_skip.is_none() && self.want_cond() {
            self.emit_getelem_cond(n, a, ab, borrowed, &l);
            return;
        }
        let slow = self.blk();
        let join = self.blk();
        if wn {
            self.b.append_block_param(join, types::F64);
        }
        let o = if borrowed.is_some() { self.guard_plain_memo(&l, ab, slow) } else { self.guard_plain(&l, ab, slow) };
        if matches!(self.stack[n - 1], Opd::Mem) {
            self.str_get(&l, o, n, a, slow, join, wn);
        }
        let key = self.num_key(n - 1, slow);
        let (ii, ep) = self.elem_idx(&l, o, key, slow);
        let kind = self.b.ins().load(types::I8, TRUSTED, o, l.elems_kind as i32);
        let valb = self.blk();
        let typed = self.blk();
        self.b.ins().brif(kind, typed, &[], valb, &[]);
        self.b.switch_to_block(valb);
        let off = self.b.ins().imul_imm(ii, VSZ as i64);
        let el = self.b.ins().iadd(ep, off);
        let vt = self.load_tag(el);
        let rd = self.blk();
        if wn {
            let ok = self.tag_cmp(vt, 3);
            self.br(ok, rd, slow);
        } else {
            let isobj = self.tag_cmp(vt, 7);
            let chk = self.blk();
            self.b.ins().brif(isobj, rd, &[], chk, &[]);
            self.b.switch_to_block(chk);
            let ok = self.value_ok(vt, el);
            self.br(ok, rd, slow);
        }
        self.b.switch_to_block(rd);
        if wn {
            let x = self.unbox_num(el);
            self.b.ins().jump(join, &[x.into()]);
            self.b.switch_to_block(typed);
            self.typed_read(ii, ep, kind, a, slow, join, true);
            self.emit_getelem_slow(n, a, ab, borrowed, slow, join, true);
            self.stack[n - 2] = Opd::Num(self.b.block_params(join)[0]);
            return;
        }
        let w = self.b.ins().load(types::I64, TRUSTED, el, 0);
        if borrowed.is_none() {
            self.drop_obj_in(a, o);
        }
        self.b.ins().store(TRUSTED, w, a, 0);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(typed);
        self.typed_read(ii, ep, kind, a, slow, join, false);

        self.emit_getelem_slow(n, a, ab, borrowed, slow, join, false);
    }

    pub(super) fn emit_forof_index(&mut self, a: Value, out: Value, cont: ir::Block, slow: ir::Block) {
        let Some(l) = self.layout else {
            self.b.ins().jump(slow, &[]);
            return;
        };
        let w0 = self.load_word(a);
        let isint = self.is_int_word(w0);
        let c0 = self.blk();
        self.br(isint, c0, slow);
        self.b.switch_to_block(c0);
        let i = self.int_word_value(w0);
        let arr = self.b.ins().iadd_imm(a, VSZ as i64);
        let o = self.load_obj(arr);
        let len = self.b.ins().load(types::I64, TRUSTED, o, l.elems_len as i32);
        let inr = self.b.ins().icmp(IntCC::UnsignedLessThan, i, len);
        let small = self.b.ins().icmp_imm(IntCC::SignedLessThan, i, i32::MAX as i64);
        let ok = self.b.ins().band(inr, small);
        let c1 = self.blk();
        self.br(ok, c1, slow);
        self.b.switch_to_block(c1);
        let ep = self.b.ins().load(types::I64, TRUSTED, o, l.elems_ptr as i32);
        let kind = self.b.ins().load(types::I8, TRUSTED, o, l.elems_kind as i32);
        let valb = self.blk();
        let typed = self.blk();
        let bump = self.blk();
        self.b.ins().brif(kind, typed, &[], valb, &[]);
        self.b.switch_to_block(valb);
        let off = self.b.ins().imul_imm(i, VSZ as i64);
        let el = self.b.ins().iadd(ep, off);
        let vt = self.load_tag(el);
        let rd = self.blk();
        let isobj = self.tag_cmp(vt, 7);
        let chk = self.blk();
        self.b.ins().brif(isobj, rd, &[], chk, &[]);
        self.b.switch_to_block(chk);
        let vok = self.value_ok(vt, el);
        self.br(vok, rd, slow);
        self.b.switch_to_block(rd);
        let w = self.b.ins().load(types::I64, TRUSTED, el, 0);
        self.b.ins().store(TRUSTED, w, out, 0);
        self.b.ins().jump(bump, &[]);
        self.b.switch_to_block(typed);
        self.typed_read(i, ep, kind, out, slow, bump, false);
        self.b.switch_to_block(bump);
        let i1 = self.b.ins().iadd_imm(i, 1);
        let i1 = self.b.ins().ireduce(types::I32, i1);
        self.box_i32(a, i1);
        self.b.ins().jump(cont, &[]);
    }

    fn word_slot(&mut self, l: &Layout, o: Value, kw: Value, sh: Value, op: u8, kind: u8, miss: ir::Block) -> Value {
        use overture_engine::poly_ic::*;
        let words = self.b.ins().load(types::I64, TRUSTED, self.vm, overture_engine::fast::VM_WORDS);
        let w1 = self.blk();
        self.b.ins().brif(words, w1, &[], miss, &[]);
        self.b.switch_to_block(w1);
        let s3 = self.b.ins().ushr_imm(sh, 3);
        let k3 = self.b.ins().ushr_imm(kw, 3);
        let kr = self.b.ins().rotl_imm(k3, 23);
        let x = self.b.ins().bxor(s3, kr);
        let x = self.b.ins().bxor_imm(x, (op as i64) << 9);
        let h = self.b.ins().imul_imm(x, WORD_MUL as i64);
        let ix = self.b.ins().ushr_imm(h, (64 - WORD_BITS) as i64);
        let off = self.b.ins().imul_imm(ix, WE_SIZE as i64);
        let m = self.b.ins().iadd(words, off);
        let mop = self.b.ins().load(types::I8, TRUSTED, m, WE_OP);
        let okop = self.b.ins().icmp_imm(IntCC::Equal, mop, op as i64 + 1);
        let mkw = self.b.ins().load(types::I64, TRUSTED, m, WE_KW);
        let okkw = self.b.ins().icmp(IntCC::Equal, mkw, kw);
        let msh = self.b.ins().load(types::I64, TRUSTED, m, WE_E + ENT_SHAPE);
        let oksh = self.b.ins().icmp(IntCC::Equal, msh, sh);
        let mdp = self.b.ins().load(types::I8, TRUSTED, m, WE_E + ENT_DEPTH);
        let okdp = self.b.ins().icmp_imm(IntCC::Equal, mdp, 0);
        let mkd = self.b.ins().load(types::I8, TRUSTED, m, WE_E + ENT_KIND);
        let okkd = self.b.ins().icmp_imm(IntCC::Equal, mkd, kind as i64);
        let a1 = self.b.ins().band(okop, okkw);
        let a2 = self.b.ins().band(oksh, okdp);
        let a3 = self.b.ins().band(a1, a2);
        let all = self.b.ins().band(a3, okkd);
        let w2 = self.blk();
        self.br(all, w2, miss);
        self.b.switch_to_block(w2);
        let mix = self.b.ins().load(types::I32, TRUSTED, m, WE_E + ENT_IDX);
        let mix = self.b.ins().uextend(types::I64, mix);
        let vp = self.b.ins().load(types::I64, TRUSTED, o, l.vals_ptr as i32);
        let off = self.b.ins().imul_imm(mix, l.prop_size as i64);
        self.b.ins().iadd(vp, off)
    }

    fn str_get(&mut self, l: &Layout, o: Value, n: usize, a: Value, slow: ir::Block, join: ir::Block, wn: bool) {
        use overture_engine::fast::VM_FORIN_HINT;
        let vm = self.vm;
        let k = self.pos(n - 1);
        let hb = self.blk();
        let nb = self.blk();
        let rd = self.blk();
        let wb = self.blk();
        self.b.append_block_param(rd, types::I64);
        let isstr = self.tag_eq(k, 5);
        self.br(isstr, hb, nb);
        self.b.switch_to_block(hb);
        let kw = self.load_word(k);
        let sh = self.load_shape(o, l);
        if self.forin_vars.is_empty() {
            self.b.ins().jump(wb, &[]);
        } else {
            let c1 = self.blk();
            let c2 = self.blk();
            let hk = self.b.ins().load(types::I64, TRUSTED, vm, VM_FORIN_HINT + 8);
            let keq = self.b.ins().icmp(IntCC::Equal, kw, hk);
            self.br(keq, c1, wb);
            self.b.switch_to_block(c1);
            let hs = self.b.ins().load(types::I64, TRUSTED, vm, VM_FORIN_HINT);
            let seq = self.b.ins().icmp(IntCC::Equal, sh, hs);
            self.br(seq, c2, wb);
            self.b.switch_to_block(c2);
            let ix = self.b.ins().load(types::I64, TRUSTED, vm, VM_FORIN_HINT + 16);
            let vp = self.b.ins().load(types::I64, TRUSTED, o, l.vals_ptr as i32);
            let off = self.b.ins().imul_imm(ix, l.prop_size as i64);
            let fslot = self.b.ins().iadd(vp, off);
            self.b.ins().jump(rd, &[fslot.into()]);
        }
        self.b.switch_to_block(wb);
        let wslot = self.word_slot(l, o, kw, sh, overture_engine::poly_ic::Op::Get as u8, overture_engine::poly_ic::G_DATA, slow);
        self.b.ins().jump(rd, &[wslot.into()]);
        self.b.switch_to_block(rd);
        let slot = self.b.block_params(rd)[0];
        let vt = self.load_tag(slot);
        let ok = self.value_ok(vt, slot);
        let rd2 = self.blk();
        self.br(ok, rd2, slow);
        self.b.switch_to_block(rd2);
        if wn {
            let x = self.load_num_checked(slot, slow);
            self.b.ins().jump(join, &[x.into()]);
        } else {
            let w0 = self.b.ins().load(types::I64, TRUSTED, slot, 0);
            self.b.ins().store(TRUSTED, w0, a, 0);
            self.b.ins().jump(join, &[]);
        }
        self.b.switch_to_block(nb);
    }

    fn str_set(&mut self, l: &Layout, o: Value, n: usize, a: Value, ab: Value, stmt: bool, owned: bool, slow: ir::Block, join: ir::Block) {
        let k = self.pos(n - 2);
        let v = self.pos(n - 1);
        let hb = self.blk();
        let nb = self.blk();
        let isstr = self.tag_eq(k, 5);
        self.br(isstr, hb, nb);
        self.b.switch_to_block(hb);
        let kw = self.load_word(k);
        let sh = self.load_shape(o, l);
        let slot = self.word_slot(l, o, kw, sh, overture_engine::poly_ic::Op::Set as u8, overture_engine::poly_ic::S_DATA, slow);
        match self.stack[n - 1] {
            Opd::Int(x) => self.box_int(slot, x),
            _ => self.store_set_value(slot, n - 1, v, ab),
        }
        self.store_tag(k, 0);
        self.setprop_tail(a, o, slot, owned, stmt);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(nb);
    }

    fn hof_slow(&mut self, n: usize, a: Value) {
        let Some(t) = self.hof_skip.take() else { return };
        let vm = self.vm;
        let st = self.call("ov_f_hofelem", &[vm, a]).unwrap();
        let skipb = self.blk();
        let okb = self.blk();
        self.b.ins().brif(st, skipb, &[], okb, &[]);
        self.b.switch_to_block(skipb);
        for k in 0..n - 2 {
            self.spill_operand(k);
        }
        let tb = self.target(t);
        self.b.ins().jump(tb, &[]);
        self.b.switch_to_block(okb);
    }

    fn ta_head(&mut self, l: &Layout, a: Value, generic: ir::Block) -> Value {
        let c1 = self.blk();
        let isobj = self.is_obj_tag(a);
        self.br(isobj, c1, generic);
        self.b.switch_to_block(c1);
        let o = self.load_obj(a);
        let tag = self.b.ins().load(types::I8, TRUSTED, o, l.ta_tag_off as i32);
        let tag = self.b.ins().uextend(types::I32, tag);
        let is = self.b.ins().icmp_imm(IntCC::Equal, tag, l.ta_tag as i64);
        let c2 = self.blk();
        self.br(is, c2, generic);
        self.b.switch_to_block(c2);
        let view = self.b.ins().load(types::I64, TRUSTED, o, l.ta_view as i32);
        let vm = self.vm;
        let epp = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_TA_EPOCH);
        let cur = self.b.ins().load(types::I64, TRUSTED, epp, 0);
        let ve = self.b.ins().load(types::I64, TRUSTED, view, l.v_epoch as i32);
        let fresh = self.b.ins().icmp(IntCC::Equal, cur, ve);
        let c3 = self.blk();
        self.br(fresh, c3, generic);
        self.b.switch_to_block(c3);
        view
    }

    fn ta_index_f64(&mut self, kf: Value, generic: ir::Block) -> Value {
        let ii = self.b.ins().fcvt_to_sint_sat(types::I64, kf);
        let back = self.b.ins().fcvt_from_sint(types::F64, ii);
        let exact = self.b.ins().fcmp(FloatCC::Equal, back, kf);
        let c5 = self.blk();
        self.br(exact, c5, generic);
        self.b.switch_to_block(c5);
        ii
    }

    fn ta_bounds(&mut self, l: &Layout, view: Value, ii: Value, size: i64, generic: ir::Block) {
        let len = self.b.ins().load(types::I64, TRUSTED, view, l.v_len as i32);
        let inr = if size == 1 {
            self.b.ins().icmp(IntCC::UnsignedLessThan, ii, len)
        } else {
            let room = self.b.ins().iadd_imm_s(len, -size);
            let ge = self.b.ins().icmp_imm(IntCC::SignedGreaterThanOrEqual, room, 0);
            let le = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, ii, room);
            self.b.ins().band(ge, le)
        };
        let c6 = self.blk();
        self.br(inr, c6, generic);
        self.b.switch_to_block(c6);
    }

    fn ta_enter(&mut self, l: &Layout, a: Value, key_slot: Value, generic: ir::Block) -> (Value, Value) {
        let view = self.ta_head(l, a, generic);
        let isnum = self.tag_eq(key_slot, 3);
        let c4 = self.blk();
        self.br(isnum, c4, generic);
        self.b.switch_to_block(c4);
        let kf = self.unbox_num(key_slot);
        let ii = self.ta_index_f64(kf, generic);
        self.ta_bounds(l, view, ii, 1, generic);
        (view, ii)
    }

    pub(super) fn buf_receiver_ok(&mut self, l: &Layout, a: Value, generic: ir::Block) -> Value {
        let view = self.ta_head(l, a, generic);
        let kind = self.b.ins().load(types::I8, TRUSTED, view, l.v_kind as i32);
        let is_u8 = self.b.ins().icmp_imm(IntCC::Equal, kind, 1);
        let c1 = self.blk();
        self.br(is_u8, c1, generic);
        self.b.switch_to_block(c1);
        view
    }

    pub(super) fn buf_access(&mut self, l: &Layout, id: u8, view: Value, off: Value, off_const: Option<i64>, val: Option<Value>, generic: ir::Block) -> Option<Value> {
        let info = overture_engine::builtins::stdnative::buffer::intr_info(id)?;
        let size = info.size as i64;
        let ii = match off_const {
            Some(c) => self.b.ins().iconst(types::I64, c),
            None => self.ta_index_f64(off, generic),
        };
        self.ta_bounds(l, view, ii, size, generic);
        let ptr = self.b.ins().load(types::I64, TRUSTED, view, l.v_ptr as i32);
        let addr = self.b.ins().iadd(ptr, ii);
        let mf = ir::MemFlagsData::new().with_notrap();
        let ity = match size {
            1 => types::I8,
            2 => types::I16,
            4 => types::I32,
            _ => types::I64,
        };
        if !info.write {
            let raw = self.b.ins().load(ity, mf, addr, 0);
            let raw = if info.be && size > 1 { self.b.ins().bswap(raw) } else { raw };
            let x = match info.kind {
                2 => {
                    let f = if size == 4 {
                        let f = self.b.ins().bitcast(types::F32, ir::MemFlagsData::new(), raw);
                        self.b.ins().fpromote(types::F64, f)
                    } else {
                        self.b.ins().bitcast(types::F64, ir::MemFlagsData::new(), raw)
                    };
                    self.canon_f64(f)
                }
                1 => {
                    let w = if size == 4 { raw } else { self.b.ins().sextend(types::I32, raw) };
                    self.b.ins().fcvt_from_sint(types::F64, w)
                }
                _ => {
                    let w = if size == 4 { self.b.ins().uextend(types::I64, raw) } else { self.b.ins().uextend(types::I32, raw) };
                    self.b.ins().fcvt_from_sint(types::F64, w)
                }
            };
            return Some(x);
        }
        let x = val?;
        let w = self.b.ins().load(types::I8, TRUSTED, view, l.v_w as i32);
        let c3 = self.blk();
        self.b.ins().brif(w, c3, &[], generic, &[]);
        self.b.switch_to_block(c3);
        let raw = if info.kind == 2 {
            if size == 4 {
                let f = self.b.ins().fdemote(types::F32, x);
                self.b.ins().bitcast(types::I32, ir::MemFlagsData::new(), f)
            } else {
                self.b.ins().bitcast(types::I64, ir::MemFlagsData::new(), x)
            }
        } else {
            let iv = self.ta_index_f64(x, generic);
            let bits = size * 8;
            let shifted = if info.kind == 1 { self.b.ins().iadd_imm_s(iv, 1i64 << (bits - 1)) } else { iv };
            let inr = self.b.ins().icmp_imm(IntCC::UnsignedLessThanOrEqual, shifted, (1i64 << bits) - 1);
            let c5 = self.blk();
            self.br(inr, c5, generic);
            self.b.switch_to_block(c5);
            self.b.ins().ireduce(ity, iv)
        };
        let raw = if info.be && size > 1 { self.b.ins().bswap(raw) } else { raw };
        self.b.ins().store(mf, raw, addr, 0);
        let end = self.b.ins().iadd_imm_s(ii, size);
        Some(self.b.ins().fcvt_from_sint(types::F64, end))
    }

    pub(super) fn inline_buf(&mut self, l: &Layout, base: usize, argc: u32, a: Value, id: u8, join: ir::Block, fallback: ir::Block) {
        let Some(info) = overture_engine::builtins::stdnative::buffer::intr_info(id) else {
            self.b.ins().jump(fallback, &[]);
            return;
        };
        if l.ta_tag_off == 0 || !overture_base::options().opt_typed_elems {
            self.b.ins().jump(fallback, &[]);
            return;
        }
        let (nargs, off_idx) = if info.write { (2u32, 1u32) } else { (1u32, 0u32) };
        if argc > nargs || (info.write && argc == 0) {
            self.b.ins().jump(fallback, &[]);
            return;
        }
        let this = self.pos(base + 1);
        let view = self.buf_receiver_ok(l, this, fallback);
        let off = if argc > off_idx {
            let slot = self.pos(base + 2 + off_idx as usize);
            let isnum = self.tag_eq(slot, 3);
            let c = self.blk();
            self.br(isnum, c, fallback);
            self.b.switch_to_block(c);
            self.unbox_num(slot)
        } else {
            self.b.ins().f64const(0.0)
        };
        let val = if info.write {
            let slot = self.pos(base + 2);
            let isnum = self.tag_eq(slot, 3);
            let c = self.blk();
            self.br(isnum, c, fallback);
            self.b.switch_to_block(c);
            Some(self.unbox_num(slot))
        } else {
            None
        };
        let Some(r) = self.buf_access(l, id, view, off, None, val, fallback) else {
            self.b.ins().jump(fallback, &[]);
            return;
        };
        self.box_num(a, r);
        self.b.ins().jump(join, &[]);
    }

    fn typed_get_try(&mut self, n: usize, a: Value, wn: bool, join: ir::Block) {
        let Some(l) = self.layout else { return };
        if l.ta_tag_off == 0 || !overture_base::options().opt_typed_elems {
            return;
        }
        let generic = self.blk();
        let key_slot = self.pos(n - 1);
        let (view, ii) = self.ta_enter(&l, a, key_slot, generic);
        let ptr = self.b.ins().load(types::I64, TRUSTED, view, l.v_ptr as i32);
        let kind = self.b.ins().load(types::I8, TRUSTED, view, l.v_kind as i32);
        let kind = self.b.ins().uextend(types::I32, kind);
        let done = self.blk();
        self.b.append_block_param(done, types::F64);
        let table: [(i64, i64, ir::Type, bool); 8] = [
            (9, 3, types::F64, true),
            (5, 2, types::I32, true),
            (1, 0, types::I8, false),
            (6, 2, types::I32, false),
            (0, 0, types::I8, true),
            (3, 1, types::I16, true),
            (4, 1, types::I16, false),
            (8, 2, types::F32, true),
        ];
        for (code, shift, ty, signed) in table {
            let hit = self.blk();
            let next = self.blk();
            let is = self.b.ins().icmp_imm(IntCC::Equal, kind, code);
            self.br(is, hit, next);
            self.b.switch_to_block(hit);
            let off = self.b.ins().ishl_imm(ii, shift);
            let addr = self.b.ins().iadd(ptr, off);
            let x = if ty == types::F64 {
                let f = self.b.ins().load(types::F64, TRUSTED, addr, 0);
                self.canon_f64(f)
            } else if ty == types::F32 {
                let f = self.b.ins().load(types::F32, TRUSTED, addr, 0);
                let f = self.b.ins().fpromote(types::F64, f);
                self.canon_f64(f)
            } else {
                let v = self.b.ins().load(ty, TRUSTED, addr, 0);
                if ty == types::I32 && !signed {
                    let w = self.b.ins().uextend(types::I64, v);
                    self.b.ins().fcvt_from_sint(types::F64, w)
                } else if ty == types::I32 {
                    self.b.ins().fcvt_from_sint(types::F64, v)
                } else if signed {
                    let w = self.b.ins().sextend(types::I32, v);
                    self.b.ins().fcvt_from_sint(types::F64, w)
                } else {
                    let w = self.b.ins().uextend(types::I32, v);
                    self.b.ins().fcvt_from_sint(types::F64, w)
                }
            };
            self.b.ins().jump(done, &[x.into()]);
            self.b.switch_to_block(next);
        }
        self.b.ins().jump(generic, &[]);
        self.b.switch_to_block(done);
        let x = self.b.block_params(done)[0];
        if wn {
            self.b.ins().jump(join, &[x.into()]);
        } else {
            self.box_num(a, x);
            self.b.ins().jump(join, &[]);
        }
        self.b.switch_to_block(generic);
    }

    fn typed_set_try(&mut self, n: usize, stmt: bool, a: Value, join: ir::Block) {
        let Some(l) = self.layout else { return };
        if l.ta_tag_off == 0 || !overture_base::options().opt_typed_elems {
            return;
        }
        let generic = self.blk();
        let key_slot = self.pos(n - 2);
        let (view, ii) = self.ta_enter(&l, a, key_slot, generic);
        let val_slot = self.pos(n - 1);
        let isnum = self.tag_eq(val_slot, 3);
        let c1 = self.blk();
        self.br(isnum, c1, generic);
        self.b.switch_to_block(c1);
        let x = self.unbox_num(val_slot);
        let w = self.b.ins().load(types::I8, TRUSTED, view, l.v_w as i32);
        let c2 = self.blk();
        self.b.ins().brif(w, c2, &[], generic, &[]);
        self.b.switch_to_block(c2);
        let ptr = self.b.ins().load(types::I64, TRUSTED, view, l.v_ptr as i32);
        let kind = self.b.ins().load(types::I8, TRUSTED, view, l.v_kind as i32);
        let kind = self.b.ins().uextend(types::I32, kind);
        let done = self.blk();
        let ax = self.b.ins().fabs(x);
        let lim = self.b.ins().f64const(9.0e18);
        let small = self.b.ins().fcmp(FloatCC::LessThan, ax, lim);
        let fl = self.blk();
        let int = self.blk();
        let is_f64 = self.b.ins().icmp_imm(IntCC::Equal, kind, 9);
        let c3 = self.blk();
        self.br(is_f64, fl, c3);
        self.b.switch_to_block(fl);
        let off = self.b.ins().ishl_imm(ii, 3);
        let addr = self.b.ins().iadd(ptr, off);
        self.b.ins().store(TRUSTED, x, addr, 0);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(c3);
        let is_f32 = self.b.ins().icmp_imm(IntCC::Equal, kind, 8);
        let f32b = self.blk();
        self.br(is_f32, f32b, int);
        self.b.switch_to_block(f32b);
        let f = self.b.ins().fdemote(types::F32, x);
        let off = self.b.ins().ishl_imm(ii, 2);
        let addr = self.b.ins().iadd(ptr, off);
        self.b.ins().store(TRUSTED, f, addr, 0);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(int);
        let c4 = self.blk();
        self.br(small, c4, generic);
        self.b.switch_to_block(c4);
        let iv = self.b.ins().fcvt_to_sint_sat(types::I64, x);
        let table: [(&[i64], i64, ir::Type); 3] = [(&[5, 6], 2, types::I32), (&[3, 4], 1, types::I16), (&[0, 1], 0, types::I8)];
        for (codes, shift, ty) in table {
            let hit = self.blk();
            let next = self.blk();
            let mut cond = self.b.ins().icmp_imm(IntCC::Equal, kind, codes[0]);
            let c = self.b.ins().icmp_imm(IntCC::Equal, kind, codes[1]);
            cond = self.b.ins().bor(cond, c);
            self.br(cond, hit, next);
            self.b.switch_to_block(hit);
            let v = self.b.ins().ireduce(ty, iv);
            let off = self.b.ins().ishl_imm(ii, shift);
            let addr = self.b.ins().iadd(ptr, off);
            self.b.ins().store(TRUSTED, v, addr, 0);
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(next);
        }
        self.b.ins().jump(generic, &[]);
        self.b.switch_to_block(done);
        if stmt {
            self.store_tag(a, 0);
        } else {
            self.box_num(a, x);
        }
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(generic);
    }

    fn emit_getelem_slow(&mut self, n: usize, a: Value, ab: Value, borrowed: Option<Value>, slow: ir::Block, join: ir::Block, wn: bool) {
        self.b.switch_to_block(slow);
        self.b.set_cold_block(slow);
        self.cold_on();
        self.spill_key(n - 1);
        if borrowed.is_some() {
            self.copy_val(a, ab);
        }
        let hof = self.hof_skip.is_some();
        if !hof && !wn {
            let kp = self.pos(n - 1);
            let kn = self.tag_eq(kp, 3);
            let tryb = self.blk();
            let rest = self.blk();
            self.br(kn, tryb, rest);
            self.b.switch_to_block(tryb);
            let x = self.unbox_num(kp);
            self.str_char_at(a, x, a, join, rest);
            self.b.switch_to_block(rest);
        }
        if !hof {
            self.typed_get_try(n, a, wn, join);
        }
        if hof {
            self.hof_slow(n, a);
        } else {
            let (vm, exc) = (self.vm, self.exc());
            let st = self.call("ov_f_getelem_ic", &[vm, a, exc]).unwrap();
            self.check(st);
        }
        if wn {
            let t = self.tag_eq(a, 3);
            let numb = self.blk();
            let bailb = self.blk();
            self.br(t, numb, bailb);
            self.b.switch_to_block(bailb);
            let resume = self.cur_pc + 1;
            self.emit_bail_ex(resume, !hof);
            self.b.switch_to_block(numb);
            let x = self.unbox_num(a);
            self.b.ins().jump(join, &[x.into()]);
        } else {
            self.b.ins().jump(join, &[]);
        }
        self.cold_off();
        self.b.switch_to_block(join);
    }

    pub(super) fn emit_setelem(&mut self, n: usize, stmt: bool, borrowed: Option<Value>) {
        self.materialize_ref(n - 1);
        self.materialize_ref(n - 2);
        let a = self.pos(n - 3);
        let ab = borrowed.unwrap_or(a);
        let Some(l) = self.layout.filter(|_| !self.compact) else {
            if borrowed.is_some() {
                self.copy_val(a, ab);
            }
            for k in 0..3 {
                self.materialize(n - 1 - k);
            }
            self.helper_stmt("ov_f_setelem_ic", &[], a, true);
            if stmt {
                self.store_tag(a, 0);
            }
            return;
        };
        let slow = self.blk();
        let join = self.blk();
        let o = if borrowed.is_some() { self.guard_plain_memo(&l, ab, slow) } else { self.guard_plain(&l, ab, slow) };
        if matches!(self.stack[n - 2], Opd::Mem) {
            self.str_set(&l, o, n, a, ab, stmt, borrowed.is_none(), slow, join);
        }
        let key = self.num_key(n - 2, slow);
        let (ii, ep) = self.elem_idx(&l, o, key, slow);
        let kind = self.b.ins().load(types::I8, TRUSTED, o, l.elems_kind as i32);
        let valb = self.blk();
        let typed = self.blk();
        self.b.ins().brif(kind, typed, &[], valb, &[]);
        self.b.switch_to_block(valb);
        let off = self.b.ins().imul_imm(ii, VSZ as i64);
        let el = self.b.ins().iadd(ep, off);
        let he = self.word_eq(el, overture_engine::value::EMPTY_BITS);
        let wr = self.blk();
        let hb = self.blk();
        self.br(he, hb, wr);
        self.b.switch_to_block(hb);
        self.hole_guard(&l, o, slow);
        let dict = self.b.ins().load(types::I64, TRUSTED, o, l.dict as i32);
        let nodict = self.blk();
        self.b.ins().brif(dict, slow, &[], nodict, &[]);
        self.b.switch_to_block(nodict);
        let avp = self.b.ins().load(types::I64, TRUSTED, o, l.vals_ptr as i32);
        let alen = self.unbox_num(avp);
        let idxf = self.b.ins().fcvt_from_sint(types::F64, ii);
        let below = self.b.ins().fcmp(FloatCC::LessThan, idxf, alen);
        let inl = self.blk();
        self.br(below, inl, slow);
        self.b.switch_to_block(inl);
        self.b.ins().jump(wr, &[]);
        self.b.switch_to_block(wr);
        let v = self.pos(n - 1);
        match self.stack[n - 1] {
            Opd::Num(x) => {
                self.box_num(el, x);
            }
            Opd::Bool(x) => {
                self.store_bool(el, x);
            }
            Opd::Int(x) => {
                self.box_int(el, x);
            }
            _ => {
                self.gc_barrier(o);
                self.gc_touch(&l, o, ii);
                self.copy_val(el, v);
            }
        }
        let mem_v = matches!(self.stack[n - 1], Opd::Mem);
        if borrowed.is_none() {
            self.drop_obj_in(a, o);
        }
        if stmt {
            if borrowed.is_none() {
                self.store_tag(a, 0);
            }
        } else {
            self.copy_val(a, el);
        }
        if mem_v {
            self.store_tag(v, 0);
        }
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(typed);
        self.typed_write(n, stmt, borrowed.is_none(), ii, ep, kind, a, slow, join);

        self.b.switch_to_block(slow);
        self.b.set_cold_block(slow);
        self.cold_on();
        self.spill_key(n - 2);
        self.spill_key(n - 1);
        if borrowed.is_some() {
            self.copy_val(a, ab);
        }
        self.typed_set_try(n, stmt, a, join);
        let (vm, ctx, exc) = (self.vm, self.ctx, self.exc());
        let st = self.call("ov_f_setelem_ic", &[vm, ctx, a, exc]).unwrap();
        self.check(st);
        if stmt {
            self.store_tag(a, 0);
        }
        self.b.ins().jump(join, &[]);
        self.cold_off();
        self.b.switch_to_block(join);
    }

    fn hole_guard(&mut self, l: &Layout, o: Value, slow: ir::Block) {
        let vm = self.vm;
        let arr = self.b.ins().load(types::I8, TRUSTED, o, l.array as i32);
        let ext = self.b.ins().load(types::I8, TRUSTED, o, l.extensible as i32);
        let sp = self.b.ins().load(types::I8, TRUSTED, o, l.sparse as i32);
        let nsp = self.b.ins().bxor_imm_u(sp, 1);
        let c1 = self.b.ins().band(arr, ext);
        let c2 = self.b.ins().band(c1, nsp);
        let b1 = self.blk();
        self.br(c2, b1, slow);
        self.b.switch_to_block(b1);
        let pw = self.b.ins().load(types::I64, TRUSTED, o, l.proto as i32);
        let apw = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_AP_WORD);
        let eq = self.b.ins().icmp(IntCC::Equal, pw, apw);
        let b2 = self.blk();
        self.br(eq, b2, slow);
        self.b.switch_to_block(b2);
        let app = self.obj_ptr(pw);
        let ael = self.b.ins().load(types::I64, TRUSTED, app, l.elems_len as i32);
        let asp = self.b.ins().load(types::I8, TRUSTED, app, l.sparse as i32);
        let az = self.b.ins().icmp_imm(IntCC::Equal, ael, 0);
        let ansp = self.b.ins().bxor_imm_u(asp, 1);
        let aok = self.b.ins().band(az, ansp);
        let b3 = self.blk();
        self.br(aok, b3, slow);
        self.b.switch_to_block(b3);
        let opw = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_OP_WORD);
        let app_proto = self.b.ins().load(types::I64, TRUSTED, app, l.proto as i32);
        let eq2 = self.b.ins().icmp(IntCC::Equal, app_proto, opw);
        let b4 = self.blk();
        self.br(eq2, b4, slow);
        self.b.switch_to_block(b4);
        let opp = self.obj_ptr(opw);
        let oel = self.b.ins().load(types::I64, TRUSTED, opp, l.elems_len as i32);
        let osp = self.b.ins().load(types::I8, TRUSTED, opp, l.sparse as i32);
        let oz = self.b.ins().icmp_imm(IntCC::Equal, oel, 0);
        let onsp = self.b.ins().bxor_imm_u(osp, 1);
        let ook = self.b.ins().band(oz, onsp);
        let b5 = self.blk();
        self.br(ook, b5, slow);
        self.b.switch_to_block(b5);
    }

    fn elem_i32(&mut self, n: usize, slow: ir::Block) -> Value {
        let min = i32::MIN as i64;
        match self.stack[n - 1] {
            Opd::Int(x) => {
                let xi = self.b.ins().ireduce(types::I32, x);
                let back = self.b.ins().sextend(types::I64, xi);
                let same = self.b.ins().icmp(IntCC::Equal, back, x);
                let nm = self.b.ins().icmp_imm(IntCC::NotEqual, xi, min);
                let ok = self.b.ins().band(same, nm);
                let c = self.blk();
                self.br(ok, c, slow);
                self.b.switch_to_block(c);
                xi
            }
            Opd::Num(x) => {
                let (xi, ok) = self.i32_exact(x);
                let c = self.blk();
                self.br(ok, c, slow);
                self.b.switch_to_block(c);
                xi
            }
            Opd::Mem => {
                let v = self.pos(n - 1);
                let w = self.b.ins().load(types::I64, TRUSTED, v, 0);
                let join = self.b.create_block();
                self.b.append_block_param(join, types::I32);
                let ib = self.b.create_block();
                let db = self.blk();
                let isint = self.is_int_word(w);
                self.b.ins().brif(isint, ib, &[], db, &[]);
                self.b.switch_to_block(ib);
                let xi = self.b.ins().ireduce(types::I32, w);
                let nm = self.b.ins().icmp_imm(IntCC::NotEqual, xi, min);
                let c = self.blk();
                self.br(nm, c, slow);
                self.b.switch_to_block(c);
                self.b.ins().jump(join, &[xi.into()]);
                self.b.switch_to_block(db);
                let t = self.tag_eq(v, 3);
                let c = self.blk();
                self.br(t, c, slow);
                self.b.switch_to_block(c);
                let x = self.b.ins().bitcast(types::F64, ir::MemFlagsData::new(), w);
                let (xi, ok) = self.i32_exact(x);
                let c = self.blk();
                self.br(ok, c, slow);
                self.b.switch_to_block(c);
                self.b.ins().jump(join, &[xi.into()]);
                self.b.switch_to_block(join);
                self.b.block_params(join)[0]
            }
            _ => {
                let c = self.blk();
                self.b.ins().jump(slow, &[]);
                self.b.switch_to_block(c);
                self.b.ins().iconst(types::I32, 0)
            }
        }
    }

    fn typed_write(&mut self, n: usize, stmt: bool, clear: bool, ii: Value, ep: Value, kind: Value, a: Value, slow: ir::Block, join: ir::Block) {
        let kd = self.blk();
        let kb = self.blk();
        let isd = self.b.ins().icmp_imm(IntCC::Equal, kind, 1);
        let kn = self.blk();
        let ki = self.blk();
        self.b.ins().brif(isd, kd, &[], kn, &[]);
        self.b.switch_to_block(kn);
        let isi = self.b.ins().icmp_imm(IntCC::Equal, kind, 3);
        self.b.ins().brif(isi, ki, &[], kb, &[]);
        self.b.switch_to_block(ki);
        let xi = self.elem_i32(n, slow);
        let off = self.b.ins().imul_imm(ii, 4);
        let addr = self.b.ins().iadd(ep, off);
        let old = self.b.ins().load(types::I32, TRUSTED, addr, 0);
        let hole = self.b.ins().icmp_imm(IntCC::Equal, old, overture_engine::elems::HOLE_INT as i64);
        let wr = self.blk();
        self.b.ins().brif(hole, slow, &[], wr, &[]);
        self.b.switch_to_block(wr);
        self.b.ins().store(TRUSTED, xi, addr, 0);
        if stmt {
            if clear {
                self.store_tag(a, 0);
            }
        } else {
            self.box_i32(a, xi);
        }
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(kd);
        let x = match self.stack[n - 1] {
            Opd::Num(x) => x,
            Opd::Int(x) => self.b.ins().fcvt_from_sint(types::F64, x),
            Opd::Mem => {
                let v = self.pos(n - 1);
                let t = self.tag_eq(v, 3);
                let c = self.blk();
                self.br(t, c, slow);
                self.b.switch_to_block(c);
                self.unbox_num(v)
            }
            _ => {
                let c = self.blk();
                self.b.ins().jump(slow, &[]);
                self.b.switch_to_block(c);
                self.b.ins().f64const(0.0)
            }
        };
        let off = self.b.ins().imul_imm(ii, 8);
        let addr = self.b.ins().iadd(ep, off);
        let bits = self.b.ins().load(types::I64, TRUSTED, addr, 0);
        let hole = self.b.ins().icmp_imm(IntCC::Equal, bits, overture_engine::elems::HOLE_BITS as i64);
        let wr = self.blk();
        self.b.ins().brif(hole, slow, &[], wr, &[]);
        self.b.switch_to_block(wr);
        self.b.ins().store(TRUSTED, x, addr, 0);
        if stmt {
            if clear {
                self.store_tag(a, 0);
            }
        } else {
            self.box_num(a, x);
        }
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(kb);
        let bx = match self.stack[n - 1] {
            Opd::Bool(x) => x,
            Opd::Mem => {
                let v = self.pos(n - 1);
                let t = self.tag_eq(v, 2);
                let c = self.blk();
                self.br(t, c, slow);
                self.b.switch_to_block(c);
                self.b.ins().load(types::I8, TRUSTED, v, 0)
            }
            _ => {
                let c = self.blk();
                self.b.ins().jump(slow, &[]);
                self.b.switch_to_block(c);
                self.b.ins().iconst(types::I8, 0)
            }
        };
        let addr = self.b.ins().iadd(ep, ii);
        let old = self.b.ins().load(types::I8, TRUSTED, addr, 0);
        let hole = self.b.ins().icmp_imm(IntCC::Equal, old, overture_engine::elems::HOLE_BOOL as i64);
        let wr = self.blk();
        self.b.ins().brif(hole, slow, &[], wr, &[]);
        self.b.switch_to_block(wr);
        self.b.ins().store(TRUSTED, bx, addr, 0);
        if stmt {
            if clear {
                self.store_tag(a, 0);
            }
        } else {
            self.store_bool(a, bx);
        }
        self.b.ins().jump(join, &[]);
    }
}
