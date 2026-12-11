use super::{Emitter, TRUSTED};
use crate::b3emit::cl::ir::condcodes::{FloatCC, IntCC};
use crate::b3emit::cl::ir::{self, types, InstBuilder, Value};
use crate::b3emit::cl::frontend::FunctionBuilder;

pub(crate) fn obj_ptr(b: &mut FunctionBuilder, _vm: Value, w: Value) -> Value {
    b.ins().band_imm(w, overture_engine::value::PTR_MASK as i64)
}

pub(crate) fn retain_ptr(b: &mut FunctionBuilder, payload: Value) {
    let rc = b.ins().load(types::I64, TRUSTED, payload, 0);
    let n = b.ins().iadd_imm_s(rc, 1);
    b.ins().store(TRUSTED, n, payload, 0);
}

pub(crate) fn release_ptr(b: &mut FunctionBuilder, payload: Value, last: ir::Block, dec: ir::Block, done: ir::Block) {
    let rc = b.ins().load(types::I64, TRUSTED, payload, 0);
    let one = b.ins().icmp_imm(IntCC::Equal, rc, 1);
    b.ins().brif(one, last, &[], dec, &[]);
    b.switch_to_block(dec);
    let n = b.ins().iadd_imm_s(rc, -1);
    b.ins().store(TRUSTED, n, payload, 0);
    b.ins().jump(done, &[]);
}

pub(crate) fn box_f64(b: &mut FunctionBuilder, slot: Value, x: Value) {
    b.ins().store(TRUSTED, x, slot, 0);
}

pub(crate) fn unbox_f64(b: &mut FunctionBuilder, slot: Value) -> Value {
    b.ins().load(types::F64, TRUSTED, slot, 0)
}

impl<'a, 'b> Emitter<'a, 'b> {
    pub(crate) fn box_num(&mut self, slot: Value, x: Value) {
        box_f64(&mut self.b, slot, x);
    }

    pub(crate) fn unbox_num(&mut self, slot: Value) -> Value {
        let w = self.b.ins().load(types::I64, TRUSTED, slot, 0);
        self.num_of_word(w)
    }

    pub(crate) fn num_of_word(&mut self, w: Value) -> Value {
        let is_int = self.is_int_word(w);
        let join = self.b.create_block();
        self.b.append_block_param(join, types::F64);
        let ib = self.b.create_block();
        let db = self.b.create_block();
        self.b.ins().brif(is_int, ib, &[], db, &[]);
        self.b.switch_to_block(ib);
        let i = self.b.ins().ireduce(types::I32, w);
        let f = self.b.ins().fcvt_from_sint(types::F64, i);
        self.b.ins().jump(join, &[f.into()]);
        self.b.switch_to_block(db);
        let d = self.b.ins().bitcast(types::F64, ir::MemFlagsData::new(), w);
        self.b.ins().jump(join, &[d.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    pub(crate) fn is_int_word(&mut self, w: Value) -> Value {
        let rel = self.b.ins().iadd_imm_s(w, (overture_engine::value::INT_BASE as i64).wrapping_neg());
        self.b.ins().icmp_imm(IntCC::UnsignedLessThan, rel, 1i64 << 32)
    }

    pub(crate) fn int_word_value(&mut self, w: Value) -> Value {
        let i = self.b.ins().ireduce(types::I32, w);
        self.b.ins().sextend(types::I64, i)
    }

    pub(crate) fn box_i32(&mut self, slot: Value, x: Value) {
        let w = self.b.ins().uextend(types::I64, x);
        let w = self.b.ins().bor_imm(w, overture_engine::value::INT_BASE as i64);
        self.b.ins().store(TRUSTED, w, slot, 0);
    }

    pub(crate) fn box_int(&mut self, slot: Value, x: Value) {
        let rel = self.b.ins().iadd_imm_s(x, 1i64 << 31);
        let fits = self.b.ins().icmp_imm(IntCC::UnsignedLessThan, rel, 1i64 << 32);
        let lo = self.b.ins().band_imm(x, 0xFFFF_FFFF);
        let wi = self.b.ins().bor_imm(lo, overture_engine::value::INT_BASE as i64);
        let f = self.b.ins().fcvt_from_sint(types::F64, x);
        let wd = self.b.ins().bitcast(types::I64, ir::MemFlagsData::new(), f);
        let w = self.b.ins().select(fits, wi, wd);
        self.b.ins().store(TRUSTED, w, slot, 0);
    }

    pub(crate) fn canon_f64(&mut self, x: Value) -> Value {
        let nan = self.b.ins().fcmp(FloatCC::Unordered, x, x);
        let c = self.b.ins().f64const(f64::from_bits(overture_engine::value::CANON_NAN));
        self.b.ins().select(nan, c, x)
    }

    pub(crate) fn obj_ptr(&mut self, w: Value) -> Value {
        let vm = self.vm;
        obj_ptr(&mut self.b, vm, w)
    }

    pub(crate) fn is_heap_tag(&mut self, tag: Value) -> Value {
        let x = self.b.ins().iadd_imm_s(tag, -(overture_engine::value::T_STR as i64));
        self.b.ins().icmp_imm(IntCC::UnsignedLessThan, x, 3)
    }

    pub(crate) fn inc_rc(&mut self, payload: Value) {
        retain_ptr(&mut self.b, payload);
    }

    pub(crate) fn inc_if_heap(&mut self, tag: Value, word: Value) {
        let heap = self.is_heap_tag(tag);
        let inc = self.blk();
        let cont = self.blk();
        self.br(heap, inc, cont);
        self.b.switch_to_block(inc);
        let payload = self.mask_ptr(word);
        self.inc_rc(payload);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }

    pub(crate) fn release_payload(&mut self, a: Value, payload: Value) {
        let last = self.blk();
        let dec = self.blk();
        let done = self.blk();
        release_ptr(&mut self.b, payload, last, dec, done);
        self.b.switch_to_block(last);
        self.call("ov_f_drop", &[a]);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
    }

    pub(crate) fn drop_at(&mut self, a: Value) {
        let tag = self.load_tag(a);
        self.drop_known(a, tag);
    }

    pub(crate) fn drop_known(&mut self, a: Value, tag: Value) {
        if self.compact {
            self.call("ov_f_drop", &[a]);
            return;
        }
        let heap = self.is_heap_tag(tag);
        let d = self.blk();
        let cont = self.blk();
        self.b.ins().brif(heap, d, &[], cont, &[]);
        self.b.switch_to_block(d);
        self.drop_heap(a, tag);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }

    pub(crate) fn drop_heap(&mut self, a: Value, tag: Value) {
        let sym = self.tag_cmp(tag, 6);
        let slow = self.blk();
        let inl = self.blk();
        let last = self.blk();
        let dec = self.blk();
        let done = self.blk();
        self.b.ins().brif(sym, slow, &[], inl, &[]);
        self.b.switch_to_block(inl);
        let p = self.load_ptr(a);
        let rc = self.b.ins().load(types::I64, TRUSTED, p, 0);
        let one = self.b.ins().icmp_imm(IntCC::Equal, rc, 1);
        self.b.ins().brif(one, last, &[], dec, &[]);
        self.b.switch_to_block(dec);
        let n = self.b.ins().iadd_imm_s(rc, -1);
        self.b.ins().store(TRUSTED, n, p, 0);
        self.store_tag(a, 0);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(last);
        self.b.ins().jump(slow, &[]);
        self.b.switch_to_block(slow);
        self.call("ov_f_drop", &[a]);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
    }

    pub(crate) fn str_unit(&mut self, hp: Value, xi: Value, outside: ir::Block, fail: ir::Block) -> Value {
        use overture_engine::string::{DATA_OFF, LEN_OFF, META_OFF, M_ROPE, M_WIDE};
        let meta = self.b.ins().load(types::I32, TRUSTED, hp, META_OFF);
        let rope = self.b.ins().band_imm(meta, M_ROPE as i64);
        let flat = self.blk();
        self.b.ins().brif(rope, fail, &[], flat, &[]);
        self.b.switch_to_block(flat);
        let len32 = self.b.ins().load(types::I32, TRUSTED, hp, LEN_OFF);
        let len = self.b.ins().uextend(types::I64, len32);
        let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, xi, len);
        let read = self.blk();
        self.b.ins().brif(inside, read, &[], outside, &[]);
        self.b.switch_to_block(read);
        let data = self.b.ins().load(types::I64, TRUSTED, hp, DATA_OFF);
        let wide = self.b.ins().band_imm(meta, M_WIDE as i64);
        let w16 = self.blk();
        let w8 = self.blk();
        let done = self.blk();
        self.b.append_block_param(done, types::I64);
        self.b.ins().brif(wide, w16, &[], w8, &[]);
        self.b.switch_to_block(w16);
        let off = self.b.ins().ishl_imm(xi, 1);
        let a16 = self.b.ins().iadd(data, off);
        let u16v = self.b.ins().uload16(types::I64, TRUSTED, a16, 0);
        self.b.ins().jump(done, &[u16v.into()]);
        self.b.switch_to_block(w8);
        let a8 = self.b.ins().iadd(data, xi);
        let u8v = self.b.ins().uload8(types::I64, TRUSTED, a8, 0);
        self.b.ins().jump(done, &[u8v.into()]);
        self.b.switch_to_block(done);
        self.b.block_params(done)[0]
    }

    pub(crate) fn str_char_at(&mut self, s: Value, x: Value, dst: Value, done: ir::Block, fail: ir::Block) {
        let is_str = self.tag_eq(s, 5);
        let isnum = self.b.ins().fcmp(FloatCC::Equal, x, x);
        let ok = self.b.ins().band(is_str, isnum);
        let go = self.blk();
        self.b.ins().brif(ok, go, &[], fail, &[]);
        self.b.switch_to_block(go);
        let xi = self.b.ins().fcvt_to_sint_sat(types::I64, x);
        let back = self.b.ins().fcvt_from_sint(types::F64, xi);
        let exact = self.b.ins().fcmp(FloatCC::Equal, back, x);
        let rd = self.blk();
        self.b.ins().brif(exact, rd, &[], fail, &[]);
        self.b.switch_to_block(rd);
        let hp = self.load_ptr(s);
        let unit = self.str_unit(hp, xi, fail, fail);
        let small = self.b.ins().icmp_imm(IntCC::UnsignedLessThan, unit, 256);
        let hit = self.blk();
        self.b.ins().brif(small, hit, &[], fail, &[]);
        self.b.switch_to_block(hit);
        let vm = self.vm;
        let table = self.b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_SINGLES);
        let off = self.b.ins().ishl_imm(unit, 3);
        let src = self.b.ins().iadd(table, off);
        let w = self.b.ins().load(types::I64, TRUSTED, src, 0);
        let sp = self.mask_ptr(w);
        self.inc_rc(sp);
        self.drop_at(s);
        self.b.ins().store(TRUSTED, w, dst, 0);
        self.b.ins().jump(done, &[]);
    }

    pub(crate) fn str_eq_fast(&mut self, a: Value, b: Value, eq: bool, join: ir::Block, slow: ir::Block) {
        use overture_engine::string::{LEN_OFF, META_OFF, M_ATOM};
        let ta = self.tag_eq(a, 5);
        let tb = self.tag_eq(b, 5);
        let both = self.b.ins().band(ta, tb);
        let strs = self.blk();
        self.b.ins().brif(both, strs, &[], slow, &[]);
        self.b.switch_to_block(strs);
        let wa = self.load_word(a);
        let wb = self.load_word(b);
        let decided = self.blk();
        self.b.append_block_param(decided, types::I8);
        let chk = self.blk();
        let same = self.b.ins().icmp(IntCC::Equal, wa, wb);
        let one = self.b.ins().iconst(types::I8, 1);
        self.b.ins().brif(same, decided, &[one.into()], chk, &[]);
        self.b.switch_to_block(chk);
        let pa = self.mask_ptr(wa);
        let pb = self.mask_ptr(wb);
        let ma = self.b.ins().load(types::I32, TRUSTED, pa, META_OFF);
        let mb = self.b.ins().load(types::I32, TRUSTED, pb, META_OFF);
        let m = self.b.ins().band(ma, mb);
        let atoms = self.b.ins().band_imm(m, M_ATOM as i64);
        let la = self.b.ins().load(types::I32, TRUSTED, pa, LEN_OFF);
        let lb = self.b.ins().load(types::I32, TRUSTED, pb, LEN_OFF);
        let ldiff = self.b.ins().icmp(IntCC::NotEqual, la, lb);
        let adiff = self.b.ins().icmp_imm(IntCC::NotEqual, atoms, 0);
        let differ = self.b.ins().bor(ldiff, adiff);
        let zero = self.b.ins().iconst(types::I8, 0);
        self.b.ins().brif(differ, decided, &[zero.into()], slow, &[]);
        self.b.switch_to_block(decided);
        let v = self.b.block_params(decided)[0];
        self.drop_at(a);
        self.drop_at(b);
        let r = if eq { v } else { self.b.ins().bxor_imm(v, 1) };
        self.b.ins().jump(join, &[r.into()]);
    }

    pub(crate) fn copy_or_clone(&mut self, dst: Value, src: Value) {
        if self.compact {
            self.call("ov_f_clone", &[dst, src]);
            return;
        }
        let tag = self.load_tag(src);
        let heap = self.is_heap_tag(tag);
        let cl = self.blk();
        let cp = self.blk();
        let j = self.blk();
        self.b.ins().brif(heap, cl, &[], cp, &[]);
        self.b.switch_to_block(cl);
        let sym = self.tag_cmp(tag, 6);
        let slow = self.blk();
        let inl = self.blk();
        self.b.ins().brif(sym, slow, &[], inl, &[]);
        self.b.switch_to_block(inl);
        let p = self.load_ptr(src);
        self.inc_rc(p);
        self.copy_val(dst, src);
        self.b.ins().jump(j, &[]);
        self.b.switch_to_block(slow);
        self.call("ov_f_clone", &[dst, src]);
        self.b.ins().jump(j, &[]);
        self.b.switch_to_block(cp);
        self.copy_val(dst, src);
        self.b.ins().jump(j, &[]);
        self.b.switch_to_block(j);
    }
}
