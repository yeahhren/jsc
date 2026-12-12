// Ported from JavaScriptCore bytecode/AccessCase.cpp, bytecode/InlineCacheCompiler.cpp, bytecode/InlineAccess.cpp, bytecode/InstanceOfAccessCase.cpp and ftl/FTLLowerDFGToB3.cpp (compileMultiGetByOffset, compileMultiPutByOffset, compileInstanceOf), BSD-2-Clause, Copyright Apple Inc.
use super::ic::{KIND_ABSENT, KIND_OWN_READ, KIND_OWN_WRITE, KIND_PROTO_DEEP, KIND_PROTO_READ, KIND_STR_PROTO};
use super::{fast_sig, Emitter, Opd, TRUSTED, VSZ};
use crate::r6emit::cl::ir::condcodes::IntCC;
use crate::r6emit::cl::ir::{self, types, InstBuilder, StackSlotData, StackSlotKind, Value};
use overture_engine::fast_ic::{KIND_HAS_ABSENT, KIND_HAS_OWN, KIND_HAS_PROTO, PC_H2, PC_HOLDER, PC_IDX, PC_KIND, PC_SHAPE};
use overture_engine::layout::Layout;
use overture_engine::poly_ic::{ACC_GET, ENT_HOLDER, ENT_SET, G_ABSENT, G_DATA, G_GETTER, H_FALSE, H_TRUE, IE_P1, IE_PIDX, IE_SET, IE_SIZE, IE_T, IE_TSH, INST_ENTS, INST_MUL, POLY_ENTS, S_ADD, S_DATA};

const MAX_CASES: usize = POLY_ENTS + 1;
const RECV_MIN: usize = 2;
const WALK_MAX: i64 = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Case {
    Own { shape: usize, idx: u32 },
    Proto { shape: usize, ent: usize, p1: usize, idx: u32 },
    Getter { shape: usize, ent: usize, p1: usize, idx: u32, f: crate::AccFn },
    Miss { shape: usize, ent: usize, p1: usize },
    Has { shape: usize, ent: usize, p1: usize, yes: bool },
    Mono { shape: usize },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Acc {
    Get,
    Put,
    Has,
}

impl Case {
    fn shape(&self) -> usize {
        match *self {
            Case::Own { shape, .. } | Case::Proto { shape, .. } | Case::Getter { shape, .. } | Case::Miss { shape, .. } | Case::Has { shape, .. } | Case::Mono { shape } => shape,
        }
    }

    fn simple(&self) -> bool {
        matches!(self, Case::Own { .. } | Case::Mono { .. })
    }
}

impl<'a, 'b> Emitter<'a, 'b> {
    fn cases_on(&self) -> bool {
        self.tier2 && !self.compact && self.layout.is_some() && self.fb.is_some() && overture_base::options().opt_access_cases && overture_base::options().opt_poly_inline
    }

    fn case_site(&self) -> Option<usize> {
        match self.memo.get(&(2u8, self.cur_pc)).copied() {
            Some(super::Site::Addr(a)) => Some(a as usize),
            _ => None,
        }
    }

    fn collect_cases(&self, op: Acc, want_num: bool) -> Option<Vec<Case>> {
        if !self.cases_on() {
            return None;
        }
        let site = self.case_site()?;
        let f = self.fb.as_ref()?;
        let poly = f.poly(site)?;
        if poly.mega {
            return None;
        }
        let mut v: Vec<Case> = Vec::new();
        let push = |c: Case, v: &mut Vec<Case>| {
            if !v.contains(&c) {
                v.push(c);
            }
        };
        if let Some(m) = f.peek_prop(site).filter(|m| m.shape > RECV_MIN && m.kind != 0) {
            let k = m.kind as i64;
            match op {
                Acc::Get if k == KIND_OWN_READ => push(Case::Own { shape: m.shape, idx: m.idx }, &mut v),
                Acc::Get if k == KIND_PROTO_READ || k == KIND_PROTO_DEEP || (k == KIND_ABSENT && !want_num) => push(Case::Mono { shape: m.shape }, &mut v),
                Acc::Get if k == KIND_STR_PROTO => return None,
                Acc::Put if k == KIND_OWN_WRITE => push(Case::Own { shape: m.shape, idx: m.idx }, &mut v),
                Acc::Put => return None,
                Acc::Has if m.kind == KIND_HAS_OWN => push(Case::Own { shape: m.shape, idx: 0 }, &mut v),
                Acc::Has if m.kind == KIND_HAS_PROTO || m.kind == KIND_HAS_ABSENT => push(Case::Mono { shape: m.shape }, &mut v),
                _ => {}
            }
        }
        let link = self.can_link();
        for e in &poly.ents {
            if op == Acc::Put && e.kind == S_ADD {
                return None;
            }
            if e.shape <= RECV_MIN {
                continue;
            }
            let c = match op {
                Acc::Get if e.kind == G_DATA && e.depth == 0 => Some(Case::Own { shape: e.shape, idx: e.idx }),
                Acc::Get if e.kind == G_DATA && e.armed && e.holder != 0 => Some(Case::Proto { shape: e.shape, ent: e.addr, p1: e.p1, idx: e.idx }),
                Acc::Get if e.kind == G_GETTER && e.armed && e.holder != 0 && link => e.getter.filter(|g| unsafe { !(*(g.code as *const overture_engine::bytecode::FuncCode)).is_class_constructor }).map(|g| Case::Getter { shape: e.shape, ent: e.addr, p1: e.p1, idx: e.idx, f: g }),
                Acc::Get if e.kind == G_ABSENT && e.armed && !want_num => Some(Case::Miss { shape: e.shape, ent: e.addr, p1: e.p1 }),
                Acc::Put if e.kind == S_DATA && e.depth == 0 => Some(Case::Own { shape: e.shape, idx: e.idx }),
                Acc::Has if e.kind == H_TRUE && e.depth == 0 => Some(Case::Own { shape: e.shape, idx: 0 }),
                Acc::Has if (e.kind == H_TRUE || e.kind == H_FALSE) && e.armed => Some(Case::Has { shape: e.shape, ent: e.addr, p1: e.p1, yes: e.kind == H_TRUE }),
                _ => None,
            };
            if let Some(c) = c {
                push(c, &mut v);
            }
        }
        if v.is_empty() || v.len() > MAX_CASES {
            return None;
        }
        if op == Acc::Put {
            if v.len() < 2 {
                return None;
            }
        } else if v.len() == 1 && v[0].simple() {
            return None;
        }
        Some(v)
    }

    pub(super) fn get_cases(&self, want_num: bool) -> Option<Vec<Case>> {
        self.collect_cases(Acc::Get, want_num)
    }

    pub(super) fn put_cases(&self) -> Option<Vec<Case>> {
        self.collect_cases(Acc::Put, false)
    }

    pub(super) fn has_cases(&self) -> Option<Vec<Case>> {
        self.collect_cases(Acc::Has, false)
    }

    fn case_head(&mut self, l: &Layout, a: Value, flag: u32, slow: ir::Block) -> (Value, Value, Value) {
        let isobj = self.is_obj_tag(a);
        let c0 = self.blk();
        self.br(isobj, c0, slow);
        self.b.switch_to_block(c0);
        let o = self.load_obj(a);
        let nm = self.b.ins().load(types::I8, TRUSTED, o, flag as i32);
        let c1 = self.blk();
        self.br(nm, c1, slow);
        self.b.switch_to_block(c1);
        let sh = self.load_shape(o, l);
        let pk = self.b.ins().load(types::I64, TRUSTED, o, l.proto as i32);
        (o, sh, pk)
    }

    fn case_armed(&mut self, ent: usize, p1: usize, pk: Value, next: ir::Block) {
        let e = self.b.ins().iconst(types::I64, ent as i64);
        let set = self.b.ins().load(types::I64, TRUSTED, e, ENT_SET);
        let same = self.b.ins().icmp_imm(IntCC::Equal, pk, p1 as i64);
        let live = self.b.ins().icmp_imm(IntCC::NotEqual, set, 0);
        let ok = self.b.ins().band(live, same);
        let c = self.blk();
        self.br(ok, c, next);
        self.b.switch_to_block(c);
    }

    fn case_holder(&mut self, ent: usize) -> Value {
        let e = self.b.ins().iconst(types::I64, ent as i64);
        let hw = self.b.ins().load(types::I64, TRUSTED, e, ENT_HOLDER);
        self.obj_ptr(hw)
    }

    fn case_slot(&mut self, l: &Layout, holder: Value, idx: u32) -> Value {
        let vp = self.b.ins().load(types::I64, TRUSTED, holder, l.vals_ptr as i32);
        self.b.ins().iadd_imm_s(vp, idx as i64 * l.prop_size as i64)
    }

    fn case_dispatch(&mut self, sh: Value, cases: &[Case], slow: ir::Block, mut body: impl FnMut(&mut Self, &Case, ir::Block)) {
        let n = cases.len();
        for (k, c) in cases.iter().enumerate() {
            let next = if k + 1 == n { slow } else { self.blk() };
            let hit = self.blk();
            let eq = self.b.ins().icmp_imm(IntCC::Equal, sh, c.shape() as i64);
            self.br(eq, hit, next);
            self.b.switch_to_block(hit);
            body(self, c, next);
            if k + 1 < n {
                self.b.switch_to_block(next);
            }
        }
    }

    fn mono_live(&mut self, cache: Value, shape: usize, next: ir::Block) -> Value {
        let cs = self.b.ins().load(types::I64, TRUSTED, cache, PC_SHAPE);
        let eq = self.b.ins().icmp_imm(IntCC::Equal, cs, shape as i64);
        let c = self.blk();
        self.br(eq, c, next);
        self.b.switch_to_block(c);
        self.b.ins().load(types::I32, TRUSTED, cache, PC_KIND)
    }

    fn mono_proto(&mut self, cache: Value, pk: Value, next: ir::Block) {
        let h2 = self.b.ins().load(types::I64, TRUSTED, cache, PC_H2);
        let same = self.b.ins().icmp(IntCC::Equal, pk, h2);
        let c = self.blk();
        self.br(same, c, next);
        self.b.switch_to_block(c);
    }

    pub(super) fn access_get(&mut self, idx: u32, i: usize, dst: Value, a: Value, borrowed: Option<Value>, cache: Value, l: &Layout, want_num: bool, cases: Vec<Case>, slow: ir::Block, join: ir::Block) {
        let hit = self.blk();
        self.b.append_block_param(hit, types::I64);
        let post = self.blk();
        let (o, sh, pk) = self.case_head(l, a, l.named, slow);
        let mut used = (false, false);
        let live = self.blk();
        self.case_dispatch(sh, &cases, live, |s, c, next| match *c {
            Case::Own { idx, .. } => {
                let slot = s.case_slot(l, o, idx);
                s.b.ins().jump(hit, &[slot.into()]);
                used.0 = true;
            }
            Case::Proto { ent, p1, idx, .. } => {
                s.case_armed(ent, p1, pk, next);
                let h = s.case_holder(ent);
                let slot = s.case_slot(l, h, idx);
                s.b.ins().jump(hit, &[slot.into()]);
                used.0 = true;
            }
            Case::Miss { ent, p1, .. } => {
                s.case_armed(ent, p1, pk, next);
                s.store_tag(dst, 0);
                s.b.ins().jump(join, &[]);
            }
            Case::Getter { ent, p1, idx, f, .. } => {
                s.case_armed(ent, p1, pk, next);
                let h = s.case_holder(ent);
                let slot = s.case_slot(l, h, idx);
                s.case_getter(slot, a, dst, f, next, post);
                used.1 = true;
            }
            Case::Mono { shape } => {
                let kind = s.mono_live(cache, shape, next);
                let isp = s.b.ins().icmp_imm(IntCC::Equal, kind, KIND_PROTO_READ);
                let isd = s.b.ins().icmp_imm(IntCC::Equal, kind, KIND_PROTO_DEEP);
                let anyp = s.b.ins().bor(isp, isd);
                let pb = s.blk();
                let nb = s.blk();
                s.br(anyp, pb, nb);
                s.b.switch_to_block(pb);
                s.mono_proto(cache, pk, next);
                let hw = s.b.ins().load(types::I64, TRUSTED, cache, PC_HOLDER);
                let hp = s.obj_ptr(hw);
                let vp = s.b.ins().load(types::I64, TRUSTED, hp, l.vals_ptr as i32);
                let ix = s.b.ins().load(types::I32, TRUSTED, cache, PC_IDX);
                let ix = s.b.ins().uextend(types::I64, ix);
                let off = s.b.ins().imul_imm(ix, l.prop_size as i64);
                let slot = s.b.ins().iadd(vp, off);
                s.b.ins().jump(hit, &[slot.into()]);
                used.0 = true;
                s.b.switch_to_block(nb);
                if want_num {
                    s.b.ins().jump(next, &[]);
                } else {
                    let isa = s.b.ins().icmp_imm(IntCC::Equal, kind, KIND_ABSENT);
                    let ab = s.blk();
                    s.br(isa, ab, next);
                    s.b.switch_to_block(ab);
                    s.mono_proto(cache, pk, next);
                    s.store_tag(dst, 0);
                    s.b.ins().jump(join, &[]);
                }
            }
            Case::Has { .. } => {
                s.b.ins().jump(next, &[]);
            }
        });
        self.b.switch_to_block(live);
        let cs = self.b.ins().load(types::I64, TRUSTED, cache, PC_SHAPE);
        let same = self.b.ins().icmp(IntCC::Equal, cs, sh);
        let lk = self.blk();
        self.br(same, lk, slow);
        self.b.switch_to_block(lk);
        let kind = self.b.ins().load(types::I32, TRUSTED, cache, PC_KIND);
        let own = self.b.ins().icmp_imm(IntCC::Equal, kind, KIND_OWN_READ);
        let lo = self.blk();
        self.br(own, lo, slow);
        self.b.switch_to_block(lo);
        let vp = self.b.ins().load(types::I64, TRUSTED, o, l.vals_ptr as i32);
        let ix = self.b.ins().load(types::I32, TRUSTED, cache, PC_IDX);
        let ix = self.b.ins().uextend(types::I64, ix);
        let off = self.b.ins().imul_imm(ix, l.prop_size as i64);
        let lslot = self.b.ins().iadd(vp, off);
        self.b.ins().jump(hit, &[lslot.into()]);
        used.0 = true;
        if used.0 {
            self.b.switch_to_block(hit);
            let slot = self.b.block_params(hit)[0];
            if want_num {
                let x = self.load_num_checked(slot, slow);
                self.b.ins().jump(join, &[x.into()]);
            } else {
                let vt = self.load_tag(slot);
                let ok = self.value_ok(vt, slot);
                let rd = self.blk();
                self.br(ok, rd, slow);
                self.b.switch_to_block(rd);
                let w = self.b.ins().load(types::I64, TRUSTED, slot, 0);
                self.b.ins().store(TRUSTED, w, dst, 0);
                self.b.ins().jump(join, &[]);
            }
        }
        if used.1 {
            self.b.switch_to_block(post);
            if want_num {
                let t = self.tag_eq(dst, 3);
                let numb = self.blk();
                self.cold_on();
                let bailb = self.blk();
                self.cold_off();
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
        }
        self.emit_getprop_slow(idx, dst, a, borrowed, cache, slow, join, want_num, true);
        if want_num {
            self.stack[i] = Opd::Num(self.b.block_params(join)[0]);
        }
    }

    fn case_getter(&mut self, slot: Value, recv: Value, dst: Value, f: crate::AccFn, next: ir::Block, post: ir::Block) {
        let vt = self.load_tag(slot);
        let isacc = self.b.ins().icmp_imm(IntCC::Equal, vt, overture_engine::property::T_ACC as i64);
        let c0 = self.blk();
        self.br(isacc, c0, next);
        self.b.switch_to_block(c0);
        let w = self.b.ins().load(types::I64, TRUSTED, slot, 0);
        let ap = self.mask_ptr(w);
        let g = self.b.ins().load(types::I64, TRUSTED, ap, ACC_GET);
        let same = self.b.ins().icmp_imm(IntCC::Equal, g, f.fun as i64);
        let vm = self.vm;
        let vr = self.b.ins().load(types::I32, TRUSTED, vm, overture_engine::fast::VM_REALM);
        let rok = self.b.ins().icmp_imm(IntCC::Equal, vr, f.realm as i64);
        let code = self.b.ins().iconst(types::I64, f.code as i64);
        let ff = self.b.ins().load(types::I64, TRUSTED, code, overture_engine::fast::FC_FAST);
        let has = self.b.ins().icmp_imm(IntCC::NotEqual, ff, 0);
        let depth = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_DEPTH);
        let max = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_MAX_DEPTH);
        let room = self.b.ins().icmp(IntCC::UnsignedLessThan, depth, max);
        let k1 = self.b.ins().band(same, rok);
        let k2 = self.b.ins().band(has, room);
        let ok = self.b.ins().band(k1, k2);
        let c1 = self.blk();
        self.br(ok, c1, next);
        self.b.switch_to_block(c1);
        let tmp = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 2 * VSZ as u32, 3));
        let ta = self.b.ins().stack_addr(types::I64, tmp, 0);
        self.copy_val(ta, recv);
        let out = self.b.ins().iadd_imm_s(ta, VSZ as i64);
        let d1 = self.b.ins().iadd_imm_s(depth, 1);
        self.b.ins().store(TRUSTED, d1, vm, overture_engine::fast::VM_DEPTH);
        let cx = self.b.ins().stack_addr(types::I64, self.ctx_ss, 0);
        self.b.ins().store(TRUSTED, code, cx, 0);
        let env = self.b.ins().iconst(types::I64, f.env as i64);
        self.b.ins().store(TRUSTED, env, cx, 8);
        self.b.ins().store(TRUSTED, ta, cx, 16);
        let keep = self.b.ins().iadd_imm_s(cx, 40);
        self.b.ins().store(TRUSTED, keep, cx, 24);
        let zero = self.b.ins().iconst(types::I64, 0);
        self.b.ins().store(TRUSTED, zero, cx, 32);
        let fw = self.b.ins().iconst(types::I64, f.fun as i64);
        self.b.ins().store(TRUSTED, fw, cx, 40);
        let argc = self.iconst32(0);
        self.pre_call();
        let sig = self.b.import_signature(fast_sig(self.cc));
        let c = self.b.ins().call_indirect(sig, ff, &[vm, cx, out, argc, out]);
        let st = self.b.inst_results(c)[0];
        self.b.ins().store(TRUSTED, depth, vm, overture_engine::fast::VM_DEPTH);
        self.cold_on();
        let err = self.blk();
        self.cold_off();
        let okb = self.blk();
        self.b.ins().brif(st, err, &[], okb, &[]);
        self.b.switch_to_block(err);
        let exc = self.exc();
        self.copy_val(exc, out);
        self.store_tag(out, 0);
        self.b.ins().jump(self.unwind, &[]);
        self.b.switch_to_block(okb);
        let r = self.b.ins().load(types::I64, TRUSTED, out, 0);
        self.b.ins().store(TRUSTED, r, dst, 0);
        self.b.ins().jump(post, &[]);
    }

    pub(super) fn access_put(&mut self, idx: u32, n: usize, stmt: bool, borrowed: Option<Value>, a: Value, ab: Value, cache: Value, l: &Layout, cases: Vec<Case>, slow: ir::Block, join: ir::Block) {
        for c in &cases {
            self.kill_if_math_shape(c.shape() as u64);
        }
        let v = self.pos(n - 1);
        let wb = self.blk();
        self.b.append_block_param(wb, types::I64);
        let (o, sh, _) = self.case_head(l, ab, l.plain, slow);
        self.case_dispatch(sh, &cases, slow, |s, c, next| match *c {
            Case::Own { idx, .. } => {
                let slot = s.case_slot(l, o, idx);
                s.b.ins().jump(wb, &[slot.into()]);
            }
            _ => {
                s.b.ins().jump(next, &[]);
            }
        });
        self.b.switch_to_block(wb);
        let slot = self.b.block_params(wb)[0];
        self.store_set_value(slot, n - 1, v, ab);
        self.setprop_tail(a, o, slot, borrowed.is_none(), stmt);
        self.b.ins().jump(join, &[]);
        self.emit_setprop_slow(idx, n, stmt, borrowed, a, ab, cache, slow, join, true);
    }

    pub(super) fn access_has(&mut self, a: Value, cache: Value, cases: Vec<Case>, hit: ir::Block, miss: ir::Block) {
        let l = self.layout.unwrap();
        let (_o, sh, pk) = self.case_head(&l, a, l.named, miss);
        self.case_dispatch(sh, &cases, miss, |s, c, next| match *c {
            Case::Own { .. } => {
                let one = s.b.ins().iconst(types::I8, 1);
                s.b.ins().jump(hit, &[one.into()]);
            }
            Case::Has { ent, p1, yes, .. } => {
                s.case_armed(ent, p1, pk, next);
                let r = s.b.ins().iconst(types::I8, yes as i64);
                s.b.ins().jump(hit, &[r.into()]);
            }
            Case::Mono { shape } => {
                let kind = s.mono_live(cache, shape, next);
                let isp = s.b.ins().icmp_imm(IntCC::Equal, kind, KIND_HAS_PROTO as i64);
                let isa = s.b.ins().icmp_imm(IntCC::Equal, kind, KIND_HAS_ABSENT as i64);
                let anyk = s.b.ins().bor(isp, isa);
                let c = s.blk();
                s.br(anyk, c, next);
                s.b.switch_to_block(c);
                s.mono_proto(cache, pk, next);
                s.b.ins().jump(hit, &[isp.into()]);
            }
            _ => {
                s.b.ins().jump(next, &[]);
            }
        });
    }

    pub(super) fn instanceof_on(&self) -> bool {
        !self.compact && self.layout.is_some() && overture_base::options().opt_instanceof_inline
    }

    pub(super) fn emit_instanceof_inline(&mut self, n: usize) {
        let l = self.layout.unwrap();
        let dst = self.pos(n - 2);
        let c = self.pos(n - 1);
        let slow = self.blk();
        let join = self.blk();
        self.b.append_block_param(join, types::I8);
        let isobj = self.is_obj_tag(c);
        let c0 = self.blk();
        self.br(isobj, c0, slow);
        self.b.switch_to_block(c0);
        let cw = self.load_word(c);
        let cp = self.obj_ptr(cw);
        let vm = self.vm;
        let tab = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_INST);
        let c1 = self.blk();
        self.br(tab, c1, slow);
        self.b.switch_to_block(c1);
        let h = self.b.ins().ushr_imm(cw, 4);
        let h = self.b.ins().imul_imm(h, INST_MUL as i64);
        let h = self.b.ins().ushr_imm(h, 7);
        let h = self.b.ins().band_imm(h, (INST_ENTS - 1) as i64);
        let off = self.b.ins().imul_imm(h, IE_SIZE as i64);
        let e = self.b.ins().iadd(tab, off);
        let set = self.b.ins().load(types::I64, TRUSTED, e, IE_SET);
        let et = self.b.ins().load(types::I64, TRUSTED, e, IE_T);
        let live = self.b.ins().icmp_imm(IntCC::NotEqual, set, 0);
        let same = self.b.ins().icmp(IntCC::Equal, et, cw);
        let k1 = self.b.ins().band(live, same);
        let c2 = self.blk();
        self.br(k1, c2, slow);
        self.b.switch_to_block(c2);
        let tsh = self.b.ins().load(types::I64, TRUSTED, e, IE_TSH);
        let csh = self.load_shape(cp, &l);
        let shok = self.b.ins().icmp(IntCC::Equal, csh, tsh);
        let ep1 = self.b.ins().load(types::I64, TRUSTED, e, IE_P1);
        let cpr = self.b.ins().load(types::I64, TRUSTED, cp, l.proto as i32);
        let prok = self.b.ins().icmp(IntCC::Equal, cpr, ep1);
        let k2 = self.b.ins().band(shok, prok);
        let c3 = self.blk();
        self.br(k2, c3, slow);
        self.b.switch_to_block(c3);
        let no = self.b.ins().iconst(types::I8, 0);
        let yes = self.b.ins().iconst(types::I8, 1);
        let oobj = self.is_obj_tag(dst);
        let c4 = self.blk();
        self.b.ins().brif(oobj, c4, &[], join, &[no.into()]);
        self.b.switch_to_block(c4);
        let pidx = self.b.ins().load(types::I32, TRUSTED, e, IE_PIDX);
        let pidx = self.b.ins().uextend(types::I64, pidx);
        let vp = self.b.ins().load(types::I64, TRUSTED, cp, l.vals_ptr as i32);
        let poff = self.b.ins().imul_imm(pidx, l.prop_size as i64);
        let pslot = self.b.ins().iadd(vp, poff);
        let pobj = self.is_obj_tag(pslot);
        let c5 = self.blk();
        self.br(pobj, c5, slow);
        self.b.switch_to_block(c5);
        let pw = self.load_word(pslot);
        let pp = self.obj_ptr(pw);
        let op = self.load_obj(dst);
        let onm = self.b.ins().load(types::I8, TRUSTED, op, l.named as i32);
        let lp = self.blk();
        self.b.append_block_param(lp, types::I64);
        self.b.append_block_param(lp, types::I64);
        let zero = self.b.ins().iconst(types::I64, 0);
        self.b.ins().brif(onm, lp, &[op.into(), zero.into()], slow, &[]);
        self.b.switch_to_block(lp);
        let cur = self.b.block_params(lp)[0];
        let cnt = self.b.block_params(lp)[1];
        let pr = self.b.ins().load(types::I64, TRUSTED, cur, l.proto as i32);
        let s1 = self.blk();
        self.b.ins().brif(pr, s1, &[], join, &[no.into()]);
        self.b.switch_to_block(s1);
        let np = self.obj_ptr(pr);
        let hit = self.b.ins().icmp(IntCC::Equal, np, pp);
        let s2 = self.blk();
        self.b.ins().brif(hit, join, &[yes.into()], s2, &[]);
        self.b.switch_to_block(s2);
        let nm = self.b.ins().load(types::I8, TRUSTED, np, l.named as i32);
        let c1n = self.b.ins().iadd_imm_s(cnt, 1);
        let room = self.b.ins().icmp_imm(IntCC::SignedLessThan, c1n, WALK_MAX);
        let nmok = self.b.ins().icmp_imm(IntCC::NotEqual, nm, 0);
        let go = self.b.ins().band(nmok, room);
        self.b.ins().brif(go, lp, &[np.into(), c1n.into()], slow, &[]);
        self.b.switch_to_block(slow);
        self.cold_on();
        self.b.set_cold_block(slow);
        let exc = self.exc();
        let st = self.call("ov_f_instanceof", &[vm, dst, exc]).unwrap();
        self.check(st);
        let r = self.b.ins().load(types::I8, TRUSTED, dst, 0);
        self.b.ins().jump(join, &[r.into()]);
        self.cold_off();
        self.b.switch_to_block(join);
        let v = self.b.block_params(join)[0];
        self.stack.truncate(n - 2);
        self.stack.push(Opd::Bool(v));
    }
}
