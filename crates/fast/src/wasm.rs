use crate::b3emit::backend::{Session, Target};
use crate::b3emit::cl::frontend::{FunctionBuilder, Variable};
use crate::b3emit::cl::ir::condcodes::{FloatCC, IntCC};
use crate::b3emit::cl::ir::{
    self, types, AbiParam, AliasRegion, Block, BlockCall, Ieee32, Ieee64, InstBuilder, JumpTableData, MemFlagsData, SigRef, Signature, StackSlotData,
    StackSlotKind, Type, Value,
};
use crate::b3emit::cl::isa::{CallConv, TargetFrontendConfig};
use crate::b3emit::define::{compile_jit, Built};
use overture_wasm::info::*;
use overture_wasm::runtime::*;
use overture_wasm::types::*;
use overture_wasm::wasmparser as wp;
use overture_wasm::Compiled;
use std::collections::HashMap;

fn cerr<E: std::fmt::Display>(e: E) -> CompileError {
    CompileError(e.to_string())
}

fn clif_ty(t: ValType) -> Type {
    match t {
        ValType::I32 => types::I32,
        ValType::I64 => types::I64,
        ValType::F32 => types::F32,
        ValType::F64 => types::F64,
    }
}

fn clif_ty_of(t: Ty) -> Type {
    match t {
        Ty::I32 => types::I32,
        Ty::I64 | Ty::FuncRef => types::I64,
        Ty::F32 => types::F32,
        Ty::F64 => types::F64,
    }
}

fn wasm_sig(cc: CallConv, ft: &FuncType) -> Signature {
    let mut s = Signature::new(cc);
    s.params.push(AbiParam::new(types::I64));
    for p in &ft.params {
        s.params.push(AbiParam::new(clif_ty(*p)));
    }
    if let Some(r) = ft.results.first() {
        s.returns.push(AbiParam::new(clif_ty(*r)));
    }
    s
}

fn array_sig(cc: CallConv) -> Signature {
    let mut s = Signature::new(cc);
    s.params.push(AbiParam::new(types::I64));
    s.params.push(AbiParam::new(types::I64));
    s
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum H {
    MemGrow,
    MemCopy,
    MemFill,
    MemInit,
    DataDrop,
    TableGet,
    TableSet,
    TableSize,
    TableGrow,
    TableFill,
    TableCopy,
    TableInit,
    ElemDrop,
    HostCall,
}

fn helper(h: H) -> (usize, Vec<Type>, Option<Type>) {
    const P: Type = types::I64;
    const W: Type = types::I32;
    match h {
        H::MemGrow => (h_memory_grow as *const () as usize, vec![P, W], Some(W)),
        H::MemCopy => (h_memory_copy as *const () as usize, vec![P, W, W, W], None),
        H::MemFill => (h_memory_fill as *const () as usize, vec![P, W, W, W], None),
        H::MemInit => (h_memory_init as *const () as usize, vec![P, W, W, W, W], None),
        H::DataDrop => (h_data_drop as *const () as usize, vec![P, W], None),
        H::TableGet => (h_table_get as *const () as usize, vec![P, W, W], Some(P)),
        H::TableSet => (h_table_set as *const () as usize, vec![P, W, W, P], None),
        H::TableSize => (h_table_size as *const () as usize, vec![P, W], Some(W)),
        H::TableGrow => (h_table_grow as *const () as usize, vec![P, W, P, W], Some(W)),
        H::TableFill => (h_table_fill as *const () as usize, vec![P, W, W, P, W], None),
        H::TableCopy => (h_table_copy as *const () as usize, vec![P, W, W, W, W, W], None),
        H::TableInit => (h_table_init as *const () as usize, vec![P, W, W, W, W, W], None),
        H::ElemDrop => (h_elem_drop as *const () as usize, vec![P, W], None),
        H::HostCall => (h_host_call as *const () as usize, vec![P, W, P], None),
    }
}

struct Env<'m> {
    info: &'m ModuleInfo,
    table: usize,
    cc: CallConv,
    frontend: TargetFrontendConfig,
}

#[derive(Clone, Copy)]
struct Regions {
    trap: AliasRegion,
    memcell: AliasRegion,
    heap: AliasRegion,
    globals: AliasRegion,
    table: AliasRegion,
    ret: AliasRegion,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Func,
    Block,
    Loop,
    If,
}

struct Frame {
    kind: Kind,
    end: Block,
    header: Option<Block>,
    else_blk: Option<Block>,
    height: usize,
    nparams: usize,
    nresults: usize,
    saved: Vec<Value>,
    end_used: bool,
    else_seen: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Ext {
    None,
    S8,
    U8,
    S16,
    U16,
    S32,
    U32,
}

struct Fx<'a, 'm> {
    b: FunctionBuilder<'a>,
    env: &'a Env<'m>,
    vmctx: Value,
    trap_ret: Block,
    trap_blocks: Vec<Option<Block>>,
    sig_cache: HashMap<FuncType, SigRef>,
    helper_cache: HashMap<H, SigRef>,
    rg: Regions,
    ret_tys: Vec<Type>,
    stack: Vec<Value>,
    ctrl: Vec<Frame>,
    locals: Vec<Variable>,
    reachable: bool,
    dead_depth: usize,
}

const C_STACK: u32 = TRAP_STACK_OVERFLOW;

fn imm_flags() -> MemFlagsData {
    MemFlagsData::new().with_notrap().with_aligned(true).with_readonly(true).with_can_move(true)
}

impl<'a, 'm> Fx<'a, 'm> {
    fn new(
        mut b: FunctionBuilder<'a>,
        env: &'a Env<'m>,
        ret_tys: Vec<Type>,
    ) -> (Self, Vec<Value>) {
        let rg = Regions { trap: 1, memcell: 2, heap: 3, globals: 4, table: 5, ret: 6 };
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        b.seal_block(entry);
        let params = b.block_params(entry).to_vec();
        let vmctx = params[0];
        let trap_ret = b.create_block();
        b.set_cold_block(trap_ret);
        let fx = Fx {
            b,
            env,
            vmctx,
            trap_ret,
            trap_blocks: vec![None; 16],
            sig_cache: HashMap::new(),
            helper_cache: HashMap::new(),
            rg,
            ret_tys,
            stack: Vec::new(),
            ctrl: Vec::new(),
            locals: Vec::new(),
            reachable: true,
            dead_depth: 0,
        };
        (fx, params)
    }

    fn finish(mut self) {
        for code in 0..self.trap_blocks.len() {
            if let Some(blk) = self.trap_blocks[code] {
                self.b.switch_to_block(blk);
                let c = self.b.ins().iconst(types::I32, code as i64);
                let f = self.trap_flags();
                self.b.ins().store(f, c, self.vmctx, OFF_TRAP);
                self.b.ins().jump(self.trap_ret, &[]);
            }
        }
        self.b.switch_to_block(self.trap_ret);
        let mut zeros = Vec::new();
        if let Some(t) = self.ret_tys.first().copied() {
            zeros.push(self.zero(t));
        }
        self.b.ins().return_(&zeros);
        self.b.seal_all_blocks();
        let fc = self.env.frontend;
        self.b.finalize(fc);
    }

    fn zero(&mut self, t: Type) -> Value {
        if t == types::F32 {
            self.b.ins().f32const(Ieee32::with_bits(0))
        } else if t == types::F64 {
            self.b.ins().f64const(Ieee64::with_bits(0))
        } else {
            self.b.ins().iconst(t, 0)
        }
    }

    fn trap_flags(&self) -> MemFlagsData {
        MemFlagsData::new().with_notrap().with_aligned(true).with_alias_region(Some(self.rg.trap))
    }

    fn trap_block(&mut self, code: u32) -> Block {
        if let Some(b) = self.trap_blocks[code as usize] {
            return b;
        }
        let b = self.b.create_block();
        self.b.set_cold_block(b);
        self.trap_blocks[code as usize] = Some(b);
        b
    }

    fn trap_if(&mut self, cond: Value, code: u32) {
        let tb = self.trap_block(code);
        let cont = self.b.create_block();
        self.b.ins().brif(cond, tb, &[], cont, &[]);
        self.b.switch_to_block(cont);
        self.b.seal_block(cont);
    }

    fn trap_now(&mut self, code: u32) {
        let tb = self.trap_block(code);
        self.b.ins().jump(tb, &[]);
    }

    fn trap_check(&mut self) {
        let f = self.trap_flags();
        let t = self.b.ins().load(types::I32, f, self.vmctx, OFF_TRAP);
        let cont = self.b.create_block();
        self.b.ins().brif(t, self.trap_ret, &[], cont, &[]);
        self.b.switch_to_block(cont);
        self.b.seal_block(cont);
    }

    fn ret_flags(&self) -> MemFlagsData {
        MemFlagsData::new().with_notrap().with_aligned(true).with_alias_region(Some(self.rg.ret))
    }

    fn sig_ref(&mut self, ft: &FuncType) -> SigRef {
        if let Some(s) = self.sig_cache.get(ft) {
            return *s;
        }
        let s = self.b.import_signature(wasm_sig(self.env.cc, ft));
        self.sig_cache.insert(ft.clone(), s);
        s
    }

    fn call_helper(&mut self, h: H, args: &[Value]) -> Option<Value> {
        let (addr, params, ret) = helper(h);
        let sr = match self.helper_cache.get(&h) {
            Some(s) => *s,
            None => {
                let mut s = Signature::new(self.env.cc);
                for p in &params {
                    s.params.push(AbiParam::new(*p));
                }
                if let Some(r) = ret {
                    s.returns.push(AbiParam::new(r));
                }
                let sr = self.b.import_signature(s);
                self.helper_cache.insert(h, sr);
                sr
            }
        };
        let callee = self.b.ins().iconst(types::I64, addr as i64);
        let inst = self.b.ins().call_indirect(sr, callee, args);
        ret.map(|_| self.b.inst_results(inst)[0])
    }

    fn i32c(&mut self, v: u32) -> Value {
        self.b.ins().iconst(types::I32, v as i64)
    }

    fn load_ret(&mut self, base: Value, sig: &FuncType) -> Vec<Value> {
        let f = self.ret_flags();
        let mut out = Vec::new();
        for k in 1..sig.results.len() {
            let v = self.b.ins().load(clif_ty(sig.results[k]), f, base, OFF_RET + 8 * (k as i32 - 1));
            out.push(v);
        }
        out
    }

    fn call_func(&mut self, f: u32, args: Vec<Value>) -> Vec<Value> {
        let sig = self.env.info.sig_of_func(f).clone();
        if f as usize >= self.env.info.n_func_imports {
            let fl = imm_flags();
            let tab = self.b.ins().iconst(types::I64, self.env.table as i64);
            let fp = self.b.ins().load(types::I64, fl, tab, 8 * f as i32);
            let sr = self.sig_ref(&sig);
            let mut a = vec![self.vmctx];
            a.extend(args);
            let inst = self.b.ins().call_indirect(sr, fp, &a);
            let mut out = self.b.inst_results(inst).to_vec();
            self.trap_check();
            let vm = self.vmctx;
            out.extend(self.load_ret(vm, &sig));
            out
        } else {
            let fl = imm_flags();
            let funcs = self.b.ins().load(types::I64, fl, self.vmctx, OFF_FUNCS);
            let entry = self.b.ins().load(types::I64, fl, funcs, 8 * f as i32);
            self.call_entry(entry, &sig, args)
        }
    }

    fn call_entry(&mut self, entry: Value, sig: &FuncType, args: Vec<Value>) -> Vec<Value> {
        let fl = imm_flags();
        let code = self.b.ins().load(types::I64, fl, entry, OFF_ENTRY_CODE);
        let cvm = self.b.ins().load(types::I64, fl, entry, OFF_ENTRY_VMCTX);
        let lim = self.b.ins().load(types::I64, MemFlagsData::new().with_notrap().with_aligned(true), self.vmctx, OFF_STACK_LIMIT);
        self.b.ins().store(MemFlagsData::new().with_notrap().with_aligned(true), lim, cvm, OFF_STACK_LIMIT);
        let sr = self.sig_ref(sig);
        let mut a = vec![cvm];
        a.extend(args);
        let inst = self.b.ins().call_indirect(sr, code, &a);
        let mut out = self.b.inst_results(inst).to_vec();
        let tf = self.trap_flags();
        let t = self.b.ins().load(types::I32, tf, cvm, OFF_TRAP);
        let prop = self.b.create_block();
        self.b.set_cold_block(prop);
        let pt = self.b.append_block_param(prop, types::I32);
        let cont = self.b.create_block();
        self.b.ins().brif(t, prop, &[ir::BlockArg::Value(t)], cont, &[]);
        self.b.switch_to_block(prop);
        self.b.seal_block(prop);
        let z = self.i32c(0);
        self.b.ins().store(tf, z, cvm, OFF_TRAP);
        self.b.ins().store(tf, pt, self.vmctx, OFF_TRAP);
        self.b.ins().jump(self.trap_ret, &[]);
        self.b.switch_to_block(cont);
        self.b.seal_block(cont);
        out.extend(self.load_ret(cvm, sig));
        out
    }

    fn emit_return(&mut self, vals: &[Value]) {
        let f = self.ret_flags();
        for (k, v) in vals.iter().enumerate().skip(1) {
            self.b.ins().store(f, *v, self.vmctx, OFF_RET + 8 * (k as i32 - 1));
        }
        match vals.first() {
            Some(v) => {
                let v = *v;
                self.b.ins().return_(&[v]);
            }
            None => {
                self.b.ins().return_(&[]);
            }
        }
    }

    fn push(&mut self, v: Value) {
        self.stack.push(v);
    }

    fn pop(&mut self) -> Value {
        self.stack.pop().expect("validated stack")
    }

    fn block_sig(&self, bt: wp::BlockType) -> Result<(Vec<Type>, Vec<Type>), CompileError> {
        Ok(match bt {
            wp::BlockType::Empty => (vec![], vec![]),
            wp::BlockType::Type(t) => (vec![], vec![clif_ty_of(conv_valtype(t)?)]),
            wp::BlockType::FuncType(i) => {
                let ft = &self.env.info.types[i as usize];
                (ft.params.iter().map(|t| clif_ty(*t)).collect(), ft.results.iter().map(|t| clif_ty(*t)).collect())
            }
        })
    }

    fn new_frame(&mut self, kind: Kind, params: &[Type], results: &[Type]) {
        let end = self.b.create_block();
        for r in results {
            self.b.append_block_param(end, *r);
        }
        let np = params.len();
        let nr = results.len();
        let height = self.stack.len() - np;
        self.ctrl.push(Frame { kind, end, header: None, else_blk: None, height, nparams: np, nresults: nr, saved: Vec::new(), end_used: false, else_seen: false });
    }

    fn target(&mut self, depth: u32) -> (Block, usize) {
        let idx = self.ctrl.len() - 1 - depth as usize;
        let f = &mut self.ctrl[idx];
        if f.kind == Kind::Loop {
            (f.header.expect("loop header"), f.nparams)
        } else {
            f.end_used = true;
            (f.end, f.nresults)
        }
    }

    fn top_n(&self, n: usize) -> Vec<Value> {
        self.stack[self.stack.len() - n..].to_vec()
    }

    fn jump_args(vals: &[Value]) -> Vec<ir::BlockArg> {
        vals.iter().map(|v| ir::BlockArg::Value(*v)).collect()
    }

    fn do_end(&mut self) {
        let mut fr = self.ctrl.pop().expect("frame");
        if fr.kind == Kind::If && !fr.else_seen {
            if self.reachable {
                let vals = self.top_n(fr.nresults);
                let a = Self::jump_args(&vals);
                self.b.ins().jump(fr.end, &a);
                fr.end_used = true;
            }
            let eb = fr.else_blk.expect("else block");
            self.b.switch_to_block(eb);
            self.b.seal_block(eb);
            let a = Self::jump_args(&fr.saved);
            self.b.ins().jump(fr.end, &a);
            fr.end_used = true;
            self.reachable = false;
        } else if self.reachable {
            let vals = self.top_n(fr.nresults);
            let a = Self::jump_args(&vals);
            self.b.ins().jump(fr.end, &a);
            fr.end_used = true;
        }
        if let Some(h) = fr.header {
            self.b.seal_block(h);
        }
        self.stack.truncate(fr.height);
        let params = self.b.block_params(fr.end).to_vec();
        if fr.end_used {
            self.b.switch_to_block(fr.end);
            self.b.seal_block(fr.end);
            self.reachable = true;
        } else {
            self.reachable = false;
        }
        for p in params {
            self.stack.push(p);
        }
        if fr.kind == Kind::Func && self.reachable {
            let vals = self.top_n(fr.nresults);
            self.emit_return(&vals);
            self.reachable = false;
        }
    }

    fn do_else(&mut self) {
        let fr_idx = self.ctrl.len() - 1;
        let (end, nresults, height, else_blk, saved) = {
            let f = &self.ctrl[fr_idx];
            (f.end, f.nresults, f.height, f.else_blk.expect("else block"), f.saved.clone())
        };
        if self.reachable {
            let vals = self.top_n(nresults);
            let a = Self::jump_args(&vals);
            self.b.ins().jump(end, &a);
            self.ctrl[fr_idx].end_used = true;
        }
        self.ctrl[fr_idx].else_seen = true;
        self.b.switch_to_block(else_blk);
        self.b.seal_block(else_blk);
        self.stack.truncate(height);
        self.stack.extend(saved);
        self.reachable = true;
    }

    fn heap_addr(&mut self, addr: Value, offset: u64, size: u64) -> (Value, i32) {
        let fl = imm_flags();
        let cell = self.b.ins().load(types::I64, fl, self.vmctx, OFF_MEM);
        let cf = MemFlagsData::new().with_notrap().with_aligned(true).with_alias_region(Some(self.rg.memcell));
        let base = self.b.ins().load(types::I64, cf, cell, OFF_MEM_BASE);
        let len = self.b.ins().load(types::I64, cf, cell, OFF_MEM_LEN);
        let a64 = self.b.ins().uextend(types::I64, addr);
        let end = self.b.ins().iadd_imm_s(a64, (offset + size) as i64);
        let oob = self.b.ins().icmp(IntCC::UnsignedGreaterThan, end, len);
        self.trap_if(oob, TRAP_MEMORY_OOB);
        let p = self.b.ins().iadd(base, a64);
        if offset <= i32::MAX as u64 {
            (p, offset as i32)
        } else {
            (self.b.ins().iadd_imm_s(p, offset as i64), 0)
        }
    }

    fn heap_flags(&self) -> MemFlagsData {
        MemFlagsData::new().with_notrap().with_alias_region(Some(self.rg.heap))
    }

    fn load_op(&mut self, m: &wp::MemArg, ty: Type, ext: Ext) {
        let addr = self.pop();
        let size = match ext {
            Ext::None => ty.bytes() as u64,
            Ext::S8 | Ext::U8 => 1,
            Ext::S16 | Ext::U16 => 2,
            Ext::S32 | Ext::U32 => 4,
        };
        let (p, off) = self.heap_addr(addr, m.offset, size);
        let f = self.heap_flags();
        let v = match ext {
            Ext::None => self.b.ins().load(ty, f, p, off),
            Ext::S8 => self.b.ins().sload8(ty, f, p, off),
            Ext::U8 => self.b.ins().uload8(ty, f, p, off),
            Ext::S16 => self.b.ins().sload16(ty, f, p, off),
            Ext::U16 => self.b.ins().uload16(ty, f, p, off),
            Ext::S32 => self.b.ins().sload32(f, p, off),
            Ext::U32 => self.b.ins().uload32(f, p, off),
        };
        self.push(v);
    }

    fn store_op(&mut self, m: &wp::MemArg, bits: u32) {
        let val = self.pop();
        let addr = self.pop();
        let ty = self.b.func.dfg.value_type(val);
        let size = if bits == 0 { ty.bytes() as u64 } else { bits as u64 / 8 };
        let (p, off) = self.heap_addr(addr, m.offset, size);
        let f = self.heap_flags();
        match bits {
            0 => {
                self.b.ins().store(f, val, p, off);
            }
            8 => {
                self.b.ins().istore8(f, val, p, off);
            }
            16 => {
                self.b.ins().istore16(f, val, p, off);
            }
            _ => {
                self.b.ins().istore32(f, val, p, off);
            }
        }
    }

    fn bool32(&mut self, c: Value) -> Value {
        self.b.ins().uextend(types::I32, c)
    }

    fn icmp_op(&mut self, cc: IntCC) {
        let b = self.pop();
        let a = self.pop();
        let c = self.b.ins().icmp(cc, a, b);
        let r = self.bool32(c);
        self.push(r);
    }

    fn fcmp_op(&mut self, cc: FloatCC) {
        let b = self.pop();
        let a = self.pop();
        let c = self.b.ins().fcmp(cc, a, b);
        let r = self.bool32(c);
        self.push(r);
    }

    fn div_op(&mut self, signed: bool, rem: bool) {
        let b = self.pop();
        let a = self.pop();
        let ty = self.b.func.dfg.value_type(a);
        let z = self.b.ins().icmp_imm_s(IntCC::Equal, b, 0);
        self.trap_if(z, TRAP_DIV_ZERO);
        let r = if signed && !rem {
            let m1 = self.b.ins().icmp_imm_s(IntCC::Equal, b, -1);
            let min = if ty == types::I32 { i32::MIN as i64 } else { i64::MIN };
            let ismin = self.b.ins().icmp_imm_s(IntCC::Equal, a, min);
            let both = self.b.ins().band(m1, ismin);
            self.trap_if(both, TRAP_INT_OVERFLOW);
            self.b.ins().sdiv(a, b)
        } else if signed {
            let m1 = self.b.ins().icmp_imm_s(IntCC::Equal, b, -1);
            let one = self.b.ins().iconst(ty, 1);
            let safe = self.b.ins().select(m1, one, b);
            let r = self.b.ins().srem(a, safe);
            let zero = self.b.ins().iconst(ty, 0);
            self.b.ins().select(m1, zero, r)
        } else if rem {
            self.b.ins().urem(a, b)
        } else {
            self.b.ins().udiv(a, b)
        };
        self.push(r);
    }

    fn fconst_f32(&mut self, v: f32) -> Value {
        self.b.ins().f32const(Ieee32::with_bits(v.to_bits()))
    }

    fn fconst_f64(&mut self, v: f64) -> Value {
        self.b.ins().f64const(Ieee64::with_bits(v.to_bits()))
    }

    fn trunc_op(&mut self, dst: Type, signed: bool, sat: bool) {
        let x = self.pop();
        let src = self.b.func.dfg.value_type(x);
        if !sat {
            let nan = self.b.ins().fcmp(FloatCC::Unordered, x, x);
            self.trap_if(nan, TRAP_BAD_CONVERSION);
            let (lo, lo_inclusive, hi): (f64, bool, f64) = match (dst == types::I32, signed, src == types::F32) {
                (true, true, true) => (-2147483648.0, true, 2147483648.0),
                (true, true, false) => (-2147483649.0, false, 2147483648.0),
                (true, false, _) => (-1.0, false, 4294967296.0),
                (false, true, _) => (-9223372036854775808.0, true, 9223372036854775808.0),
                (false, false, _) => (-1.0, false, 18446744073709551616.0),
            };
            let (lov, hiv) = if src == types::F32 { (self.fconst_f32(lo as f32), self.fconst_f32(hi as f32)) } else { (self.fconst_f64(lo), self.fconst_f64(hi)) };
            let lo_cc = if lo_inclusive { FloatCC::GreaterThanOrEqual } else { FloatCC::GreaterThan };
            let c1 = self.b.ins().fcmp(lo_cc, x, lov);
            let c2 = self.b.ins().fcmp(FloatCC::LessThan, x, hiv);
            let ok = self.b.ins().band(c1, c2);
            let bad = self.b.ins().icmp_imm_s(IntCC::Equal, ok, 0);
            self.trap_if(bad, TRAP_INT_OVERFLOW);
        }
        let r = if signed { self.b.ins().fcvt_to_sint_sat(dst, x) } else { self.b.ins().fcvt_to_uint_sat(dst, x) };
        self.push(r);
    }

    fn table_ptr(&mut self, table: u32) -> Value {
        let fl = imm_flags();
        let tables = self.b.ins().load(types::I64, fl, self.vmctx, OFF_TABLES);
        self.b.ins().load(types::I64, fl, tables, 8 * table as i32)
    }

    fn run_helper_checked(&mut self, h: H, args: &[Value]) -> Option<Value> {
        let r = self.call_helper(h, args);
        self.trap_check();
        r
    }

    fn translate_op(&mut self, op: wp::Operator<'_>) -> Result<(), CompileError> {
        use wp::Operator as O;
        if !self.reachable {
            match op {
                O::Block { .. } | O::Loop { .. } | O::If { .. } => self.dead_depth += 1,
                O::Else if self.dead_depth == 0 => self.do_else(),
                O::End if self.dead_depth > 0 => self.dead_depth -= 1,
                O::End => self.do_end(),
                _ => {}
            }
            return Ok(());
        }
        macro_rules! bin {
            ($m:ident) => {{
                let b = self.pop();
                let a = self.pop();
                let r = self.b.ins().$m(a, b);
                self.push(r);
            }};
        }
        macro_rules! un {
            ($m:ident) => {{
                let a = self.pop();
                let r = self.b.ins().$m(a);
                self.push(r);
            }};
        }
        match op {
            O::Nop => {}
            O::Unreachable => {
                self.trap_now(TRAP_UNREACHABLE);
                self.reachable = false;
            }
            O::Block { blockty } => {
                let (p, r) = self.block_sig(blockty)?;
                self.new_frame(Kind::Block, &p, &r);
            }
            O::Loop { blockty } => {
                let (p, r) = self.block_sig(blockty)?;
                let vals: Vec<Value> = (0..p.len()).map(|_| self.pop()).collect::<Vec<_>>().into_iter().rev().collect();
                let header = self.b.create_block();
                for t in &p {
                    self.b.append_block_param(header, *t);
                }
                let a = Self::jump_args(&vals);
                self.b.ins().jump(header, &a);
                self.b.switch_to_block(header);
                let hp = self.b.block_params(header).to_vec();
                self.new_frame_after_pop(Kind::Loop, p.len(), &r);
                self.ctrl.last_mut().expect("frame").header = Some(header);
                self.stack.extend(hp);
            }
            O::If { blockty } => {
                let (p, r) = self.block_sig(blockty)?;
                let cond = self.pop();
                let then_blk = self.b.create_block();
                let else_blk = self.b.create_block();
                self.new_frame(Kind::If, &p, &r);
                let saved = self.top_n(p.len());
                {
                    let f = self.ctrl.last_mut().expect("frame");
                    f.saved = saved;
                    f.else_blk = Some(else_blk);
                }
                self.b.ins().brif(cond, then_blk, &[], else_blk, &[]);
                self.b.switch_to_block(then_blk);
                self.b.seal_block(then_blk);
            }
            O::Else => self.do_else(),
            O::End => self.do_end(),
            O::Br { relative_depth } => {
                let (t, n) = self.target(relative_depth);
                let vals = self.top_n(n);
                let a = Self::jump_args(&vals);
                self.b.ins().jump(t, &a);
                self.reachable = false;
            }
            O::BrIf { relative_depth } => {
                let cond = self.pop();
                let (t, n) = self.target(relative_depth);
                let vals = self.top_n(n);
                let a = Self::jump_args(&vals);
                let cont = self.b.create_block();
                self.b.ins().brif(cond, t, &a, cont, &[]);
                self.b.switch_to_block(cont);
                self.b.seal_block(cont);
            }
            O::BrTable { targets } => {
                let idx = self.pop();
                let default = targets.default();
                let mut list = Vec::new();
                for t in targets.targets() {
                    list.push(t.map_err(cerr)?);
                }
                let (_, arity) = self.target(default);
                let vals = self.top_n(arity);
                let a = Self::jump_args(&vals);
                if list.is_empty() {
                    let (t, _) = self.target(default);
                    self.b.ins().jump(t, &a);
                } else {
                    let mut tramps: HashMap<u32, Block> = HashMap::new();
                    let mut order = Vec::new();
                    let mut blk_of = |s: &mut Self, depth: u32| -> Block {
                        let (t, _) = s.target(depth);
                        if arity == 0 {
                            return t;
                        }
                        *tramps.entry(depth).or_insert_with(|| {
                            order.push((depth, t));
                            s.b.create_block()
                        })
                    };
                    let mut calls = Vec::new();
                    for d in &list {
                        let blk = blk_of(self, *d);
                        calls.push(BlockCall::new(blk));
                    }
                    let dblk = blk_of(self, default);
                    let dcall = BlockCall::new(dblk);
                    let jt = self.b.create_jump_table(JumpTableData::new(dcall, &calls));
                    self.b.ins().br_table(idx, jt);
                    for (depth, t) in order {
                        let blk = tramps[&depth];
                        self.b.switch_to_block(blk);
                        self.b.seal_block(blk);
                        self.b.ins().jump(t, &a);
                    }
                }
                self.reachable = false;
            }
            O::Return => {
                let depth = self.ctrl.len() as u32 - 1;
                let (t, n) = self.target(depth);
                let vals = self.top_n(n);
                let a = Self::jump_args(&vals);
                self.b.ins().jump(t, &a);
                self.reachable = false;
            }
            O::Call { function_index } => {
                let np = self.env.info.sig_of_func(function_index).params.len();
                let args = self.top_n(np);
                self.stack.truncate(self.stack.len() - np);
                let rs = self.call_func(function_index, args);
                self.stack.extend(rs);
            }
            O::CallIndirect { type_index, table_index } => {
                let idx = self.pop();
                let sig = self.env.info.types[type_index as usize].clone();
                let want = self.env.info.type_ids[type_index as usize];
                let np = sig.params.len();
                let args = self.top_n(np);
                self.stack.truncate(self.stack.len() - np);
                let tcell = self.table_ptr(table_index);
                let tf = MemFlagsData::new().with_notrap().with_aligned(true).with_alias_region(Some(self.rg.table));
                let len = self.b.ins().load(types::I64, tf, tcell, OFF_TABLE_LEN);
                let i64v = self.b.ins().uextend(types::I64, idx);
                let oob = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, i64v, len);
                self.trap_if(oob, TRAP_TABLE_OOB);
                let ptr = self.b.ins().load(types::I64, tf, tcell, OFF_TABLE_PTR);
                let off = self.b.ins().ishl_imm_s(i64v, 3);
                let slot = self.b.ins().iadd(ptr, off);
                let entry = self.b.ins().load(types::I64, tf, slot, 0);
                let isnull = self.b.ins().icmp_imm_s(IntCC::Equal, entry, 0);
                self.trap_if(isnull, TRAP_CALL_NULL);
                let tid = self.b.ins().load(types::I64, imm_flags(), entry, OFF_ENTRY_TYPE);
                let bad = self.b.ins().icmp_imm_s(IntCC::NotEqual, tid, want as i64);
                self.trap_if(bad, TRAP_CALL_MISMATCH);
                let rs = self.call_entry(entry, &sig, args);
                self.stack.extend(rs);
            }
            O::Drop => {
                self.pop();
            }
            O::Select | O::TypedSelect { .. } => {
                let c = self.pop();
                let b = self.pop();
                let a = self.pop();
                let r = self.b.ins().select(c, a, b);
                self.push(r);
            }
            O::LocalGet { local_index } => {
                let v = self.b.use_var(self.locals[local_index as usize]);
                self.push(v);
            }
            O::LocalSet { local_index } => {
                let v = self.pop();
                self.b.def_var(self.locals[local_index as usize], v);
            }
            O::LocalTee { local_index } => {
                let v = *self.stack.last().expect("stack");
                self.b.def_var(self.locals[local_index as usize], v);
            }
            O::GlobalGet { global_index } => {
                let p = self.global_ptr(global_index);
                let ty = clif_ty(self.env.info.globals[global_index as usize].ty);
                let f = MemFlagsData::new().with_notrap().with_aligned(true).with_alias_region(Some(self.rg.globals));
                let v = self.b.ins().load(ty, f, p, 0);
                self.push(v);
            }
            O::GlobalSet { global_index } => {
                let v = self.pop();
                let p = self.global_ptr(global_index);
                let f = MemFlagsData::new().with_notrap().with_aligned(true).with_alias_region(Some(self.rg.globals));
                self.b.ins().store(f, v, p, 0);
            }
            O::I32Load { memarg } => self.load_op(&memarg, types::I32, Ext::None),
            O::I64Load { memarg } => self.load_op(&memarg, types::I64, Ext::None),
            O::F32Load { memarg } => self.load_op(&memarg, types::F32, Ext::None),
            O::F64Load { memarg } => self.load_op(&memarg, types::F64, Ext::None),
            O::I32Load8S { memarg } => self.load_op(&memarg, types::I32, Ext::S8),
            O::I32Load8U { memarg } => self.load_op(&memarg, types::I32, Ext::U8),
            O::I32Load16S { memarg } => self.load_op(&memarg, types::I32, Ext::S16),
            O::I32Load16U { memarg } => self.load_op(&memarg, types::I32, Ext::U16),
            O::I64Load8S { memarg } => self.load_op(&memarg, types::I64, Ext::S8),
            O::I64Load8U { memarg } => self.load_op(&memarg, types::I64, Ext::U8),
            O::I64Load16S { memarg } => self.load_op(&memarg, types::I64, Ext::S16),
            O::I64Load16U { memarg } => self.load_op(&memarg, types::I64, Ext::U16),
            O::I64Load32S { memarg } => self.load_op(&memarg, types::I64, Ext::S32),
            O::I64Load32U { memarg } => self.load_op(&memarg, types::I64, Ext::U32),
            O::I32Store { memarg } | O::I64Store { memarg } | O::F32Store { memarg } | O::F64Store { memarg } => self.store_op(&memarg, 0),
            O::I32Store8 { memarg } | O::I64Store8 { memarg } => self.store_op(&memarg, 8),
            O::I32Store16 { memarg } | O::I64Store16 { memarg } => self.store_op(&memarg, 16),
            O::I64Store32 { memarg } => self.store_op(&memarg, 32),
            O::MemorySize { .. } => {
                let fl = imm_flags();
                let cell = self.b.ins().load(types::I64, fl, self.vmctx, OFF_MEM);
                let cf = MemFlagsData::new().with_notrap().with_aligned(true).with_alias_region(Some(self.rg.memcell));
                let len = self.b.ins().load(types::I64, cf, cell, OFF_MEM_LEN);
                let pages = self.b.ins().ushr_imm_u(len, 16);
                let r = self.b.ins().ireduce(types::I32, pages);
                self.push(r);
            }
            O::MemoryGrow { .. } => {
                let d = self.pop();
                let vm = self.vmctx;
                let r = self.call_helper(H::MemGrow, &[vm, d]).expect("result");
                self.push(r);
            }
            O::I32Const { value } => {
                let v = self.b.ins().iconst(types::I32, value as i64);
                self.push(v);
            }
            O::I64Const { value } => {
                let v = self.b.ins().iconst(types::I64, value);
                self.push(v);
            }
            O::F32Const { value } => {
                let v = self.b.ins().f32const(Ieee32::with_bits(value.bits()));
                self.push(v);
            }
            O::F64Const { value } => {
                let v = self.b.ins().f64const(Ieee64::with_bits(value.bits()));
                self.push(v);
            }
            O::I32Eqz | O::I64Eqz => {
                let a = self.pop();
                let c = self.b.ins().icmp_imm_s(IntCC::Equal, a, 0);
                let r = self.bool32(c);
                self.push(r);
            }
            O::I32Eq | O::I64Eq => self.icmp_op(IntCC::Equal),
            O::I32Ne | O::I64Ne => self.icmp_op(IntCC::NotEqual),
            O::I32LtS | O::I64LtS => self.icmp_op(IntCC::SignedLessThan),
            O::I32LtU | O::I64LtU => self.icmp_op(IntCC::UnsignedLessThan),
            O::I32GtS | O::I64GtS => self.icmp_op(IntCC::SignedGreaterThan),
            O::I32GtU | O::I64GtU => self.icmp_op(IntCC::UnsignedGreaterThan),
            O::I32LeS | O::I64LeS => self.icmp_op(IntCC::SignedLessThanOrEqual),
            O::I32LeU | O::I64LeU => self.icmp_op(IntCC::UnsignedLessThanOrEqual),
            O::I32GeS | O::I64GeS => self.icmp_op(IntCC::SignedGreaterThanOrEqual),
            O::I32GeU | O::I64GeU => self.icmp_op(IntCC::UnsignedGreaterThanOrEqual),
            O::F32Eq | O::F64Eq => self.fcmp_op(FloatCC::Equal),
            O::F32Ne | O::F64Ne => self.fcmp_op(FloatCC::NotEqual),
            O::F32Lt | O::F64Lt => self.fcmp_op(FloatCC::LessThan),
            O::F32Gt | O::F64Gt => self.fcmp_op(FloatCC::GreaterThan),
            O::F32Le | O::F64Le => self.fcmp_op(FloatCC::LessThanOrEqual),
            O::F32Ge | O::F64Ge => self.fcmp_op(FloatCC::GreaterThanOrEqual),
            O::I32Clz | O::I64Clz => un!(clz),
            O::I32Ctz | O::I64Ctz => un!(ctz),
            O::I32Popcnt | O::I64Popcnt => un!(popcnt),
            O::I32Add | O::I64Add => bin!(iadd),
            O::I32Sub | O::I64Sub => bin!(isub),
            O::I32Mul | O::I64Mul => bin!(imul),
            O::I32DivS | O::I64DivS => self.div_op(true, false),
            O::I32DivU | O::I64DivU => self.div_op(false, false),
            O::I32RemS | O::I64RemS => self.div_op(true, true),
            O::I32RemU | O::I64RemU => self.div_op(false, true),
            O::I32And | O::I64And => bin!(band),
            O::I32Or | O::I64Or => bin!(bor),
            O::I32Xor | O::I64Xor => bin!(bxor),
            O::I32Shl | O::I64Shl => bin!(ishl),
            O::I32ShrS | O::I64ShrS => bin!(sshr),
            O::I32ShrU | O::I64ShrU => bin!(ushr),
            O::I32Rotl | O::I64Rotl => bin!(rotl),
            O::I32Rotr | O::I64Rotr => bin!(rotr),
            O::F32Abs | O::F64Abs => un!(fabs),
            O::F32Neg | O::F64Neg => un!(fneg),
            O::F32Ceil | O::F64Ceil => un!(ceil),
            O::F32Floor | O::F64Floor => un!(floor),
            O::F32Trunc | O::F64Trunc => un!(trunc),
            O::F32Nearest | O::F64Nearest => un!(nearest),
            O::F32Sqrt | O::F64Sqrt => un!(sqrt),
            O::F32Add | O::F64Add => bin!(fadd),
            O::F32Sub | O::F64Sub => bin!(fsub),
            O::F32Mul | O::F64Mul => bin!(fmul),
            O::F32Div | O::F64Div => bin!(fdiv),
            O::F32Min | O::F64Min => bin!(fmin),
            O::F32Max | O::F64Max => bin!(fmax),
            O::F32Copysign | O::F64Copysign => bin!(fcopysign),
            O::I32WrapI64 => {
                let a = self.pop();
                let r = self.b.ins().ireduce(types::I32, a);
                self.push(r);
            }
            O::I32TruncF32S | O::I32TruncF64S => self.trunc_op(types::I32, true, false),
            O::I32TruncF32U | O::I32TruncF64U => self.trunc_op(types::I32, false, false),
            O::I64TruncF32S | O::I64TruncF64S => self.trunc_op(types::I64, true, false),
            O::I64TruncF32U | O::I64TruncF64U => self.trunc_op(types::I64, false, false),
            O::I32TruncSatF32S | O::I32TruncSatF64S => self.trunc_op(types::I32, true, true),
            O::I32TruncSatF32U | O::I32TruncSatF64U => self.trunc_op(types::I32, false, true),
            O::I64TruncSatF32S | O::I64TruncSatF64S => self.trunc_op(types::I64, true, true),
            O::I64TruncSatF32U | O::I64TruncSatF64U => self.trunc_op(types::I64, false, true),
            O::I64ExtendI32S => {
                let a = self.pop();
                let r = self.b.ins().sextend(types::I64, a);
                self.push(r);
            }
            O::I64ExtendI32U => {
                let a = self.pop();
                let r = self.b.ins().uextend(types::I64, a);
                self.push(r);
            }
            O::F32ConvertI32S | O::F32ConvertI64S => {
                let a = self.pop();
                let r = self.b.ins().fcvt_from_sint(types::F32, a);
                self.push(r);
            }
            O::F32ConvertI32U | O::F32ConvertI64U => {
                let a = self.pop();
                let r = self.b.ins().fcvt_from_uint(types::F32, a);
                self.push(r);
            }
            O::F64ConvertI32S | O::F64ConvertI64S => {
                let a = self.pop();
                let r = self.b.ins().fcvt_from_sint(types::F64, a);
                self.push(r);
            }
            O::F64ConvertI32U | O::F64ConvertI64U => {
                let a = self.pop();
                let r = self.b.ins().fcvt_from_uint(types::F64, a);
                self.push(r);
            }
            O::F32DemoteF64 => {
                let a = self.pop();
                let r = self.b.ins().fdemote(types::F32, a);
                self.push(r);
            }
            O::F64PromoteF32 => {
                let a = self.pop();
                let r = self.b.ins().fpromote(types::F64, a);
                self.push(r);
            }
            O::I32ReinterpretF32 => self.bitcast(types::I32),
            O::I64ReinterpretF64 => self.bitcast(types::I64),
            O::F32ReinterpretI32 => self.bitcast(types::F32),
            O::F64ReinterpretI64 => self.bitcast(types::F64),
            O::I32Extend8S => self.extend(types::I8, types::I32),
            O::I32Extend16S => self.extend(types::I16, types::I32),
            O::I64Extend8S => self.extend(types::I8, types::I64),
            O::I64Extend16S => self.extend(types::I16, types::I64),
            O::I64Extend32S => self.extend(types::I32, types::I64),
            O::RefNull { .. } => {
                let v = self.b.ins().iconst(types::I64, 0);
                self.push(v);
            }
            O::RefIsNull => {
                let a = self.pop();
                let c = self.b.ins().icmp_imm_s(IntCC::Equal, a, 0);
                let r = self.bool32(c);
                self.push(r);
            }
            O::RefFunc { function_index } => {
                let fl = imm_flags();
                let funcs = self.b.ins().load(types::I64, fl, self.vmctx, OFF_FUNCS);
                let e = self.b.ins().load(types::I64, fl, funcs, 8 * function_index as i32);
                self.push(e);
            }
            O::TableGet { table } => {
                let i = self.pop();
                let vm = self.vmctx;
                let t = self.i32c(table);
                let r = self.run_helper_checked(H::TableGet, &[vm, t, i]).expect("result");
                self.push(r);
            }
            O::TableSet { table } => {
                let v = self.pop();
                let i = self.pop();
                let vm = self.vmctx;
                let t = self.i32c(table);
                self.run_helper_checked(H::TableSet, &[vm, t, i, v]);
            }
            O::TableSize { table } => {
                let vm = self.vmctx;
                let t = self.i32c(table);
                let r = self.call_helper(H::TableSize, &[vm, t]).expect("result");
                self.push(r);
            }
            O::TableGrow { table } => {
                let d = self.pop();
                let v = self.pop();
                let vm = self.vmctx;
                let t = self.i32c(table);
                let r = self.call_helper(H::TableGrow, &[vm, t, v, d]).expect("result");
                self.push(r);
            }
            O::TableFill { table } => {
                let n = self.pop();
                let v = self.pop();
                let i = self.pop();
                let vm = self.vmctx;
                let t = self.i32c(table);
                self.run_helper_checked(H::TableFill, &[vm, t, i, v, n]);
            }
            O::TableCopy { dst_table, src_table } => {
                let n = self.pop();
                let s = self.pop();
                let d = self.pop();
                let vm = self.vmctx;
                let dt = self.i32c(dst_table);
                let st = self.i32c(src_table);
                self.run_helper_checked(H::TableCopy, &[vm, dt, st, d, s, n]);
            }
            O::TableInit { elem_index, table } => {
                let n = self.pop();
                let s = self.pop();
                let d = self.pop();
                let vm = self.vmctx;
                let t = self.i32c(table);
                let e = self.i32c(elem_index);
                self.run_helper_checked(H::TableInit, &[vm, t, e, d, s, n]);
            }
            O::ElemDrop { elem_index } => {
                let vm = self.vmctx;
                let e = self.i32c(elem_index);
                self.call_helper(H::ElemDrop, &[vm, e]);
            }
            O::MemoryCopy { .. } => {
                let n = self.pop();
                let s = self.pop();
                let d = self.pop();
                let vm = self.vmctx;
                self.run_helper_checked(H::MemCopy, &[vm, d, s, n]);
            }
            O::MemoryFill { .. } => {
                let n = self.pop();
                let v = self.pop();
                let d = self.pop();
                let vm = self.vmctx;
                self.run_helper_checked(H::MemFill, &[vm, d, v, n]);
            }
            O::MemoryInit { data_index, .. } => {
                let n = self.pop();
                let s = self.pop();
                let d = self.pop();
                let vm = self.vmctx;
                let seg = self.i32c(data_index);
                self.run_helper_checked(H::MemInit, &[vm, seg, d, s, n]);
            }
            O::DataDrop { data_index } => {
                let vm = self.vmctx;
                let seg = self.i32c(data_index);
                self.call_helper(H::DataDrop, &[vm, seg]);
            }
            other => return Err(CompileError(format!("unsupported operator {other:?}"))),
        }
        Ok(())
    }

    fn new_frame_after_pop(&mut self, kind: Kind, np: usize, results: &[Type]) {
        let end = self.b.create_block();
        for r in results {
            self.b.append_block_param(end, *r);
        }
        let height = self.stack.len();
        self.ctrl.push(Frame { kind, end, header: None, else_blk: None, height, nparams: np, nresults: results.len(), saved: Vec::new(), end_used: false, else_seen: false });
    }

    fn global_ptr(&mut self, g: u32) -> Value {
        let fl = imm_flags();
        let gp = self.b.ins().load(types::I64, fl, self.vmctx, OFF_GLOBALS);
        self.b.ins().load(types::I64, fl, gp, 8 * g as i32)
    }

    fn bitcast(&mut self, to: Type) {
        let a = self.pop();
        let r = self.b.ins().bitcast(to, MemFlagsData::new(), a);
        self.push(r);
    }

    fn extend(&mut self, narrow: Type, wide: Type) {
        let a = self.pop();
        let n = if self.b.func.dfg.value_type(a) == narrow { a } else { self.b.ins().ireduce(narrow, a) };
        let r = self.b.ins().sextend(wide, n);
        self.push(r);
    }
}

fn conv_valtype(t: wp::ValType) -> Result<Ty, CompileError> {
    match t {
        wp::ValType::I32 => Ok(Ty::I32),
        wp::ValType::I64 => Ok(Ty::I64),
        wp::ValType::F32 => Ok(Ty::F32),
        wp::ValType::F64 => Ok(Ty::F64),
        wp::ValType::Ref(r) if r.is_func_ref() => Ok(Ty::FuncRef),
        other => Err(CompileError(format!("unsupported value type {other:?}"))),
    }
}

fn build_defined(env: &Env<'_>, func_idx: usize, body: &wp::FunctionBody<'_>) -> Result<Session, CompileError> {
    let mut s = Session::new(Target::Jit);
    define_body(&mut s, env, func_idx, body)?;
    Ok(s)
}

fn define_body(s: &mut Session, env: &Env<'_>, func_idx: usize, body: &wp::FunctionBody<'_>) -> Result<(), CompileError> {
    let info = env.info;
    let ft = info.sig_of_func(func_idx as u32).clone();
    let b = FunctionBuilder::new(&mut s.proc, wasm_sig(env.cc, &ft), s.syms.clone());
    let ret_tys: Vec<Type> = ft.results.iter().map(|t| clif_ty(*t)).collect();
    let (mut fx, params) = Fx::new(b, env, ret_tys);
    let stack_flags = MemFlagsData::new().with_notrap().with_aligned(true);
    let sp = fx.b.ins().get_stack_pointer(types::I64);
    let lim = fx.b.ins().load(types::I64, stack_flags, fx.vmctx, OFF_STACK_LIMIT);
    let ovf = fx.b.ins().icmp(IntCC::UnsignedLessThan, sp, lim);
    fx.trap_if(ovf, C_STACK);
    for (i, t) in ft.params.iter().enumerate() {
        let v = fx.b.declare_var(clif_ty(*t));
        fx.b.def_var(v, params[i + 1]);
        fx.locals.push(v);
    }
    let mut lr = body.get_locals_reader().map_err(cerr)?;
    let nl = lr.get_count();
    let mut local_tys = Vec::new();
    for _ in 0..nl {
        let (c, t) = lr.read().map_err(cerr)?;
        let t = clif_ty_of(conv_valtype(t)?);
        for _ in 0..c {
            local_tys.push(t);
        }
    }
    for t in local_tys {
        let v = fx.b.declare_var(t);
        let z = fx.zero(t);
        fx.b.def_var(v, z);
        fx.locals.push(v);
    }
    let results = ft.results.iter().map(|t| clif_ty(*t)).collect::<Vec<_>>();
    fx.new_frame(Kind::Func, &[], &results);
    let mut ops = body.get_operators_reader().map_err(cerr)?;
    while !ops.eof() {
        let op = ops.read().map_err(cerr)?;
        fx.translate_op(op)?;
    }
    fx.finish();
    Ok(())
}

fn build_array_wrapper(env: &Env<'_>, f: usize) -> Result<Session, CompileError> {
    let mut s = Session::new(Target::Jit);
    array_body(&mut s, env, f);
    Ok(s)
}

fn array_body(s: &mut Session, env: &Env<'_>, f: usize) {
    let ft = env.info.sig_of_func(f as u32).clone();
    let b = FunctionBuilder::new(&mut s.proc, array_sig(env.cc), s.syms.clone());
    let (mut fx, params) = Fx::new(b, env, vec![]);
    let buf = params[1];
    let fl = MemFlagsData::new().with_notrap();
    let mut args = Vec::new();
    for (i, t) in ft.params.iter().enumerate() {
        args.push(fx.b.ins().load(clif_ty(*t), fl, buf, 8 * i as i32));
    }
    let rs = fx.call_func(f as u32, args);
    for (i, r) in rs.iter().enumerate() {
        fx.b.ins().store(fl, *r, buf, 8 * i as i32);
    }
    fx.b.ins().return_(&[]);
    fx.finish();
}

fn build_trampoline(env: &Env<'_>, f: usize) -> Result<Session, CompileError> {
    let mut s = Session::new(Target::Jit);
    trampoline_body(&mut s, env, f);
    Ok(s)
}

fn trampoline_body(s: &mut Session, env: &Env<'_>, f: usize) {
    let ft = env.info.sig_of_func(f as u32).clone();
    let b = FunctionBuilder::new(&mut s.proc, wasm_sig(env.cc, &ft), s.syms.clone());
    let ret_tys: Vec<Type> = ft.results.iter().map(|t| clif_ty(*t)).collect();
    let (mut fx, params) = Fx::new(b, env, ret_tys);
    let slots = ft.params.len().max(ft.results.len()).max(1) as u32;
    let ss = fx.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, slots * 8, 3));
    for (i, _) in ft.params.iter().enumerate() {
        fx.b.ins().stack_store(types::I64, params[i + 1], ss, 8 * i as i32);
    }
    let addr = fx.b.ins().stack_addr(types::I64, ss, 0);
    let idx = fx.i32c(f as u32);
    let vm = fx.vmctx;
    fx.call_helper(H::HostCall, &[vm, idx, addr]);
    let mut rs = Vec::new();
    for (i, t) in ft.results.iter().enumerate() {
        rs.push(fx.b.ins().stack_load(clif_ty(*t), ss, 8 * i as i32));
    }
    fx.emit_return(&rs);
    fx.finish();
}

fn jit(s: Session, what: &dyn Fn() -> String) -> Result<*const u8, CompileError> {
    compile_jit(Built { session: s, ok: true }).map(|c| c.start as *const u8).map_err(|e| CompileError(format!("codegen failed for {}: {e}", what())))
}

pub fn compile(info: &ModuleInfo, bodies: &[wp::FunctionBody<'_>], _verify: bool) -> Result<Compiled, CompileError> {
    let n_funcs = info.func_types.len();
    let n_imp = info.n_func_imports;
    let table: &'static mut [usize] = Box::leak(vec![0usize; n_funcs.max(1)].into_boxed_slice());
    let env = Env { info, table: table.as_ptr() as usize, cc: CallConv::host(), frontend: TargetFrontendConfig::host() };
    let mut defined = Vec::with_capacity(bodies.len());
    for (d, body) in bodies.iter().enumerate() {
        let f = n_imp + d;
        let p = jit(build_defined(&env, f, body)?, &|| format!("function {f}"))?;
        table[f] = p as usize;
        defined.push(p);
    }
    let mut tramps = Vec::with_capacity(n_imp);
    for f in 0..n_imp {
        tramps.push(jit(build_trampoline(&env, f)?, &|| format!("trampoline {f}"))?);
    }
    let mut arrays = Vec::with_capacity(n_funcs);
    for f in 0..n_funcs {
        arrays.push(jit(build_array_wrapper(&env, f)?, &|| format!("wrapper {f}"))?);
    }
    Ok(Compiled { defined, tramps, arrays })
}

pub fn install() {
    overture_wasm::set_compiler(compile);
}

#[cfg(test)]
mod tests {
    use overture_wasm::{Extern, FuncType, ImportValue, Instance, Module, Trap, Val, ValType};
    use std::rc::Rc;

    fn inst(src: &str, imports: Vec<ImportValue>) -> Rc<Instance> {
        super::install();
        let bytes = wat::parse_str(src).unwrap();
        let m = Module::new(&bytes).unwrap();
        Instance::new(&m, imports).unwrap_or_else(|e| panic!("{e:?}"))
    }

    fn call(i: &Instance, name: &str, args: &[Val]) -> Result<Vec<Val>, Trap> {
        match i.export(name) {
            Some(Extern::Func(f)) => f.call(args),
            _ => panic!("no export {name}"),
        }
    }

    #[test]
    fn recursion_loops_and_branch_tables() {
        let i = inst(
            r#"(module
                (func $fib (export "fib") (param i32) (result i32)
                  (if (result i32) (i32.lt_s (local.get 0) (i32.const 2))
                    (then (local.get 0))
                    (else (i32.add (call $fib (i32.sub (local.get 0) (i32.const 1))) (call $fib (i32.sub (local.get 0) (i32.const 2)))))))
                (func (export "sum") (param i32) (result i64) (local i64)
                  (block $done (loop $l
                    (br_if $done (i32.eqz (local.get 0)))
                    (local.set 1 (i64.add (local.get 1) (i64.extend_i32_u (local.get 0))))
                    (local.set 0 (i32.sub (local.get 0) (i32.const 1)))
                    (br $l)))
                  (local.get 1))
                (func (export "pick") (param i32) (result i32)
                  (block $c (block $b (block $a (br_table $a $b $c (local.get 0))) (return (i32.const 10))) (return (i32.const 20)))
                  (i32.const 30)))"#,
            vec![],
        );
        assert_eq!(call(&i, "fib", &[Val::I32(20)]).unwrap(), vec![Val::I32(6765)]);
        assert_eq!(call(&i, "sum", &[Val::I32(100000)]).unwrap(), vec![Val::I64(5000050000)]);
        let picks: Vec<Val> = (0..5).map(|k| call(&i, "pick", &[Val::I32(k)]).unwrap()[0]).collect();
        assert_eq!(picks, vec![Val::I32(10), Val::I32(20), Val::I32(30), Val::I32(30), Val::I32(30)]);
    }

    #[test]
    fn memory_bit_ops_and_conversions() {
        let i = inst(
            r#"(module (memory 1)
                (func (export "mem") (param i32 i32) (result i64)
                  (i32.store8 (local.get 0) (local.get 1))
                  (i32.store16 offset=2 (local.get 0) (local.get 1))
                  (i64.add (i64.load8_s (local.get 0)) (i64.load16_u offset=2 (local.get 0))))
                (func (export "bits") (param i64) (result i64)
                  (i64.add (i64.add (i64.clz (local.get 0)) (i64.mul (i64.ctz (local.get 0)) (i64.const 100))) (i64.mul (i64.popcnt (local.get 0)) (i64.const 10000))))
                (func (export "bits32") (param i32) (result i32)
                  (i32.add (i32.add (i32.clz (local.get 0)) (i32.mul (i32.ctz (local.get 0)) (i32.const 100))) (i32.mul (i32.popcnt (local.get 0)) (i32.const 10000))))
                (func (export "rot") (param i32 i32) (result i32) (i32.xor (i32.rotl (local.get 0) (local.get 1)) (i32.rotr (local.get 0) (local.get 1))))
                (func (export "near") (param f64) (result f64) (f64.nearest (local.get 0)))
                (func (export "satu") (param f64) (result i32) (i32.trunc_sat_f64_u (local.get 0)))
                (func (export "satu64") (param f64) (result i64) (i64.trunc_sat_f64_u (local.get 0)))
                (func (export "div") (param i32 i32) (result i32) (i32.div_s (local.get 0) (local.get 1))))"#,
            vec![],
        );
        assert_eq!(call(&i, "mem", &[Val::I32(16), Val::I32(0x1ff)]).unwrap(), vec![Val::I64(-1 + 0x1ff)]);
        for x in [0i64, 1, 0x80, 0x00f0_0000_0000_1000, -1] {
            let want = x.leading_zeros() as i64 + 100 * x.trailing_zeros() as i64 + 10000 * x.count_ones() as i64;
            assert_eq!(call(&i, "bits", &[Val::I64(x)]).unwrap(), vec![Val::I64(want)], "{x:#x}");
            let y = x as i32;
            let want32 = y.leading_zeros() as i32 + 100 * y.trailing_zeros() as i32 + 10000 * y.count_ones() as i32;
            assert_eq!(call(&i, "bits32", &[Val::I32(y)]).unwrap(), vec![Val::I32(want32)], "{y:#x}");
        }
        assert_eq!(call(&i, "rot", &[Val::I32(0x1234_5678), Val::I32(8)]).unwrap(), vec![Val::I32(0x1234_5678u32.rotate_left(8) as i32 ^ 0x1234_5678u32.rotate_right(8) as i32)]);
        for (x, want) in [(2.5, 2.0), (3.5, 4.0), (-2.5, -2.0), (1.4, 1.0)] {
            assert_eq!(call(&i, "near", &[Val::F64(x)]).unwrap(), vec![Val::F64(want)]);
        }
        for (x, want) in [(-5.0, 0u32), (f64::NAN, 0), (4e9, 4_000_000_000), (1e12, u32::MAX), (7.9, 7)] {
            assert_eq!(call(&i, "satu", &[Val::F64(x)]).unwrap(), vec![Val::I32(want as i32)], "{x}");
        }
        for (x, want) in [(-1.0, 0u64), (1e19, 10_000_000_000_000_000_000), (1e30, u64::MAX), (123.7, 123)] {
            assert_eq!(call(&i, "satu64", &[Val::F64(x)]).unwrap(), vec![Val::I64(want as i64)], "{x}");
        }
        assert_eq!(call(&i, "div", &[Val::I32(-7), Val::I32(2)]).unwrap(), vec![Val::I32(-3)]);
        assert!(call(&i, "div", &[Val::I32(1), Val::I32(0)]).is_err());
    }

    #[test]
    fn f32_values_round_trip() {
        let i = inst(
            r#"(module
                (func (export "id") (param f32) (result f32) (local.get 0))
                (func (export "add") (param f32 f32) (result f32) (f32.add (local.get 0) (local.get 1)))
                (func (export "k") (result f32) (f32.const 1.5))
                (func (export "mix") (param f32 f64) (result f64) (f64.add (f64.promote_f32 (local.get 0)) (local.get 1)))
                (func (export "dem") (param f64) (result f32) (f32.demote_f64 (local.get 0))))"#,
            vec![],
        );
        assert_eq!(call(&i, "id", &[Val::F32(0.1f32)]).unwrap(), vec![Val::F32(0.1f32)]);
        assert_eq!(call(&i, "add", &[Val::F32(1.25f32), Val::F32(2.5f32)]).unwrap(), vec![Val::F32(3.75f32)]);
        assert_eq!(call(&i, "k", &[]).unwrap(), vec![Val::F32(1.5f32)]);
        assert_eq!(call(&i, "mix", &[Val::F32(0.5f32), Val::F64(2.0)]).unwrap(), vec![Val::F64(2.5)]);
        assert_eq!(call(&i, "dem", &[Val::F64(0.1)]).unwrap(), vec![Val::F32(0.1f32)]);
    }

    #[test]
    fn host_imports_and_indirect_calls() {
        let ft = FuncType { params: vec![ValType::I32], results: vec![ValType::I32] };
        let host: overture_wasm::HostFn = Rc::new(|a: &[Val]| match a[0] {
            Val::I32(x) => Ok(vec![Val::I32(x * 3)]),
            _ => Err("bad".into()),
        });
        let i = inst(
            r#"(module
                (import "env" "triple" (func $t (param i32) (result i32)))
                (type $u (func (param i32) (result i32)))
                (table 2 funcref)
                (elem (i32.const 0) $t $inc)
                (func $inc (param i32) (result i32) (i32.add (local.get 0) (i32.const 1)))
                (func (export "go") (param i32 i32) (result i32) (call_indirect (type $u) (local.get 1) (local.get 0))))"#,
            vec![ImportValue::Func(ft, host)],
        );
        assert_eq!(call(&i, "go", &[Val::I32(0), Val::I32(5)]).unwrap(), vec![Val::I32(15)]);
        assert_eq!(call(&i, "go", &[Val::I32(1), Val::I32(5)]).unwrap(), vec![Val::I32(6)]);
        assert!(call(&i, "go", &[Val::I32(2), Val::I32(5)]).is_err());
    }
}
