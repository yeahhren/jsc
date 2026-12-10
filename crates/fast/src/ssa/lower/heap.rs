use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{self, types, InstBuilder, MemFlagsData, Value};
use cranelift_frontend::FunctionBuilder;

const T: MemFlagsData = MemFlagsData::trusted();

pub(crate) fn obj_ptr(b: &mut FunctionBuilder, vm: Value, w: Value) -> Value {
    let idx = b.ins().ireduce(types::I32, w);
    let idx = b.ins().uextend(types::I64, idx);
    let off = b.ins().ishl_imm(idx, 3);
    let base = b.ins().load(types::I64, T, vm, overture_engine::fast::VM_HANDLES);
    let a = b.ins().iadd(base, off);
    b.ins().load(types::I64, T, a, 0)
}

pub(crate) fn retain_ptr(b: &mut FunctionBuilder, payload: Value) {
    let rc = b.ins().load(types::I64, T, payload, 0);
    let n = b.ins().iadd_imm(rc, 1);
    b.ins().store(T, n, payload, 0);
}

pub(crate) fn release_ptr(b: &mut FunctionBuilder, payload: Value, last: ir::Block, dec: ir::Block, done: ir::Block) {
    let rc = b.ins().load(types::I64, T, payload, 0);
    let one = b.ins().icmp_imm(IntCC::Equal, rc, 1);
    b.ins().brif(one, last, &[], dec, &[]);
    b.switch_to_block(dec);
    let n = b.ins().iadd_imm(rc, -1);
    b.ins().store(T, n, payload, 0);
    b.ins().jump(done, &[]);
}

pub(crate) fn box_f64(b: &mut FunctionBuilder, slot: Value, x: Value) {
    b.ins().store(T, x, slot, 0);
}

pub(crate) fn unbox_f64(b: &mut FunctionBuilder, slot: Value) -> Value {
    b.ins().load(types::F64, T, slot, 0)
}
