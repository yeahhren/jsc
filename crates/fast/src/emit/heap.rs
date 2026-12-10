use super::{Emitter, TRUSTED};
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{self, types, InstBuilder, Value};
use cranelift_frontend::FunctionBuilder;

pub(crate) fn obj_ptr(b: &mut FunctionBuilder, vm: Value, w: Value) -> Value {
    let idx = b.ins().ireduce(types::I32, w);
    let idx = b.ins().uextend(types::I64, idx);
    let off = b.ins().ishl_imm(idx, 3);
    let base = b.ins().load(types::I64, TRUSTED, vm, overture_engine::fast::VM_HANDLES);
    let a = b.ins().iadd(base, off);
    b.ins().load(types::I64, TRUSTED, a, 0)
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
        unbox_f64(&mut self.b, slot)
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

    pub(crate) fn copy_or_clone(&mut self, dst: Value, src: Value) {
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
