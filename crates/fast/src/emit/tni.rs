use super::ic::Key;
use super::{Emitter, Opd, TRUSTED, VSZ};
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{self, types, InstBuilder, Value};
use overture_engine::bytecode::Op;
use overture_engine::tni::{self, lower, Decl, Holder, Ty};

pub(super) struct TniSite {
    pub cands: Vec<u32>,
    pub ns: bool,
}

fn holder_of(name: &[u16]) -> Option<Holder> {
    let s = String::from_utf16_lossy(name);
    match s.as_str() {
        "Math" => Some(Holder::Math),
        "Number" => Some(Holder::Number),
        "JSON" => Some(Holder::Json),
        "Object" => Some(Holder::ObjectCtor),
        _ => None,
    }
}

impl<'a, 'b> Emitter<'a, 'b> {
    pub(super) fn tni_site(&self, pc: usize, argc: u32) -> Option<TniSite> {
        if !overture_base::options().opt_tni || self.pure_self.is_some() || self.resumable {
            return None;
        }
        let code = self.code;
        let plan = self.plan;
        let d = plan.depth[pc];
        if d < argc as i32 + 2 {
            return None;
        }
        let base = d - (argc as i32 + 2);
        let mut q = pc;
        let mut steps = 0;
        while q > 0 && steps < 64 {
            q -= 1;
            steps += 1;
            if plan.depth[q] < 0 || plan.leaders[q + 1] {
                return None;
            }
            if plan.depth[q] == base && q + 2 <= pc {
                if let (Op::GetGlobal(s), Some(Op::Undefined)) = (&code.ops[q], code.ops.get(q + 1)) {
                    if plan.depth[q + 2] == base + 2 {
                        let name = code.strs.get(*s as usize)?.units().to_vec();
                        let cands: Vec<u32> = tni::candidates(&name, argc).into_iter().filter(|i| tni::decl(*i).holder == Holder::Global).collect();
                        return (!cands.is_empty()).then_some(TniSite { cands, ns: true });
                    }
                }
            }
            if plan.depth[q] == base + 1 && q + 3 <= pc {
                if let (Op::Dup, Some(Op::GetProp(s)), Some(Op::Swap)) = (&code.ops[q], code.ops.get(q + 1), code.ops.get(q + 2)) {
                    if plan.depth[q + 3] != base + 2 {
                        return None;
                    }
                    let name = code.strs.get(*s as usize)?.units().to_vec();
                    let ns_holder = match (q > 0 && !plan.leaders[q]).then(|| &code.ops[q - 1]) {
                        Some(Op::GetGlobal(g)) => code.strs.get(*g as usize).and_then(|n| holder_of(&n.units())),
                        _ => None,
                    };
                    let cands: Vec<u32> = tni::candidates(&name, argc)
                        .into_iter()
                        .filter(|i| {
                            let h = tni::decl(*i).holder;
                            match ns_holder {
                                Some(nh) => h == nh,
                                None => matches!(h, Holder::StringProto | Holder::ArrayProto | Holder::MapProto | Holder::SetProto | Holder::BufferProto | Holder::BufferCtor),
                            }
                        })
                        .collect();
                    return (!cands.is_empty()).then_some(TniSite { cands, ns: ns_holder.is_some() });
                }
            }
        }
        None
    }

    fn tni_f64_param(&mut self, opd: Opd, a: Value, fail: ir::Block) -> Value {
        match opd {
            Opd::Num(x) => x,
            Opd::Int(x) => self.int_to_f64(x),
            Opd::Bool(x) => {
                let w = self.b.ins().uextend(types::I32, x);
                self.b.ins().fcvt_from_uint(types::F64, w)
            }
            _ => {
                let t = self.tag_eq(a, 3);
                let ok = self.blk();
                self.b.ins().brif(t, ok, &[], fail, &[]);
                self.b.switch_to_block(ok);
                self.unbox_num(a)
            }
        }
    }

    fn tni_word_param(&mut self, a: Value, tag: Option<i64>, fail: ir::Block) -> Value {
        if let Some(t) = tag {
            let c = self.tag_eq(a, t);
            let ok = self.blk();
            self.b.ins().brif(c, ok, &[], fail, &[]);
            self.b.switch_to_block(ok);
        }
        self.load_word(a)
    }

    fn tni_store_result(&mut self, d: &Decl, a: Value, r: Option<Value>) {
        match (d.ret, r) {
            (Ty::F64, Some(r)) => self.tni_box_f64(a, r),
            (Ty::I32, Some(r)) => self.box_i32(a, r),
            (Ty::Bool, Some(r)) => {
                let b = self.b.ins().icmp_imm_s(IntCC::NotEqual, r, 0);
                self.store_bool(a, b);
            }
            (Ty::Str | Ty::Obj | Ty::Any, Some(r)) => {
                self.b.ins().store(TRUSTED, r, a, 0);
            }
            _ => self.store_tag(a, 0),
        }
    }

    fn tni_exc_check(&mut self, d: &Decl, drops: &dyn Fn(&mut Self)) {
        if !d.eff.throws() {
            return;
        }
        let vm = self.vm;
        let fl = self.b.ins().load(types::I8, TRUSTED, vm, overture_engine::fast::VM_NFLAG);
        let good = self.blk();
        self.cold_on();
        let bad = self.blk();
        self.cold_off();
        self.b.ins().brif(fl, bad, &[], good, &[]);
        self.b.switch_to_block(bad);
        let nret = self.b.ins().iadd_imm_s(vm, overture_engine::fast::VM_NRET as i64);
        let zero8 = self.b.ins().iconst(types::I8, 0);
        self.b.ins().store(TRUSTED, zero8, vm, overture_engine::fast::VM_NFLAG);
        let exc = self.exc();
        self.copy_val(exc, nret);
        self.store_tag(nret, 0);
        drops(self);
        self.b.ins().jump(self.unwind, &[]);
        self.b.switch_to_block(good);
    }

    fn tni_inline_f64(&mut self, d: &Decl, xs: &[Value]) -> Option<Value> {
        let x = *xs.first()?;
        Some(match (d.lower, xs.len()) {
            (lower::SQRT, 1) => self.b.ins().sqrt(x),
            (lower::FLOOR, 1) => self.b.ins().floor(x),
            (lower::CEIL, 1) => self.b.ins().ceil(x),
            (lower::TRUNC, 1) => self.b.ins().trunc(x),
            (lower::ABS, 1) => self.b.ins().fabs(x),
            (lower::FROUND, 1) => {
                let s = self.b.ins().fdemote(types::F32, x);
                self.b.ins().fpromote(types::F64, s)
            }
            (lower::MIN, 2) => self.b.ins().fmin(x, xs[1]),
            (lower::MAX, 2) => self.b.ins().fmax(x, xs[1]),
            _ => return None,
        })
    }

    fn tni_char_code_at(&mut self, s: Value, x: Value, done: ir::Block) {
        let hp = self.mask_ptr(s);
        let len32 = self.b.ins().load(types::I32, TRUSTED, hp, 8);
        let len = self.b.ins().uextend(types::I64, len32);
        let ptr = self.b.ins().load(types::I64, TRUSTED, hp, 16);
        let xi = self.b.ins().fcvt_to_sint_sat(types::I64, x);
        let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, xi, len);
        let read = self.blk();
        let outside = self.blk();
        self.b.ins().brif(inside, read, &[], outside, &[]);
        self.b.switch_to_block(read);
        let off = self.b.ins().ishl_imm_u(xi, 1);
        let addr = self.b.ins().iadd(ptr, off);
        let unit = self.b.ins().load(types::I16, TRUSTED, addr, 16);
        let wide = self.b.ins().uextend(types::I64, unit);
        let r = self.b.ins().fcvt_from_uint(types::F64, wide);
        self.b.ins().jump(done, &[r.into()]);
        self.b.switch_to_block(outside);
        let nan = self.b.ins().f64const(f64::NAN);
        self.b.ins().jump(done, &[nan.into()]);
    }

    fn tni_body(&mut self, id: u32, base: usize, opds: &[Opd], a: Value, fail: ir::Block, join: ir::Block, num: bool) {
        let d = tni::decl(id);
        let vm = self.vm;
        let mut args = vec![vm];
        let this = self.pos(base + 1);
        match d.recv {
            Ty::Void => {}
            Ty::Str => args.push(self.tni_word_param(this, Some(5), fail)),
            Ty::Obj => args.push(self.tni_word_param(this, Some(7), fail)),
            Ty::Any => args.push(self.tni_word_param(this, None, fail)),
            _ => {
                self.b.ins().jump(fail, &[]);
                return;
            }
        }
        let mut fs = Vec::new();
        for (k, ty) in d.params.iter().enumerate() {
            let p = self.pos(base + 2 + k);
            let v = match ty {
                Ty::F64 => {
                    let x = self.tni_f64_param(opds[k], p, fail);
                    fs.push(x);
                    x
                }
                Ty::Str => self.tni_word_param(p, Some(5), fail),
                Ty::Obj => self.tni_word_param(p, Some(7), fail),
                Ty::Any => self.tni_word_param(p, None, fail),
                _ => {
                    self.b.ins().jump(fail, &[]);
                    return;
                }
            };
            args.push(v);
        }
        let nh: Vec<bool> = opds.iter().map(|o| matches!(o, Opd::Num(_) | Opd::Int(_) | Opd::Bool(_))).collect();
        if d.ret == Ty::F64 && fs.len() == d.params.len() {
            if let Some(r) = self.tni_inline_f64(d, &fs) {
                self.tni_num_out(num, a, r, base, &nh, join);
                return;
            }
            if d.lower == lower::CHAR_CODE_AT && d.recv == Ty::Str {
                let done = self.blk();
                self.b.append_block_param(done, types::F64);
                self.tni_char_code_at(args[1], fs[0], done);
                self.b.switch_to_block(done);
                let r = self.b.block_params(done)[0];
                self.tni_num_out(num, a, r, base, &nh, join);
                return;
            }
        }
        if let (lower::ARRAY_PUSH, Some(l), 1) = (d.lower, self.layout, d.params.len()) {
            let ent = self.blk();
            let payload = self.load_word(a);
            self.inline_push(&l, base, a, payload, join, ent);
            self.b.switch_to_block(ent);
        }
        if let (lower::MAP_GET | lower::MAP_HAS | lower::SET_HAS | lower::MAP_SET, Some(l)) = (d.lower, self.layout) {
            if l.host_vt != 0 && l.ent_size != 0 {
                self.cold_on();
                let slow = self.blk();
                self.cold_off();
                self.tni_table_probe(&l, d.lower, args[1], base, a, &nh, join, slow);
                self.b.switch_to_block(slow);
            }
        }
        if d.eff.kills_memos() {
            self.pre_call();
        }
        let f = self.hrefs[d.sym];
        let c = self.b.ins().call(f, &args);
        let r = self.b.inst_results(c).first().copied();
        let nh2 = nh.clone();
        self.tni_exc_check(d, &move |em: &mut Self| {
            em.store_tag(a, 0);
            em.drop_call_args(base, &nh2);
        });
        if let (true, Ty::F64, Some(r)) = (num, d.ret, r) {
            self.tni_num_out(true, a, r, base, &nh, join);
            return;
        }
        self.tni_store_result(d, a, r);
        self.drop_call_args(base, &nh);
        self.b.ins().jump(join, &[]);
    }

    fn tni_mix(&mut self, x: Value) -> Value {
        let s = self.b.ins().ushr_imm(x, 29);
        let y = self.b.ins().bxor(x, s);
        let k = self.b.ins().iconst(types::I64, 0xbf58_476d_1ce4_e5b9u64 as i64);
        let h = self.b.ins().imul(y, k);
        let s2 = self.b.ins().ushr_imm(h, 32);
        let z = self.b.ins().bxor(h, s2);
        self.b.ins().ireduce(types::I32, z)
    }

    #[allow(clippy::too_many_arguments)]
    fn tni_table_walk(&mut self, l: &overture_engine::layout::Layout, dp: Value, bits: Value, h: Value, sp: Option<(Value, Value)>, hit: ir::Block, miss: ir::Block, slow: ir::Block) {
        use overture_engine::value::{TAG_SHIFT, T_STR};
        let nb = self.b.ins().load(types::I64, TRUSTED, dp, l.tbl_nbuckets as i32);
        let empty = self.b.ins().icmp_imm(IntCC::Equal, nb, 0);
        let go = self.blk();
        self.br(empty, miss, go);
        self.b.switch_to_block(go);
        let bp = self.b.ins().load(types::I64, TRUSTED, dp, l.tbl_buckets as i32);
        let ep = self.b.ins().load(types::I64, TRUSTED, dp, l.tbl_ents as i32);
        let mask = self.b.ins().iadd_imm_s(nb, -1);
        let hw = self.b.ins().uextend(types::I64, h);
        let idx = self.b.ins().band(hw, mask);
        let off = self.b.ins().ishl_imm_u(idx, 2);
        let ba = self.b.ins().iadd(bp, off);
        let first = self.b.ins().load(types::I32, TRUSTED, ba, 0);
        let walk = self.blk();
        self.b.append_block_param(walk, types::I32);
        self.b.ins().jump(walk, &[first.into()]);
        self.b.switch_to_block(walk);
        let i = self.b.block_params(walk)[0];
        let none = self.b.ins().icmp_imm(IntCC::Equal, i, -1);
        let look = self.blk();
        self.br(none, miss, look);
        self.b.switch_to_block(look);
        let iw = self.b.ins().uextend(types::I64, i);
        let eo = self.b.ins().imul_imm(iw, l.ent_size as i64);
        let e = self.b.ins().iadd(ep, eo);
        let kb = self.b.ins().load(types::I64, TRUSTED, e, l.ent_key as i32);
        let same = self.b.ins().icmp(IntCC::Equal, kb, bits);
        let differ = self.blk();
        self.b.ins().brif(same, hit, &[e.into()], differ, &[]);
        self.b.switch_to_block(differ);
        let next = self.blk();
        if let Some((plen, pmeta)) = sp {
            let tag = self.b.ins().ushr_imm(kb, TAG_SHIFT as i64);
            let isstr = self.b.ins().icmp_imm(IntCC::Equal, tag, T_STR as i64);
            let s1 = self.blk();
            self.br(isstr, s1, next);
            self.b.switch_to_block(s1);
            let sh = self.mask_ptr(kb);
            let slen = self.b.ins().load(types::I32, TRUSTED, sh, l.str_len as i32);
            let leq = self.b.ins().icmp(IntCC::Equal, slen, plen);
            let s2 = self.blk();
            self.br(leq, s2, next);
            self.b.switch_to_block(s2);
            let smeta = self.b.ins().load(types::I32, TRUSTED, sh, l.str_meta as i32);
            let both = self.b.ins().band(smeta, pmeta);
            let atoms = self.b.ins().band_imm(both, l.str_atom as i64);
            let s3 = self.blk();
            self.br(atoms, next, s3);
            self.b.switch_to_block(s3);
            let hashed = self.b.ins().band_imm(smeta, l.str_hashed as i64);
            let sh2 = self.b.ins().ushr_imm(smeta, l.str_shift as i64);
            let hne = self.b.ins().icmp(IntCC::NotEqual, sh2, h);
            let hz = self.b.ins().icmp_imm(IntCC::NotEqual, hashed, 0);
            let diff = self.b.ins().band(hz, hne);
            self.br(diff, next, slow);
        } else {
            self.b.ins().jump(next, &[]);
        }
        self.b.switch_to_block(next);
        let n = self.b.ins().load(types::I32, TRUSTED, e, l.ent_next as i32);
        self.b.ins().jump(walk, &[n.into()]);
    }

    #[allow(clippy::too_many_arguments)]
    fn tni_table_probe(&mut self, l: &overture_engine::layout::Layout, lw: u16, recv: Value, base: usize, a: Value, nh: &[bool], join: ir::Block, slow: ir::Block) {
        use overture_engine::value::{TAG_SHIFT, T_STR};
        let vm = self.vm;
        let op = self.obj_ptr(recv);
        let ct = self.b.ins().load(types::I8, TRUSTED, op, l.host_cls as i32);
        let isho = self.b.ins().icmp_imm(IntCC::Equal, ct, l.host_tag as i64);
        let c1 = self.blk();
        self.br(isho, c1, slow);
        self.b.switch_to_block(c1);
        let vt = self.b.ins().load(types::I64, TRUSTED, op, l.host_vt as i32);
        let tbl = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_TNI);
        let slot = if lw == lower::SET_HAS { tni::VT_SET } else { tni::VT_MAP };
        let want = self.b.ins().load(types::I64, TRUSTED, tbl, (slot as i32) * VSZ);
        let ok = self.b.ins().icmp(IntCC::Equal, vt, want);
        let c2 = self.blk();
        self.br(ok, c2, slow);
        self.b.switch_to_block(c2);
        let dp = self.b.ins().load(types::I64, TRUSTED, op, l.host_data as i32);
        let kaddr = self.pos(base + 2);
        let kw = self.load_word(kaddr);
        let hit = self.blk();
        self.b.append_block_param(hit, types::I64);
        let miss = self.blk();
        let isint = self.is_int_word(kw);
        let ib = self.blk();
        let db = self.blk();
        let nb = self.blk();
        let numb = self.blk();
        self.b.append_block_param(numb, types::F64);
        self.br(isint, ib, db);
        self.b.switch_to_block(ib);
        let i = self.b.ins().ireduce(types::I32, kw);
        let fi = self.b.ins().fcvt_from_sint(types::F64, i);
        self.b.ins().jump(numb, &[fi.into()]);
        self.b.switch_to_block(db);
        let isdbl = self.b.ins().icmp_imm(IntCC::UnsignedLessThan, kw, overture_engine::value::INT_BASE as i64);
        let fd = self.b.ins().bitcast(types::F64, ir::MemFlagsData::new(), kw);
        self.b.ins().brif(isdbl, numb, &[fd.into()], nb, &[]);
        self.b.switch_to_block(numb);
        let f = self.b.block_params(numb)[0];
        let nan = self.b.ins().fcmp(FloatCC::Unordered, f, f);
        let nb2 = self.blk();
        self.br(nan, slow, nb2);
        self.b.switch_to_block(nb2);
        let fb = self.b.ins().bitcast(types::I64, ir::MemFlagsData::new(), f);
        let zero = self.b.ins().iconst(types::I64, 0);
        let fz = self.b.ins().f64const(0.0);
        let iz = self.b.ins().fcmp(FloatCC::Equal, f, fz);
        let bits = self.b.ins().select(iz, zero, fb);
        let h = self.tni_mix(bits);
        self.tni_table_walk(l, dp, bits, h, None, hit, miss, slow);
        self.b.switch_to_block(nb);
        let tag = self.b.ins().ushr_imm(kw, TAG_SHIFT as i64);
        let isstr = self.b.ins().icmp_imm(IntCC::Equal, tag, T_STR as i64);
        let sb = self.blk();
        self.br(isstr, sb, slow);
        self.b.switch_to_block(sb);
        let sp = self.mask_ptr(kw);
        let pmeta = self.b.ins().load(types::I32, TRUSTED, sp, l.str_meta as i32);
        let hashed = self.b.ins().band_imm(pmeta, l.str_hashed as i64);
        let sb2 = self.blk();
        self.br(hashed, sb2, slow);
        self.b.switch_to_block(sb2);
        let h = self.b.ins().ushr_imm(pmeta, l.str_shift as i64);
        let plen = self.b.ins().load(types::I32, TRUSTED, sp, l.str_len as i32);
        self.tni_table_walk(l, dp, kw, h, Some((plen, pmeta)), hit, miss, slow);
        self.b.switch_to_block(hit);
        let e = self.b.block_params(hit)[0];
        if lw == lower::MAP_SET {
            let va = self.b.ins().iadd_imm_s(e, l.ent_val as i64);
            let src = self.pos(base + 3);
            self.gc_barrier(op);
            if l.tbl_lo != u32::MAX {
                let ep = self.b.ins().load(types::I64, TRUSTED, dp, l.tbl_ents as i32);
                let rel = self.b.ins().isub(e, ep);
                let sz = self.b.ins().iconst(types::I64, l.ent_size as i64);
                let ix = self.b.ins().udiv(rel, sz);
                let ix = self.b.ins().ireduce(types::I32, ix);
                let lo = self.b.ins().load(types::I32, TRUSTED, dp, l.tbl_lo as i32);
                let lower_lo = self.b.ins().icmp(IntCC::UnsignedLessThan, ix, lo);
                let nl = self.b.ins().select(lower_lo, ix, lo);
                self.b.ins().store(TRUSTED, nl, dp, l.tbl_lo as i32);
            }
            self.drop_at(va);
            self.copy_or_clone(va, src);
            let this = self.pos(base + 1);
            self.copy_or_clone(a, this);
            self.drop_call_args(base, nh);
            self.b.ins().jump(join, &[]);
            self.b.switch_to_block(miss);
            self.b.ins().jump(slow, &[]);
            return;
        }
        if lw == lower::MAP_GET {
            let va = self.b.ins().iadd_imm_s(e, l.ent_val as i64);
            self.copy_or_clone(a, va);
        } else {
            let t = self.b.ins().iconst(types::I8, 1);
            self.store_bool(a, t);
        }
        self.drop_call_args(base, nh);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(miss);
        if lw == lower::MAP_GET {
            self.store_tag(a, 0);
        } else {
            let fz = self.b.ins().iconst(types::I8, 0);
            self.store_bool(a, fz);
        }
        self.drop_call_args(base, nh);
        self.b.ins().jump(join, &[]);
    }

    fn tni_num_out(&mut self, num: bool, a: Value, r: Value, base: usize, nh: &[bool], join: ir::Block) {
        if num {
            self.store_tag(a, 0);
            self.drop_call_args(base, nh);
            self.b.ins().jump(join, &[r.into()]);
        } else {
            self.tni_box_f64(a, r);
            self.drop_call_args(base, nh);
            self.b.ins().jump(join, &[]);
        }
    }

    pub(super) fn tni_box_f64(&mut self, a: Value, x: Value) {
        use overture_engine::value::{CANON_NAN, INT_BASE};
        let i = self.b.ins().fcvt_to_sint_sat(types::I32, x);
        let back = self.b.ins().fcvt_from_sint(types::F64, i);
        let eq = self.b.ins().fcmp(FloatCC::Equal, back, x);
        let bits = self.b.ins().bitcast(types::I64, ir::MemFlagsData::new(), x);
        let pos = self.b.ins().icmp_imm_s(IntCC::NotEqual, bits, i64::MIN);
        let ok = self.b.ins().band(eq, pos);
        let wi = self.b.ins().uextend(types::I64, i);
        let wi = self.b.ins().bor_imm_s(wi, INT_BASE as i64);
        let big = self.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, bits, INT_BASE as i64);
        let c = self.b.ins().iconst(types::I64, CANON_NAN as i64);
        let wd = self.b.ins().select(big, c, bits);
        let w = self.b.ins().select(ok, wi, wd);
        self.b.ins().store(TRUSTED, w, a, 0);
    }

    pub(super) fn emit_tni_call(&mut self, pc: usize, base: usize, argc: u32, site: &TniSite) {
        let n = self.stack.len();
        let opds: Vec<Opd> = self.stack[base + 2..n].to_vec();
        for i in base..n {
            self.materialize(i);
        }
        let a = self.pos(base);
        let vm = self.vm;
        let callee = self.load_word(a);
        let tbl = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_TNI);
        let join = self.blk();
        let bail = self.spec && site.ns && site.cands.iter().all(|i| tni::decl(*i).holder == Holder::Math);
        let num = bail && site.cands.iter().all(|i| tni::decl(*i).ret == Ty::F64);
        if num {
            self.b.append_block_param(join, types::F64);
        }
        self.cold_on();
        let generic = self.blk();
        self.cold_off();
        for (k, &id) in site.cands.iter().enumerate() {
            let w = self.b.ins().load(types::I64, TRUSTED, tbl, (id as i32) * VSZ);
            let hit = self.b.ins().icmp(IntCC::Equal, callee, w);
            let yes = self.blk();
            let next = if k + 1 < site.cands.len() { self.blk() } else { generic };
            self.b.ins().brif(hit, yes, &[], next, &[]);
            self.b.switch_to_block(yes);
            self.tni_body(id, base, &opds, a, generic, join, num);
            if next != generic {
                self.b.switch_to_block(next);
            }
        }
        self.b.switch_to_block(generic);
        if bail {
            self.emit_bail_ex(pc, false);
        } else {
            self.emit_call_generic(base, argc);
            self.b.ins().jump(join, &[]);
        }
        self.b.switch_to_block(join);
        self.stack.truncate(base);
        if num {
            let r = self.b.block_params(join)[0];
            self.stack.push(Opd::Num(r));
        } else {
            self.stack.push(Opd::Mem);
        }
    }

    pub(super) fn emit_tni_op(&mut self, id: u32, argc: u32) {
        let d = tni::decl(id);
        let n = self.stack.len();
        let base = n - argc as usize;
        if d.lower == lower::IS_EMPTY && argc == 1 {
            self.emit_tni_is_empty(base);
            return;
        }
        if matches!(d.lower, lower::HAS_DENSE | lower::DENSE_GET | lower::DENSE_READ) && argc == 2 && self.layout.is_some() {
            self.emit_tni_dense(id, base);
            return;
        }
        if d.lower == lower::CREATE_DATA_PROP && argc == 3 && self.layout.is_some() {
            self.emit_tni_append(id, base);
            return;
        }
        let opds: Vec<Opd> = self.stack[base..n].to_vec();
        for i in base..n {
            self.materialize(i);
        }
        let a = self.pos(base);
        let skip: Vec<bool> = opds.iter().map(|o| matches!(o, Opd::Num(_) | Opd::Int(_) | Opd::Bool(_))).collect();
        self.tni_private_call(d, base, argc, &skip, a);
        self.stack.truncate(base);
        self.stack.push(Opd::Mem);
    }

    fn tni_private_call(&mut self, d: &Decl, base: usize, argc: u32, skip: &[bool], a: Value) {
        let vm = self.vm;
        let mut args = vec![vm];
        for k in 0..argc as usize {
            let p = self.pos(base + k);
            let w = self.load_word(p);
            args.push(w);
        }
        if d.eff.kills_memos() {
            self.pre_call();
        }
        let f = self.hrefs[d.sym];
        let c = self.b.ins().call(f, &args);
        let r = self.b.inst_results(c)[0];
        let sk = skip.to_vec();
        self.tni_exc_check(d, &move |em: &mut Self| {
            for (k, s) in sk.iter().enumerate() {
                if !*s {
                    let p = em.pos(base + k);
                    em.drop_at(p);
                }
            }
        });
        for (k, s) in skip.iter().enumerate() {
            if !*s {
                let p = self.pos(base + k);
                self.drop_at(p);
            }
        }
        self.b.ins().store(TRUSTED, r, a, 0);
    }

    fn emit_tni_dense(&mut self, id: u32, base: usize) {
        let d = tni::decl(id);
        let l = self.layout.expect("layout");
        let get = d.lower != lower::HAS_DENSE;
        let borrowed = match self.stack[base] {
            Opd::Ref(rl, src) => {
                self.stack[base] = Opd::Mem;
                Some((rl, src))
            }
            _ => None,
        };
        if borrowed.is_none() && get {
            let opds: Vec<Opd> = self.stack[base..base + 2].to_vec();
            for i in base..base + 2 {
                self.materialize(i);
            }
            let oa = self.pos(base);
            let skip: Vec<bool> = opds.iter().map(|o| matches!(o, Opd::Num(_) | Opd::Int(_) | Opd::Bool(_))).collect();
            self.tni_private_call(d, base, 2, &skip, oa);
            self.stack.truncate(base);
            self.stack.push(Opd::Mem);
            return;
        }
        if borrowed.is_none() {
            self.materialize(base);
        }
        self.materialize_ref(base + 1);
        let oa = self.pos(base);
        let os = borrowed.map_or(oa, |(_, s)| s);
        let kopd = self.stack[base + 1];
        let slow = self.blk();
        let join = self.blk();
        if !get {
            self.b.append_block_param(join, types::I8);
        }
        let o = match borrowed {
            Some((rl, _)) => {
                self.elem_ref = Some(rl);
                self.guard_plain_memo(&l, os, slow)
            }
            None => self.guard_plain(&l, os, slow),
        };
        let key: Key = self.num_key(base + 1, slow);
        let (ii, ep) = self.elem_idx(&l, o, key, slow);
        let kind = self.b.ins().load(types::I8, TRUSTED, o, l.elems_kind as i32);
        let valb = self.blk();
        let typed = self.blk();
        self.b.ins().brif(kind, typed, &[], valb, &[]);
        self.b.switch_to_block(valb);
        let off = self.b.ins().imul_imm_s(ii, VSZ as i64);
        let el = self.b.ins().iadd(ep, off);
        let vt = self.load_tag(el);
        let ok = self.value_ok(vt, el);
        let rd = self.blk();
        self.br(ok, rd, slow);
        self.b.switch_to_block(rd);
        let one = self.b.ins().iconst(types::I8, 1);
        if get {
            let w = self.b.ins().load(types::I64, TRUSTED, el, 0);
            self.inc_if_heap(vt, w);
            self.b.ins().store(TRUSTED, w, oa, 0);
            self.b.ins().jump(join, &[]);
        } else {
            self.b.ins().jump(join, &[one.into()]);
        }
        self.b.switch_to_block(typed);
        if get {
            self.typed_read(ii, ep, kind, oa, slow, join, false);
        } else {
            self.tni_typed_has(ii, ep, kind, slow, join);
        }
        self.b.switch_to_block(slow);
        self.spill_key(base + 1);
        if get {
            if borrowed.is_some() {
                self.copy_val(oa, os);
            }
            self.tni_private_call(d, base, 2, &[true, true], oa);
            self.b.ins().jump(join, &[]);
        } else {
            let vm = self.vm;
            let ow = self.load_word(os);
            let kp = self.pos(base + 1);
            let kw = self.load_word(kp);
            let f = self.hrefs[d.sym];
            let c = self.b.ins().call(f, &[vm, ow, kw]);
            let r = self.b.inst_results(c)[0];
            let tb = (overture_engine::value::T_BOOL << overture_engine::value::TAG_SHIFT) | 1;
            let t = self.b.ins().iconst(types::I64, tb as i64);
            let b = self.b.ins().icmp(IntCC::Equal, r, t);
            self.b.ins().jump(join, &[b.into()]);
        }
        self.b.switch_to_block(join);
        if !matches!(kopd, Opd::Num(_) | Opd::Int(_) | Opd::Bool(_)) {
            let kp = self.pos(base + 1);
            self.drop_at(kp);
        }
        if borrowed.is_none() {
            self.drop_at(oa);
        }
        self.stack.truncate(base);
        if get {
            self.stack.push(Opd::Mem);
        } else {
            let b = self.b.block_params(join)[0];
            self.stack.push(Opd::Bool(b));
        }
    }

    fn tni_typed_has(&mut self, ii: Value, ep: Value, kind: Value, slow: ir::Block, join: ir::Block) {
        let one = self.b.ins().iconst(types::I8, 1);
        let kd = self.blk();
        let kn = self.blk();
        let ki = self.blk();
        let kb = self.blk();
        let isd = self.b.ins().icmp_imm_s(IntCC::Equal, kind, 1);
        self.b.ins().brif(isd, kd, &[], kn, &[]);
        self.b.switch_to_block(kd);
        let off = self.b.ins().imul_imm_s(ii, 8);
        let addr = self.b.ins().iadd(ep, off);
        let bits = self.b.ins().load(types::I64, TRUSTED, addr, 0);
        let hole = self.b.ins().icmp_imm_s(IntCC::Equal, bits, overture_engine::elems::HOLE_BITS as i64);
        self.b.ins().brif(hole, slow, &[], join, &[one.into()]);
        self.b.switch_to_block(kn);
        let isi = self.b.ins().icmp_imm_s(IntCC::Equal, kind, 3);
        self.b.ins().brif(isi, ki, &[], kb, &[]);
        self.b.switch_to_block(ki);
        let off = self.b.ins().imul_imm_s(ii, 4);
        let addr = self.b.ins().iadd(ep, off);
        let xi = self.b.ins().load(types::I32, TRUSTED, addr, 0);
        let hole = self.b.ins().icmp_imm_s(IntCC::Equal, xi, overture_engine::elems::HOLE_INT as i64);
        self.b.ins().brif(hole, slow, &[], join, &[one.into()]);
        self.b.switch_to_block(kb);
        let addr = self.b.ins().iadd(ep, ii);
        let bx = self.b.ins().load(types::I8, TRUSTED, addr, 0);
        let hole = self.b.ins().icmp_imm_s(IntCC::Equal, bx, overture_engine::elems::HOLE_BOOL as i64);
        self.b.ins().brif(hole, slow, &[], join, &[one.into()]);
    }

    fn emit_tni_is_empty(&mut self, base: usize) {
        let r = match self.stack[base] {
            Opd::Ref(_, src) => {
                let w = self.load_word(src);
                self.b.ins().icmp_imm_s(IntCC::Equal, w, overture_engine::value::EMPTY_BITS as i64)
            }
            Opd::Mem => {
                let p = self.pos(base);
                let w = self.load_word(p);
                let r = self.b.ins().icmp_imm_s(IntCC::Equal, w, overture_engine::value::EMPTY_BITS as i64);
                self.drop_at(p);
                r
            }
            _ => self.b.ins().iconst(types::I8, 0),
        };
        self.stack.truncate(base);
        self.stack.push(Opd::Bool(r));
    }

    fn emit_tni_append(&mut self, id: u32, base: usize) {
        let d = tni::decl(id);
        let l = self.layout.expect("layout");
        let borrowed = match self.stack[base] {
            Opd::Ref(rl, src) => {
                self.stack[base] = Opd::Mem;
                Some((rl, src))
            }
            _ => None,
        };
        if borrowed.is_none() {
            self.materialize(base);
        }
        self.materialize(base + 2);
        let slow = self.blk();
        let join = self.blk();
        let oa = self.pos(base);
        let os = borrowed.map_or(oa, |(_, s)| s);
        let key = self.num_key(base + 1, slow);
        let kf = match key {
            Key::I(x) => self.int_to_f64(x),
            Key::F(x) | Key::G(x) => x,
        };
        let mut skip: Vec<bool> = self.stack[base..base + 3].iter().map(|o| matches!(o, Opd::Num(_) | Opd::Int(_) | Opd::Bool(_))).collect();
        skip[0] = borrowed.is_some();
        let pm = match borrowed {
            Some((rl, _)) if self.spec && self.mem_of[rl].is_some() && self.var_s[rl].is_none() => self.pmemo.get(&rl).copied(),
            _ => None,
        };
        let arg = self.pos(base + 2);
        let _ = self.inline_append(&l, os, arg, Some(kf), slow, pm);
        for (k, s) in skip.iter().enumerate() {
            if !*s {
                let p = self.pos(base + k);
                self.drop_at(p);
            }
        }
        self.store_word_imm(oa, overture_engine::value::UNDEFINED_BITS);
        self.kill_after_push();
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(slow);
        self.spill_key(base + 1);
        if borrowed.is_some() {
            self.copy_val(oa, os);
        }
        self.tni_private_call(d, base, 3, &skip, oa);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(join);
        self.stack.truncate(base);
        self.stack.push(Opd::Mem);
    }

    pub(super) fn tni_intrinsic(&self, pc: usize, argc: u32) -> Option<(i64, u64)> {
        let site = self.tni_site(pc, argc)?;
        if !site.ns {
            return None;
        }
        let mut found = None;
        for id in &site.cands {
            if tni::decl(*id).holder != Holder::Math {
                return None;
            }
            if let Some((k, w)) = tni::intrinsic(*id) {
                found = Some((k as i64, w));
            }
        }
        found
    }

    pub(super) fn tni_method_intrinsic(&self, pc: usize, argc: u32, want: i64) -> Option<u64> {
        let site = self.tni_site(pc, argc)?;
        if site.ns {
            return None;
        }
        site.cands.iter().find_map(|id| tni::intrinsic(*id).filter(|(k, _)| *k as i64 == want).map(|(_, w)| w))
    }

    pub(super) fn emit_arg_count(&mut self) {
        let w = self.argc;
        let x = self.b.ins().fcvt_from_uint(types::F64, w);
        self.stack.push(Opd::Num(x));
    }
}
