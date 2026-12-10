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
                        Some(Op::GetGlobal(g)) => code.strs.get(*g as usize).and_then(|n| holder_of(n.units())),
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
        let nums: Option<Vec<Value>> = if argc <= 6 { opds.iter().map(|o| if let Opd::Num(x) = o { Some(*x) } else { None }).collect() } else { None };
        let nh: Vec<bool> = opds.iter().map(|o| matches!(o, Opd::Num(_) | Opd::Bool(_))).collect();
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
            self.emit_call(base, argc, nums, nh);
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
