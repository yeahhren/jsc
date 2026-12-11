use crate::emit::heap;

use crate::plan::Plan;
use crate::ssa::ir::*;
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{
    self, types, FuncRef, InstBuilder, MemFlagsData, SourceLoc, StackSlot, StackSlotData, StackSlotKind, Value,
};
use cranelift_frontend::{FunctionBuilder, Variable};
use overture_engine::elems::{HOLE_BITS, HOLE_INT};
use overture_engine::fast_ic::{
    PropCache, KIND_OWN_READ, KIND_OWN_WRITE, KIND_PROTO_READ, PC_HOLDER, PC_HSHAPE, PC_IDX, PC_KIND, PC_SHAPE,
};
use overture_engine::gc::handle::{F_OLD, F_REMEMBERED};
use overture_engine::layout::Layout as Layout2;
use overture_engine::property::T_ACC;
use overture_engine::value::{
    EMPTY_BITS, NULL_BITS, NUM_LIMIT, PTR_MASK, TAG_SHIFT, T_BOOL, T_OBJ, T_STR, T_SYM, UNDEFINED_BITS,
};
use std::collections::HashMap;

pub mod poly;

const T: MemFlagsData = MemFlagsData::trusted();

pub fn intr_known(fb: &crate::Feedback, argc: u32, site: u64) -> Option<i64> {
    if site == 0 || !(argc == 1 || argc == 2) {
        return None;
    }
    let id = fb.call(site as usize).intr as i64;
    let ok1 = [1, 2, 3, 4, 5, 8, 9, 10, 11, 12, 16, 17, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55];
    let ok2 = [6, 7, 13, 14, 15, 60];
    if (argc == 1 && ok1.contains(&id)) || (argc == 2 && ok2.contains(&id)) {
        Some(id)
    } else {
        None
    }
}

pub static FORCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

extern "C" fn note_exit(pc: u32) {
    eprintln!("ssa exit pc={pc}");
}

pub struct Layout {
    pub mem_of: Vec<Option<usize>>,
    pub nmem: usize,
    pub xfer_of: Vec<Option<usize>>,
    pub nxfer: usize,
    pub max_depth: usize,
    pub remap: Option<(HashMap<usize, usize>, HashMap<usize, usize>)>,
}

impl Layout {
    pub fn new(plan: &Plan) -> Layout {
        let n = plan.locals.len();
        let mut mem_of = vec![None; n];
        let mut xfer_of = vec![None; n];
        let (mut nmem, mut nxfer) = (0, 0);
        for i in 0..n {
            if plan.num_class[i] {
                xfer_of[i] = Some(nxfer);
                nxfer += 1;
            } else if !plan.env_mode {
                mem_of[i] = Some(nmem);
                nmem += 1;
            }
        }
        Layout { mem_of, nmem, xfer_of, nxfer, max_depth: plan.max_depth, remap: None }
    }
}

pub struct Lower<'a, 'b> {
    pub b: FunctionBuilder<'b>,
    g: &'a Graph,
    lay: &'a Layout,
    hrefs: HashMap<&'static str, FuncRef>,
    landing: usize,
    ctx_code: Option<usize>,
    vm: Value,
    ctx: Value,
    ctx0: Value,
    args: Value,
    argc: Value,
    out: Value,
    win: StackSlot,
    win_n: usize,
    exc: StackSlot,
    tmp: StackSlot,
    frame: StackSlot,
    pub ocb: usize,
    pub exit_sites: Vec<(u32, crate::ssa::exit_profile::ExitKind)>,
    osr_frame: Option<Value>,
    osr_xfer: Option<Value>,
    xfer: StackSlot,
    undef_ss: StackSlot,
    gen: Option<StackSlot>,
    cx: Option<StackSlot>,
    fb: std::sync::Arc<crate::Feedback>,
    vals: Vec<Option<Value>>,
    bools: HashMap<NodeId, Value>,
    blocks: Vec<Option<ir::Block>>,
    budget: Variable,
    layout: Option<Layout2>,
    trace_exits: bool,
    meta: MemFlagsData,
    heap: MemFlagsData,
    numeric: std::collections::HashSet<NodeId>,
    optr: HashMap<NodeId, (Value, Option<Value>)>,
    exit_blocks: HashMap<NodeId, ir::Block>,
    casts: HashMap<Value, Value>,
    ints: HashMap<NodeId, Value>,
    floats: HashMap<NodeId, Value>,
    bounded: std::collections::HashSet<NodeId>,
    neg_zero_ok: std::collections::HashSet<NodeId>,
    force: u64,
    srcloc: bool,
}

fn slot(b: &mut FunctionBuilder, words: usize) -> StackSlot {
    b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, (words.max(1) * 8) as u32, 3))
}

impl<'a, 'b> Lower<'a, 'b> {
    pub fn new(
        mut b: FunctionBuilder<'b>,
        g: &'a Graph,
        lay: &'a Layout,
        hrefs: HashMap<&'static str, FuncRef>,
        landing: usize,
        ctx_code: Option<usize>,
        fb: std::sync::Arc<crate::Feedback>,
    ) -> Self {
        let mut win_n = 4;
        let mut has_gen = false;
        for n in &g.nodes {
            if n.dead {
                continue;
            }
            win_n = win_n.max(n.kids.len() + 1);
            if let Kind::Generic { pops, pushes, .. } = n.kind {
                has_gen = true;
                win_n = win_n.max(pops as usize + 1).max(pushes as usize + 1);
            }
            if let Kind::VecLoop(k) = n.kind {
                win_n = win_n.max((k & 0xff) as usize + 1);
            }
        }
        let win = slot(&mut b, win_n);
        let exc = slot(&mut b, 1);
        let tmp = slot(&mut b, 2);
        let frame = slot(&mut b, lay.nmem + lay.max_depth + 1);
        let xfer = slot(&mut b, lay.nxfer);
        let undef_ss = slot(&mut b, 1);
        let gen = if has_gen {
            Some(b.create_sized_stack_slot(StackSlotData::new(
                StackSlotKind::ExplicitSlot,
                overture_engine::fast::GEN_FRAME_SIZE as u32,
                3,
            )))
        } else {
            None
        };
        let budget = b.declare_var(types::I32);
        let dummy = Value::from_u32(0);
        let o = overture_base::options();
        let mr = b.func.dfg.alias_regions.insert(ir::AliasRegionData { user_id: 1, description: "meta".into() });
        let hr = b.func.dfg.alias_regions.insert(ir::AliasRegionData { user_id: 2, description: "heap".into() });
        Lower {
            b,
            g,
            lay,
            hrefs,
            landing,
            ctx_code,
            vm: dummy,
            ctx: dummy,
            ctx0: dummy,
            args: dummy,
            argc: dummy,
            out: dummy,
            win,
            win_n,
            exc,
            tmp,
            frame,
            ocb: 0,
            exit_sites: Vec::new(),
            osr_frame: None,
            osr_xfer: None,
            xfer,
            undef_ss,
            gen,
            cx: None,
            fb,
            vals: vec![None; g.nodes.len()],
            bools: HashMap::new(),
            blocks: vec![None; g.blocks.len()],
            budget,
            layout: crate::layout(),
            trace_exits: o.ssa_dump.iter().any(|d| d == "exits"),
            meta: T.with_alias_region(Some(mr)),
            heap: T.with_alias_region(Some(hr)),
            numeric: std::collections::HashSet::new(),
            optr: HashMap::new(),
            exit_blocks: HashMap::new(),
            casts: HashMap::new(),
            ints: HashMap::new(),
            floats: HashMap::new(),
            bounded: std::collections::HashSet::new(),
            neg_zero_ok: std::collections::HashSet::new(),
            force: o.ssa_force_exit as u64,
            srcloc: crate::pcmap::enabled(),
        }
    }

    fn addr(&mut self, ss: StackSlot, off: i32) -> Value {
        self.b.ins().stack_addr(types::I64, ss, off)
    }

    fn w(&mut self, i: usize) -> Value {
        let ss = self.win;
        self.addr(ss, (i * 8) as i32)
    }

    fn i32c(&mut self, v: i64) -> Value {
        self.b.ins().iconst(types::I32, v)
    }

    fn i64c(&mut self, v: i64) -> Value {
        self.b.ins().iconst(types::I64, v)
    }

    fn call(&mut self, name: &'static str, args: &[Value]) -> Option<Value> {
        let r = self.hrefs[name];
        let c = self.b.ins().call(r, args);
        self.b.inst_results(c).first().copied()
    }

    fn val(&self, e: Edge) -> Value {
        self.vals[e.node().idx()].unwrap_or_else(|| panic!("ssa: v{} has no value", e.node().0))
    }

    fn ld(&mut self, a: Value, off: i32) -> Value {
        self.b.ins().load(types::I64, T, a, off)
    }

    fn st(&mut self, v: Value, a: Value, off: i32) {
        self.b.ins().store(T, v, a, off);
    }

    fn block(&mut self, b: BlockId) -> ir::Block {
        if let Some(x) = self.blocks[b.idx()] {
            return x;
        }
        let x = self.b.create_block();
        if self.g.block(b).cold {
            self.b.set_cold_block(x);
        }
        self.blocks[b.idx()] = Some(x);
        x
    }

    fn box_bool(&mut self, c: Value) -> Value {
        let w = self.b.ins().uextend(types::I64, c);
        self.b.ins().bor_imm(w, (T_BOOL << TAG_SHIFT) as i64)
    }

    fn is_num(&mut self, v: Value) -> Value {
        self.b.ins().icmp_imm(IntCC::UnsignedLessThan, v, NUM_LIMIT as i64)
    }

    fn not_num(&mut self, v: Value) -> Value {
        self.b.ins().icmp_imm(IntCC::UnsignedGreaterThanOrEqual, v, NUM_LIMIT as i64)
    }

    fn box_num(&mut self, x: Value) -> Value {
        self.b.ins().bitcast(types::I64, MemFlagsData::new(), x)
    }

    fn f(&mut self, v: Value) -> Value {
        if let Some(&x) = self.casts.get(&v) {
            return x;
        }
        let d = self.b.ins().iadd_imm(v, (overture_engine::value::INT_BASE as i64).wrapping_neg());
        let isint = self.b.ins().icmp_imm(IntCC::UnsignedLessThan, d, 1i64 << 32);
        let lo = self.b.ins().ireduce(types::I32, v);
        let xi = self.b.ins().fcvt_from_sint(types::F64, lo);
        let xd = self.b.ins().bitcast(types::F64, MemFlagsData::new(), v);
        self.b.ins().select(isint, xi, xd)
    }

    fn i(&mut self, v: Value) -> Value {
        if let Some(&x) = self.casts.get(&v) {
            return x;
        }
        let x = self.b.ins().bitcast(types::I64, MemFlagsData::new(), v);
        self.casts.insert(v, x);
        self.casts.insert(x, v);
        x
    }

    fn rc_test(&mut self, v: Value) -> Value {
        let t = self.b.ins().ushr_imm(v, TAG_SHIFT as i64);
        let d = self.b.ins().iadd_imm(t, -(T_STR as i64));
        self.b.ins().icmp_imm(IntCC::UnsignedLessThan, d, 3)
    }

    fn retain(&mut self, v: Value) {
        let c = self.rc_test(v);
        let yes = self.b.create_block();
        let cont = self.b.create_block();
        self.b.set_cold_block(yes);
        self.b.ins().brif(c, yes, &[], cont, &[]);
        self.b.switch_to_block(yes);
        let p = self.b.ins().band_imm(v, PTR_MASK as i64);
        heap::retain_ptr(&mut self.b, p);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }

    fn release(&mut self, v: Value) {
        let c = self.rc_test(v);
        let yes = self.b.create_block();
        let last = self.b.create_block();
        let dec = self.b.create_block();
        let cont = self.b.create_block();
        self.b.set_cold_block(yes);
        self.b.set_cold_block(last);
        self.b.ins().brif(c, yes, &[], cont, &[]);
        self.b.switch_to_block(yes);
        let p = self.b.ins().band_imm(v, PTR_MASK as i64);
        heap::release_ptr(&mut self.b, p, last, dec, cont);
        self.b.switch_to_block(last);
        let tmp = self.tmp;
        let a0 = self.addr(tmp, 0);
        self.st(v, a0, 0);
        self.call("ov_f_drop", &[a0]);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }

    fn obj_ptr(&mut self, w: Value) -> Value {
        let vm = self.vm;
        heap::obj_ptr(&mut self.b, vm, w)
    }

    fn tag_is(&mut self, v: Value, tag: u64) -> Value {
        let t = self.b.ins().ushr_imm(v, TAG_SHIFT as i64);
        self.b.ins().icmp_imm(IntCC::Equal, t, tag as i64)
    }

    fn sym_or_acc(&mut self, v: Value) -> Value {
        let t = self.b.ins().ushr_imm(v, TAG_SHIFT as i64);
        let t = self.b.ins().bor_imm(t, (T_SYM ^ T_ACC) as i64);
        self.b.ins().icmp_imm(IntCC::Equal, t, T_ACC as i64)
    }

    fn brto(&mut self, c: Value, no: ir::Block) {
        let yes = self.b.create_block();
        self.b.ins().brif(c, yes, &[], no, &[]);
        self.b.switch_to_block(yes);
    }

    fn guard_shape(&mut self, l: &Layout2, a: Value, cache: Value, slow: ir::Block, named: bool) -> Value {
        let isobj = self.tag_is(a, T_OBJ);
        self.brto(isobj, slow);
        let o = self.obj_ptr(a);
        let raw = self.b.ins().load(types::I64, self.meta, o, l.shape as i32);
        let z = self.b.ins().icmp_imm(IntCC::Equal, raw, 0);
        let one = self.i64c(1);
        let sh = self.b.ins().select(z, one, raw);
        let cs = self.b.ins().load(types::I64, self.meta, cache, PC_SHAPE);
        let eq = self.b.ins().icmp(IntCC::Equal, sh, cs);
        self.brto(eq, slow);
        let fl = self.b.ins().load(types::I8, self.meta, o, if named { l.named } else { l.plain } as i32);
        self.brto(fl, slow);
        o
    }

    fn slot_addr(&mut self, l: &Layout2, holder: Value, cache: Value) -> Value {
        let vp = self.b.ins().load(types::I64, self.meta, holder, l.vals_ptr as i32);
        let ix = self.b.ins().load(types::I32, self.meta, cache, PC_IDX);
        let ix = self.b.ins().uextend(types::I64, ix);
        let off = self.b.ins().imul_imm(ix, l.prop_size as i64);
        self.b.ins().iadd(vp, off)
    }

    fn snap(&self, site: u64) -> Option<crate::IcSnap> {
        if site == 0 {
            return None;
        }
        Some(self.fb.prop(site as usize)).filter(|c| c.shape != 0)
    }

    fn inline_getglobal(&mut self, n: NodeId, idx: u32, site: u64) -> Value {
        use overture_engine::fast::{GC_EPOCH, GC_GEN, GC_REALM, GC_SLOT, VM_EPOCH, VM_GLOBAL, VM_REALM};
        let l = self.layout.unwrap();
        let join = self.b.create_block();
        self.b.append_block_param(join, types::I64);
        let slow = self.b.create_block();
        self.b.set_cold_block(slow);
        let cache = self.i64c(site as i64);
        let m = self.meta;
        let vm = self.vm;
        let slot = self.b.ins().load(types::I64, m, cache, GC_SLOT);
        let nz = self.b.ins().icmp_imm(IntCC::NotEqual, slot, 0);
        let g = self.b.ins().load(types::I64, m, vm, VM_GLOBAL);
        let g = self.obj_ptr(g);
        let gg = self.b.ins().load(types::I32, m, g, l.gen as i32);
        let cg = self.b.ins().load(types::I32, m, cache, GC_GEN);
        let e1 = self.b.ins().icmp(IntCC::Equal, gg, cg);
        let ep = self.b.ins().load(types::I32, m, vm, VM_EPOCH);
        let cep = self.b.ins().load(types::I32, m, cache, GC_EPOCH);
        let e2 = self.b.ins().icmp(IntCC::Equal, ep, cep);
        let rl = self.b.ins().load(types::I32, m, vm, VM_REALM);
        let crl = self.b.ins().load(types::I32, m, cache, GC_REALM);
        let e3 = self.b.ins().icmp(IntCC::Equal, rl, crl);
        let a1 = self.b.ins().band(e1, e2);
        let a2 = self.b.ins().band(a1, e3);
        let ok = self.b.ins().band(a2, nz);
        self.brto(ok, slow);
        let w = self.b.ins().load(types::I64, self.heap, slot, 0);
        let issym = self.sym_or_acc(w);
        let isempty = self.b.ins().icmp_imm(IntCC::Equal, w, EMPTY_BITS as i64);
        let bad = self.b.ins().bor(issym, isempty);
        let rd = self.b.create_block();
        self.b.ins().brif(bad, slow, &[], rd, &[]);
        self.b.switch_to_block(rd);
        self.retain(w);
        self.b.ins().jump(join, &[w.into()]);
        self.b.switch_to_block(slow);
        let d = self.w(0);
        let e = self.exc_addr();
        let ic = self.i32c(idx as i64);
        let ctx = self.ctx;
        let st = self.call("ov_f_getglobal_cached", &[vm, ctx, ic, d, e, cache]).unwrap();
        self.check(st, n, None);
        let d = self.w(0);
        let r = self.ld(d, 0);
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn inline_length(&mut self, n: NodeId, idx: u32, site: u64, a: Value) -> Value {
        let l = self.layout.unwrap();
        let join = self.b.create_block();
        self.b.append_block_param(join, types::I64);
        let slow = self.b.create_block();
        self.b.set_cold_block(slow);
        let isobj = self.tag_is(a, T_OBJ);
        self.brto(isobj, slow);
        let o = self.obj_ptr(a);
        let af = self.b.ins().load(types::I8, self.meta, o, l.array as i32);
        self.brto(af, slow);
        let ad = self.b.ins().load(types::I64, self.meta, o, l.dict as i32);
        let nd = self.b.ins().icmp_imm(IntCC::Equal, ad, 0);
        self.brto(nd, slow);
        let vp = self.b.ins().load(types::I64, self.meta, o, l.vals_ptr as i32);
        let len = self.b.ins().load(types::I64, self.heap, vp, 0);
        self.b.ins().jump(join, &[len.into()]);
        self.b.switch_to_block(slow);
        let d = self.w(0);
        self.st(a, d, 0);
        let e = self.exc_addr();
        let ic = self.i32c(idx as i64);
        let (vm, ctx) = (self.vm, self.ctx);
        let cache = self.i64c(site as i64);
        let st = self.call("ov_f_getprop_ic", &[vm, ctx, ic, d, e, cache]).unwrap();
        self.check(st, n, Some((0, 1)));
        let d = self.w(0);
        let r = self.ld(d, 0);
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn snap_guard(&mut self, l: &Layout2, a: Value, shape: usize, slow: ir::Block, named: bool) -> Value {
        let isobj = self.tag_is(a, T_OBJ);
        self.brto(isobj, slow);
        let o = self.obj_ptr(a);
        let raw = self.b.ins().load(types::I64, self.meta, o, l.shape as i32);
        let eq = if shape == 1 {
            self.b.ins().icmp_imm(IntCC::UnsignedLessThanOrEqual, raw, 1)
        } else {
            self.b.ins().icmp_imm(IntCC::Equal, raw, shape as i64)
        };
        self.brto(eq, slow);
        let fl = self.b.ins().load(types::I8, self.meta, o, if named { l.named } else { l.plain } as i32);
        self.brto(fl, slow);
        o
    }

    fn snap_slot(&mut self, l: &Layout2, holder: Value, idx: u32) -> Value {
        let vp = self.b.ins().load(types::I64, self.meta, holder, l.vals_ptr as i32);
        self.b.ins().iadd_imm(vp, idx as i64 * l.prop_size as i64)
    }

    fn inline_getprop(&mut self, n: NodeId, idx: u32, site: u64, a: Value) -> Value {
        let l = self.layout.unwrap();
        if self.g.length_idx == Some(idx) {
            return self.inline_length(n, idx, site, a);
        }
        if self.poly_site(site) {
            let arms = self.poly_get_arms(site);
            let join = self.b.create_block();
            self.b.append_block_param(join, types::I64);
            let slow = self.b.create_block();
            self.b.set_cold_block(slow);
            self.poly_read(&l, a, &arms, slow, join, site);
            self.b.switch_to_block(slow);
            self.poly_miss(n);
            let d = self.w(0);
            self.st(a, d, 0);
            let e = self.exc_addr();
            let ic = self.i32c(idx as i64);
            let (vm, ctx) = (self.vm, self.ctx);
            let cache = self.i64c(site as i64);
            let st = self.call("ov_f_getprop_ic", &[vm, ctx, ic, d, e, cache]).unwrap();
            self.check(st, n, Some((0, 1)));
            let d = self.w(0);
            let r = self.ld(d, 0);
            self.b.ins().jump(join, &[r.into()]);
            self.b.switch_to_block(join);
            return self.b.block_params(join)[0];
        }
        if let Some(c) = self.snap(site).filter(|c| c.kind == KIND_OWN_READ || c.kind == KIND_PROTO_READ) {
            let join = self.b.create_block();
            self.b.append_block_param(join, types::I64);
            let slow = self.b.create_block();
            self.b.set_cold_block(slow);
            let o = self.snap_guard(&l, a, c.shape, slow, true);
            let slot = if c.kind == KIND_OWN_READ {
                self.snap_slot(&l, o, c.idx)
            } else {
                let prw = self.b.ins().load(types::I64, self.meta, o, l.proto as i32);
                let same = self.b.ins().icmp_imm(IntCC::Equal, prw, c.holder as i64);
                self.brto(same, slow);
                let pr = self.obj_ptr(prw);
                let hs = self.b.ins().load(types::I64, self.meta, pr, l.shape as i32);
                let seq = self.b.ins().icmp_imm(IntCC::Equal, hs, c.hshape as i64);
                self.brto(seq, slow);
                self.snap_slot(&l, pr, c.idx)
            };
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
            self.b.switch_to_block(slow);
            let d = self.w(0);
            self.st(a, d, 0);
            let e = self.exc_addr();
            let ic = self.i32c(idx as i64);
            let (vm, ctx) = (self.vm, self.ctx);
            let cache = self.i64c(site as i64);
            let st = self.call("ov_f_getprop_ic", &[vm, ctx, ic, d, e, cache]).unwrap();
            self.check(st, n, Some((0, 1)));
            let d = self.w(0);
            let r = self.ld(d, 0);
            self.b.ins().jump(join, &[r.into()]);
            self.b.switch_to_block(join);
            return self.b.block_params(join)[0];
        }
        let join = self.b.create_block();
        self.b.append_block_param(join, types::I64);
        let slow = self.b.create_block();
        self.b.set_cold_block(slow);
        let hit = self.b.create_block();
        self.b.append_block_param(hit, types::I64);
        let cache = self.i64c(site as i64);
        let o = self.guard_shape(&l, a, cache, slow, true);
        let kind = self.b.ins().load(types::I32, self.meta, cache, PC_KIND);
        let own = self.b.ins().icmp_imm(IntCC::Equal, kind, KIND_OWN_READ as i64);
        let ownb = self.b.create_block();
        let notown = self.b.create_block();
        self.b.ins().brif(own, ownb, &[], notown, &[]);
        self.b.switch_to_block(ownb);
        let slot = self.slot_addr(&l, o, cache);
        self.b.ins().jump(hit, &[slot.into()]);
        self.b.switch_to_block(notown);
        let isp = self.b.ins().icmp_imm(IntCC::Equal, kind, KIND_PROTO_READ as i64);
        self.brto(isp, slow);
        let prw = self.b.ins().load(types::I64, self.meta, o, l.proto as i32);
        let ch = self.b.ins().load(types::I64, self.meta, cache, PC_HOLDER);
        let same = self.b.ins().icmp(IntCC::Equal, prw, ch);
        self.brto(same, slow);
        let pr = self.obj_ptr(prw);
        let hs = self.b.ins().load(types::I64, self.meta, pr, l.shape as i32);
        let chs = self.b.ins().load(types::I64, self.meta, cache, PC_HSHAPE);
        let seq = self.b.ins().icmp(IntCC::Equal, hs, chs);
        self.brto(seq, slow);
        let ps = self.slot_addr(&l, pr, cache);
        self.b.ins().jump(hit, &[ps.into()]);
        self.b.switch_to_block(hit);
        let slot = self.b.block_params(hit)[0];
        let w = self.b.ins().load(types::I64, self.heap, slot, 0);
        let issym = self.sym_or_acc(w);
        let isempty = self.b.ins().icmp_imm(IntCC::Equal, w, EMPTY_BITS as i64);
        let bad = self.b.ins().bor(issym, isempty);
        let rd = self.b.create_block();
        self.b.ins().brif(bad, slow, &[], rd, &[]);
        self.b.switch_to_block(rd);
        self.retain(w);
        self.b.ins().jump(join, &[w.into()]);
        self.b.switch_to_block(slow);
        let d = self.w(0);
        self.st(a, d, 0);
        let e = self.exc_addr();
        let ic = self.i32c(idx as i64);
        let (vm, ctx) = (self.vm, self.ctx);
        let st = self.call("ov_f_getprop_ic", &[vm, ctx, ic, d, e, cache]).unwrap();
        self.check(st, n, Some((0, 1)));
        let d = self.w(0);
        let r = self.ld(d, 0);
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn elem_head(&mut self, l: &Layout2, a: Value, k: Value, slow: ir::Block) -> (Value, Value, Value, Value) {
        let isobj = self.tag_is(a, T_OBJ);
        self.brto(isobj, slow);
        let o = self.obj_ptr(a);
        let fl = self.b.ins().load(types::I8, self.meta, o, l.plain as i32);
        self.brto(fl, slow);
        let isn = self.is_num(k);
        self.brto(isn, slow);
        let x = self.f(k);
        let ii = self.b.ins().fcvt_to_sint_sat(types::I64, x);
        let back = self.b.ins().fcvt_from_sint(types::F64, ii);
        let exact = self.b.ins().fcmp(FloatCC::Equal, back, x);
        self.brto(exact, slow);
        let len = self.b.ins().load(types::I64, self.meta, o, l.elems_len as i32);
        let inr = self.b.ins().icmp(IntCC::UnsignedLessThan, ii, len);
        self.brto(inr, slow);
        let ep = self.b.ins().load(types::I64, self.meta, o, l.elems_ptr as i32);
        let kind = self.b.ins().load(types::I8, self.meta, o, l.elems_kind as i32);
        (o, ii, ep, kind)
    }

    fn push_num(&mut self, n: NodeId, e: Edge, xe: Edge) -> Value {
        let l = self.layout.unwrap();
        let a = self.val(e);
        let xw = self.val(xe);
        let x = self.f(xw);
        let checked = matches!(self.g.kind(e.node()), Kind::CheckShape { .. }) && self.optr.contains_key(&e.node());
        let o = if checked {
            self.optr(e)
        } else {
            let t = self.b.ins().ushr_imm(a, TAG_SHIFT as i64);
            let nobj = self.b.ins().icmp_imm(IntCC::NotEqual, t, T_OBJ as i64);
            self.exit_if(nobj, n);
            self.obj_ptr(a)
        };
        let m = self.meta;
        let arr = self.b.ins().load(types::I8, m, o, l.array as i32);
        let noarr = self.b.ins().icmp_imm(IntCC::Equal, arr, 0);
        self.exit_if(noarr, n);
        let ext = self.b.ins().load(types::I8, m, o, l.extensible as i32);
        let noext = self.b.ins().icmp_imm(IntCC::Equal, ext, 0);
        self.exit_if(noext, n);
        let dict = self.b.ins().load(types::I64, m, o, l.dict as i32);
        let isd = self.b.ins().icmp_imm(IntCC::NotEqual, dict, 0);
        self.exit_if(isd, n);
        let vp = self.b.ins().load(types::I64, m, o, l.vals_ptr as i32);
        let lenw = self.b.ins().load(types::I64, self.heap, vp, 0);
        let bad = self.not_num(lenw);
        self.exit_if(bad, n);
        let ro = self.b.ins().load(types::I8, m, o, l.has_ro as i32);
        self.exit_if(ro, n);
        let elen = self.b.ins().load(types::I64, m, o, l.elems_len as i32);
        let lenf = self.b.ins().fcvt_from_sint(types::F64, elen);
        let lf = self.f(lenw);
        let same = self.b.ins().fcmp(FloatCC::Equal, lenf, lf);
        let differ = self.b.ins().icmp_imm(IntCC::Equal, same, 0);
        self.exit_if(differ, n);
        let ek = self.b.ins().load(types::I8, m, o, l.elems_kind as i32);
        let k2 = self.b.ins().icmp_imm(IntCC::Equal, ek, 2);
        self.exit_if(k2, n);
        let join = self.b.create_block();
        self.b.append_block_param(join, types::I64);
        let fast = self.b.create_block();
        let grow = self.b.create_block();
        self.b.set_cold_block(grow);
        let ecap = self.b.ins().load(types::I64, m, o, l.elems_cap as i32);
        let room = self.b.ins().icmp(IntCC::UnsignedLessThan, elen, ecap);
        self.b.ins().brif(room, fast, &[], grow, &[]);
        self.b.switch_to_block(fast);
        let ep = self.b.ins().load(types::I64, m, o, l.elems_ptr as i32);
        let kd = self.b.create_block();
        let kn = self.b.create_block();
        let ki = self.b.create_block();
        let kiok = self.b.create_block();
        let kv = self.b.create_block();
        let cont = self.b.create_block();
        let isdbl = self.b.ins().icmp_imm(IntCC::Equal, ek, 1);
        self.b.ins().brif(isdbl, kd, &[], kn, &[]);
        self.b.switch_to_block(kd);
        let off = self.b.ins().ishl_imm(elen, 3);
        let slot = self.b.ins().iadd(ep, off);
        self.b.ins().store(self.heap, xw, slot, 0);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(kn);
        let isint = self.b.ins().icmp_imm(IntCC::Equal, ek, 3);
        self.b.ins().brif(isint, ki, &[], kv, &[]);
        self.b.switch_to_block(ki);
        let xi = self.b.ins().fcvt_to_sint_sat(types::I32, x);
        let back = self.b.ins().fcvt_from_sint(types::F64, xi);
        let bb = self.box_num(back);
        let exact = self.b.ins().icmp(IntCC::Equal, bb, xw);
        let nm = self.b.ins().icmp_imm(IntCC::NotEqual, xi, i32::MIN as i64);
        let iok = self.b.ins().band(exact, nm);
        self.b.ins().brif(iok, kiok, &[], grow, &[]);
        self.b.switch_to_block(kiok);
        let off = self.b.ins().ishl_imm(elen, 2);
        let slot = self.b.ins().iadd(ep, off);
        self.b.ins().store(self.heap, xi, slot, 0);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(kv);
        let off = self.b.ins().ishl_imm(elen, 3);
        let slot = self.b.ins().iadd(ep, off);
        self.b.ins().store(self.heap, xw, slot, 0);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
        let nl = self.b.ins().iadd_imm(elen, 1);
        self.b.ins().store(m, nl, o, l.elems_len as i32);
        let n1 = self.b.ins().fcvt_from_sint(types::F64, nl);
        self.b.ins().store(self.heap, n1, vp, 0);
        let n1w = self.box_num(n1);
        self.b.ins().jump(join, &[n1w.into()]);
        self.b.switch_to_block(grow);
        let (d0, d1) = (self.w(0), self.w(1));
        self.st(a, d0, 0);
        self.st(xw, d1, 0);
        let vm = self.vm;
        self.call("ov_f_arraypush", &[vm, d0]);
        let o2 = self.obj_ptr(a);
        let vp2 = self.b.ins().load(types::I64, m, o2, l.vals_ptr as i32);
        let n2 = self.b.ins().load(types::I64, self.heap, vp2, 0);
        self.b.ins().jump(join, &[n2.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn hof_elem(&mut self, a: Value, k: Value) -> (Value, Value) {
        let fin = self.b.create_block();
        self.b.append_block_param(fin, types::I8);
        self.b.append_block_param(fin, types::I64);
        let fj = self.b.create_block();
        self.b.append_block_param(fj, types::I64);
        let slow = self.b.create_block();
        self.b.set_cold_block(slow);
        self.elem_fast(a, k, slow, fj);
        self.b.switch_to_block(slow);
        let (d0, d1) = (self.w(0), self.w(1));
        self.st(a, d0, 0);
        self.st(k, d1, 0);
        let vm = self.vm;
        let st = self.call("ov_f_hofelem", &[vm, d0]).unwrap();
        let ok = self.b.ins().icmp_imm(IntCC::Equal, st, 0);
        let r = self.ld(d0, 0);
        self.b.ins().jump(fin, &[ok.into(), r.into()]);
        self.b.switch_to_block(fj);
        let w = self.b.block_params(fj)[0];
        let one = self.b.ins().iconst(types::I8, 1);
        self.b.ins().jump(fin, &[one.into(), w.into()]);
        self.b.switch_to_block(fin);
        let p = self.b.block_params(fin);
        (p[0], p[1])
    }

    fn inline_getelem(&mut self, n: NodeId, a: Value, k: Value) -> Value {
        let join = self.b.create_block();
        self.b.append_block_param(join, types::I64);
        let slow = self.b.create_block();
        self.b.set_cold_block(slow);
        self.elem_fast(a, k, slow, join);
        self.b.switch_to_block(slow);
        let (d0, d1) = (self.w(0), self.w(1));
        self.st(a, d0, 0);
        self.st(k, d1, 0);
        let e = self.exc_addr();
        let vm = self.vm;
        let st = self.call("ov_f_getelem_ic", &[vm, d0, e]).unwrap();
        self.check(st, n, Some((0, 2)));
        let d = self.w(0);
        let r = self.ld(d, 0);
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn elem_fast(&mut self, a: Value, k: Value, slow: ir::Block, join: ir::Block) {
        let l = self.layout.unwrap();
        let (_, ii, ep, kind) = self.elem_head(&l, a, k, slow);
        let valb = self.b.create_block();
        let notval = self.b.create_block();
        self.b.ins().brif(kind, notval, &[], valb, &[]);
        self.b.switch_to_block(valb);
        let off = self.b.ins().ishl_imm(ii, 3);
        let el = self.b.ins().iadd(ep, off);
        let w = self.b.ins().load(types::I64, self.heap, el, 0);
        let isobj = self.tag_is(w, T_OBJ);
        let rd = self.b.create_block();
        let chk = self.b.create_block();
        self.b.ins().brif(isobj, join, &[w.into()], chk, &[]);
        self.b.switch_to_block(chk);
        let issym = self.sym_or_acc(w);
        let isempty = self.b.ins().icmp_imm(IntCC::Equal, w, EMPTY_BITS as i64);
        let bad = self.b.ins().bor(issym, isempty);
        self.b.ins().brif(bad, slow, &[], rd, &[]);
        self.b.switch_to_block(rd);
        self.retain(w);
        self.b.ins().jump(join, &[w.into()]);
        self.b.switch_to_block(notval);
        let isd = self.b.ins().icmp_imm(IntCC::Equal, kind, 1);
        let kd = self.b.create_block();
        let kn = self.b.create_block();
        self.b.ins().brif(isd, kd, &[], kn, &[]);
        self.b.switch_to_block(kd);
        let off = self.b.ins().ishl_imm(ii, 3);
        let el = self.b.ins().iadd(ep, off);
        let w = self.b.ins().load(types::I64, self.heap, el, 0);
        let hole = self.b.ins().icmp_imm(IntCC::Equal, w, HOLE_BITS as i64);
        self.b.ins().brif(hole, slow, &[], join, &[w.into()]);
        self.b.switch_to_block(kn);
        let isi = self.b.ins().icmp_imm(IntCC::Equal, kind, 3);
        self.brto(isi, slow);
        let off = self.b.ins().ishl_imm(ii, 2);
        let el = self.b.ins().iadd(ep, off);
        let xi = self.b.ins().load(types::I32, self.heap, el, 0);
        let hole = self.b.ins().icmp_imm(IntCC::Equal, xi, HOLE_INT as i64);
        let rdi = self.b.create_block();
        self.b.ins().brif(hole, slow, &[], rdi, &[]);
        self.b.switch_to_block(rdi);
        let xf = self.b.ins().fcvt_from_sint(types::F64, xi);
        let xw = self.i(xf);
        self.b.ins().jump(join, &[xw.into()]);
    }

    fn inline_setelem(&mut self, n: NodeId, a: Value, k: Value, v: Value, vty: SpecType) -> Value {
        let l = self.layout.unwrap();
        let join = self.b.create_block();
        self.b.append_block_param(join, types::I64);
        let slow = self.b.create_block();
        self.b.set_cold_block(slow);
        let (o, ii, ep, kind) = self.elem_head(&l, a, k, slow);
        let off = self.b.ins().ishl_imm(ii, 3);
        let el = self.b.ins().iadd(ep, off);
        let valb = self.b.create_block();
        let notval = self.b.create_block();
        self.b.ins().brif(kind, notval, &[], valb, &[]);
        self.b.switch_to_block(valb);
        let old = self.b.ins().load(types::I64, self.heap, el, 0);
        let isempty = self.b.ins().icmp_imm(IntCC::Equal, old, EMPTY_BITS as i64);
        let wr = self.b.create_block();
        self.b.ins().brif(isempty, slow, &[], wr, &[]);
        self.b.switch_to_block(wr);
        self.release(old);
        let plain = SpecType(SpecType::NUMBER.0 | SpecType::BOOL.0 | SpecType::OTHER.0);
        if !(vty.within(plain) && !vty.is_none()) {
            let f = self.b.ins().load(types::I8, self.meta, o, -12);
            let t = self.b.ins().band_imm(f, (F_OLD | F_REMEMBERED) as i64);
            let bar = self.b.create_block();
            let done = self.b.create_block();
            self.b.set_cold_block(bar);
            self.b.ins().brif(t, bar, &[], done, &[]);
            self.b.switch_to_block(bar);
            self.call("ov_f_barrier", &[o]);
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(done);
            let i32v = self.b.ins().ireduce(types::I32, ii);
            let lo = self.b.ins().load(types::I32, self.meta, o, l.elems_lo as i32);
            let m = self.b.ins().umin(lo, i32v);
            self.b.ins().store(self.meta, m, o, l.elems_lo as i32);
        }
        self.b.ins().store(self.heap, v, el, 0);
        self.retain(v);
        self.b.ins().jump(join, &[v.into()]);
        self.b.switch_to_block(notval);
        let isd = self.b.ins().icmp_imm(IntCC::Equal, kind, 1);
        self.brto(isd, slow);
        let isn = self.is_num(v);
        self.brto(isn, slow);
        let old = self.b.ins().load(types::I64, self.heap, el, 0);
        let hole = self.b.ins().icmp_imm(IntCC::Equal, old, HOLE_BITS as i64);
        let wd = self.b.create_block();
        self.b.ins().brif(hole, slow, &[], wd, &[]);
        self.b.switch_to_block(wd);
        let vh = self.b.ins().icmp_imm(IntCC::Equal, v, HOLE_BITS as i64);
        self.brto_not(vh, slow);
        self.b.ins().store(self.heap, v, el, 0);
        self.b.ins().jump(join, &[v.into()]);
        self.b.switch_to_block(slow);
        let (d0, d1, d2) = (self.w(0), self.w(1), self.w(2));
        self.st(a, d0, 0);
        self.st(k, d1, 0);
        self.st(v, d2, 0);
        let e = self.exc_addr();
        let (vm, ctx) = (self.vm, self.ctx);
        let st = self.call("ov_f_setelem_ic", &[vm, ctx, d0, e]).unwrap();
        self.check(st, n, Some((0, 3)));
        let d = self.w(0);
        let r = self.ld(d, 0);
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn intr_known(&self, argc: u32, site: u64) -> Option<i64> {
        intr_known(&self.fb, argc, site)
    }

    fn load_global(&mut self, n: NodeId, site: u64) -> Value {
        use overture_engine::fast::{GC_EPOCH, GC_GEN, GC_REALM, GC_SLOT, VM_EPOCH, VM_GLOBAL, VM_REALM};
        let l = self.layout.unwrap();
        let cache = self.i64c(site as i64);
        let m = self.meta;
        let vm = self.vm;
        let slot = self.b.ins().load(types::I64, m, cache, GC_SLOT);
        let nz = self.b.ins().icmp_imm(IntCC::NotEqual, slot, 0);
        let g = self.b.ins().load(types::I64, m, vm, VM_GLOBAL);
        let g = self.obj_ptr(g);
        let gg = self.b.ins().load(types::I32, m, g, l.gen as i32);
        let cg = self.b.ins().load(types::I32, m, cache, GC_GEN);
        let e1 = self.b.ins().icmp(IntCC::Equal, gg, cg);
        let ep = self.b.ins().load(types::I32, m, vm, VM_EPOCH);
        let cep = self.b.ins().load(types::I32, m, cache, GC_EPOCH);
        let e2 = self.b.ins().icmp(IntCC::Equal, ep, cep);
        let rl = self.b.ins().load(types::I32, m, vm, VM_REALM);
        let crl = self.b.ins().load(types::I32, m, cache, GC_REALM);
        let e3 = self.b.ins().icmp(IntCC::Equal, rl, crl);
        let a1 = self.b.ins().band(e1, e2);
        let a2 = self.b.ins().band(a1, e3);
        let ok = self.b.ins().band(a2, nz);
        let bad = self.b.ins().icmp_imm(IntCC::Equal, ok, 0);
        self.exit_if(bad, n);
        let w = self.b.ins().load(types::I64, self.heap, slot, 0);
        let issym = self.sym_or_acc(w);
        let isempty = self.b.ins().icmp_imm(IntCC::Equal, w, EMPTY_BITS as i64);
        let bad = self.b.ins().bor(issym, isempty);
        self.exit_if(bad, n);
        self.retain(w);
        w
    }

    fn intr_calc(&mut self, id: i64, x: Value, y: Option<Value>) -> Value {
        match id {
            1 => self.b.ins().sqrt(x),
            2 => self.b.ins().floor(x),
            3 => self.b.ins().ceil(x),
            4 => self.b.ins().trunc(x),
            5 => self.b.ins().fabs(x),
            6 => self.b.ins().fmin(x, y.unwrap()),
            7 => self.b.ins().fmax(x, y.unwrap()),
            _ => {
                let code = match id {
                    8 => 20,
                    9 => 21,
                    10 => 22,
                    11 => 23,
                    12 => 24,
                    13 => 25,
                    14 => 26,
                    15 => 27,
                    16 => 28,
                    17 => 29,
                    other => other,
                };
                let op = self.i32c(code);
                let yv = match y {
                    Some(v) => v,
                    None => self.b.ins().f64const(0.0),
                };
                self.call("ov_f_numop", &[op, x, yv]).unwrap()
            }
        }
    }

    fn intr_call(&mut self, n: NodeId, kids: &[Edge], argc: u32, site: u64, id: i64) -> Value {
        let join = self.b.create_block();
        self.b.append_block_param(join, types::I64);
        let slow = self.b.create_block();
        self.b.set_cold_block(slow);
        let cache = self.i64c(site as i64);
        let f = self.val(kids[0]);
        let isobj = self.tag_is(f, T_OBJ);
        self.brto(isobj, slow);
        let nobj = self.b.ins().load(types::I64, T, cache, overture_engine::fast::CC_NOBJ);
        let same = self.b.ins().icmp(IntCC::Equal, f, nobj);
        self.brto(same, slow);
        let intr = self.b.ins().load(types::I32, T, cache, overture_engine::fast::CC_INTR);
        let is = self.b.ins().icmp_imm(IntCC::Equal, intr, id);
        self.brto(is, slow);
        let mut xs = Vec::new();
        for k in 0..argc as usize {
            let v = self.val(kids[2 + k]);
            let isn = self.is_num(v);
            self.brto(isn, slow);
            xs.push(self.f(v));
        }
        let r = self.intr_calc(id, xs[0], xs.get(1).copied());
        let rb = self.i(r);
        let rb = self.canon(rb);
        let this = self.val(kids[1]);
        self.release(this);
        self.b.ins().jump(join, &[rb.into()]);
        self.b.switch_to_block(slow);
        self.put(kids, 0);
        let d = self.w(0);
        let e = self.exc_addr();
        let ac = self.i32c(argc as i64);
        let vm = self.vm;
        let st = self.call("ov_f_call_cached", &[vm, ac, d, e, cache]).unwrap();
        self.check(st, n, Some((0, kids.len())));
        let d = self.w(0);
        let r = self.ld(d, 0);
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn direct_call(&mut self, kids: &[Edge], argc: u32, site: u64) -> Value {
        use overture_engine::fast::{CC_CODE, CC_ENV, CC_FF, CC_OBJ, CC_REALM, VM_DEPTH, VM_MAX_DEPTH, VM_REALM};
        let vm = self.vm;
        let join = self.b.create_block();
        self.b.append_block_param(join, types::I32);
        let slow = self.b.create_block();
        self.b.set_cold_block(slow);
        let cache = self.i64c(site as i64);
        let f = self.val(kids[0]);
        let isobj = self.tag_is(f, T_OBJ);
        self.brto(isobj, slow);
        let cobj = self.b.ins().load(types::I64, T, cache, CC_OBJ);
        let same = self.b.ins().icmp(IntCC::Equal, f, cobj);
        self.brto(same, slow);
        let realm = self.b.ins().load(types::I32, T, vm, VM_REALM);
        let crealm = self.b.ins().load(types::I32, T, cache, CC_REALM);
        let sr = self.b.ins().icmp(IntCC::Equal, realm, crealm);
        let depth = self.b.ins().load(types::I64, T, vm, VM_DEPTH);
        let max = self.b.ins().load(types::I64, T, vm, VM_MAX_DEPTH);
        let room = self.b.ins().icmp(IntCC::UnsignedLessThan, depth, max);
        let ok = self.b.ins().band(sr, room);
        self.brto(ok, slow);
        let d1 = self.b.ins().iadd_imm(depth, 1);
        self.b.ins().store(T, d1, vm, VM_DEPTH);
        let cs = match self.cx {
            Some(s) => s,
            None => {
                let s = slot(&mut self.b, 6);
                self.cx = Some(s);
                s
            }
        };
        let cx = self.addr(cs, 0);
        self.st(f, cx, 40);
        let code = self.b.ins().load(types::I64, T, cache, CC_CODE);
        self.st(code, cx, 0);
        let env = self.b.ins().load(types::I64, T, cache, CC_ENV);
        self.st(env, cx, 8);
        let this = self.w(1);
        self.st(this, cx, 16);
        let keep = self.b.ins().iadd_imm(cx, 40);
        self.st(keep, cx, 24);
        let zero = self.i64c(0);
        self.st(zero, cx, 32);
        let ff = self.b.ins().load(types::I64, T, cache, CC_FF);
        let args = self.w(2);
        let ac = self.i32c(argc as i64);
        let out = self.w(0);
        let sig = self.b.import_signature(crate::emit::fast_sig(self.b.func.signature.call_conv));
        let c = self.b.ins().call_indirect(sig, ff, &[vm, cx, args, ac, out]);
        let st = self.b.inst_results(c)[0];
        self.b.ins().store(T, depth, vm, VM_DEPTH);
        let good = self.b.create_block();
        let bad = self.b.create_block();
        self.b.set_cold_block(bad);
        self.b.ins().brif(st, bad, &[], good, &[]);
        self.b.switch_to_block(bad);
        let out = self.w(0);
        let r = self.ld(out, 0);
        let e = self.exc_addr();
        self.st(r, e, 0);
        self.st(f, out, 0);
        let one = self.i32c(1);
        self.b.ins().jump(join, &[one.into()]);
        self.b.switch_to_block(good);
        for k in kids {
            if self.g.may_rc(k.node()) {
                let v = self.val(*k);
                self.release(v);
            }
        }
        let z = self.i32c(0);
        self.b.ins().jump(join, &[z.into()]);
        self.b.switch_to_block(slow);
        let d = self.w(0);
        let e = self.exc_addr();
        let ac = self.i32c(argc as i64);
        let st = self.call("ov_f_call_cached", &[vm, ac, d, e, cache]).unwrap();
        self.b.ins().jump(join, &[st.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn canon(&mut self, w: Value) -> Value {
        let big = self.b.ins().icmp_imm(IntCC::UnsignedGreaterThanOrEqual, w, overture_engine::value::INT_BASE as i64);
        let c = self.i64c(overture_engine::value::CANON_NAN as i64);
        self.b.ins().select(big, c, w)
    }

    fn brto_not(&mut self, c: Value, no: ir::Block) {
        let yes = self.b.create_block();
        self.b.ins().brif(c, no, &[], yes, &[]);
        self.b.switch_to_block(yes);
    }

    fn inline_setprop(&mut self, n: NodeId, idx: u32, site: u64, a: Value, v: Value, vty: SpecType) -> Value {
        let l = self.layout.unwrap();
        let join = self.b.create_block();
        self.b.append_block_param(join, types::I64);
        let slow = self.b.create_block();
        self.b.set_cold_block(slow);
        let cache = self.i64c(site as i64);
        let poly = self.poly_site(site);
        let arms = if poly { self.poly_set_arms(site) } else { Vec::new() };
        let mono = self.snap(site).filter(|c| c.kind == KIND_OWN_WRITE);
        let (o, slot) = match mono {
            _ if poly => self.poly_set_slot(&l, a, &arms, slow, site),
            Some(c) => {
                let o = self.snap_guard(&l, a, c.shape, slow, false);
                (o, self.snap_slot(&l, o, c.idx))
            }
            None => {
                let o = self.guard_shape(&l, a, cache, slow, false);
                let kind = self.b.ins().load(types::I32, self.meta, cache, PC_KIND);
                let own = self.b.ins().icmp_imm(IntCC::Equal, kind, KIND_OWN_WRITE as i64);
                self.brto(own, slow);
                (o, self.slot_addr(&l, o, cache))
            }
        };
        let old = self.b.ins().load(types::I64, self.heap, slot, 0);
        if !poly {
            let isacc = self.tag_is(old, T_ACC);
            let data = self.b.create_block();
            self.b.ins().brif(isacc, slow, &[], data, &[]);
            self.b.switch_to_block(data);
        }
        self.release(old);
        let plain = SpecType(SpecType::NUMBER.0 | SpecType::BOOL.0 | SpecType::OTHER.0);
        if !(vty.within(plain) && !vty.is_none()) {
            let f = self.b.ins().load(types::I8, self.meta, o, -12);
            let t = self.b.ins().band_imm(f, (F_OLD | F_REMEMBERED) as i64);
            let bar = self.b.create_block();
            let done = self.b.create_block();
            self.b.set_cold_block(bar);
            self.b.ins().brif(t, bar, &[], done, &[]);
            self.b.switch_to_block(bar);
            self.call("ov_f_barrier", &[o]);
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(done);
        }
        self.b.ins().store(self.heap, v, slot, 0);
        self.retain(v);
        self.b.ins().jump(join, &[v.into()]);
        self.b.switch_to_block(slow);
        if poly {
            self.poly_miss(n);
        }
        let (d0, d1) = (self.w(0), self.w(1));
        self.st(a, d0, 0);
        self.st(v, d1, 0);
        let e = self.exc_addr();
        let ic = self.i32c(idx as i64);
        let (vm, ctx) = (self.vm, self.ctx);
        let st = self.call("ov_f_setprop_ic", &[vm, ctx, ic, d0, e, cache]).unwrap();
        self.check(st, n, Some((0, 2)));
        let d = self.w(0);
        let r = self.ld(d, 0);
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn gen_cleanup(&mut self) {
        let Some(g) = self.gen else { return };
        let a = self.addr(g, 0);
        let live = self.b.ins().load(types::I8, T, a, 0);
        let drop = self.b.create_block();
        let cont = self.b.create_block();
        self.b.ins().brif(live, drop, &[], cont, &[]);
        self.b.switch_to_block(drop);
        self.call("ov_f_gen_drop", &[a]);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }

    fn adjust(&mut self, slots: &[NodeId], held: &[NodeId]) {
        let mut counts: HashMap<NodeId, i32> = HashMap::new();
        for &n in slots {
            *counts.entry(n).or_default() += 1;
        }
        for &h in held {
            counts.entry(h).or_default();
        }
        let mut keys: Vec<NodeId> = counts.keys().copied().collect();
        keys.sort();
        for x in keys {
            if !self.g.may_rc(x) {
                continue;
            }
            let d = counts[&x] - held.contains(&x) as i32;
            let v = self.vals[x.idx()].expect("exit value");
            for _ in 0..d.max(0) {
                self.retain(v);
            }
            if d < 0 {
                self.release(v);
            }
        }
    }

    fn exit(&mut self, f: FsId, held: &[NodeId]) {
        let s = self.g.states[f.0 as usize].clone();
        let exc_node = self.g.exc;
        let slots: Vec<NodeId> = s.slots.iter().map(|e| e.node()).filter(|n| *n != exc_node).collect();
        if self.trace_exits {
            let mut sig = ir::Signature::new(self.b.func.signature.call_conv);
            sig.params.push(ir::AbiParam::new(types::I32));
            let sr = self.b.import_signature(sig);
            let fp = self.i64c(note_exit as *const () as i64);
            let pcv = self.i32c(s.pc as i64);
            self.b.ins().call_indirect(sr, fp, &[pcv]);
        }
        self.adjust(&slots, held);
        let fr = self.frame;
        let fa = self.addr(fr, 0);
        let xs = self.xfer;
        let xa = self.addr(xs, 0);
        let nl = s.nlocals as usize;
        for (k, e) in s.slots.iter().enumerate() {
            let v = if e.node() == exc_node {
                let es = self.exc;
                let a = self.addr(es, 0);
                self.ld(a, 0)
            } else {
                self.val(*e)
            };
            if k < nl {
                if let Some(m) = self.lay.mem_of[k] {
                    self.st(v, fa, (m * 8) as i32);
                } else if let Some(x) = self.lay.xfer_of[k] {
                    let sa = self.b.ins().iadd_imm(xa, (x * 8) as i64);
                    let xv = self.f(v);
                    heap::box_f64(&mut self.b, sa, xv);
                }
            } else {
                let off = ((self.lay.nmem + k - nl) * 8) as i32;
                self.st(v, fa, off);
            }
        }
        self.gen_cleanup();
        let pc = self.i32c(s.pc as i64);
        let (vm, ctx0, args, argc, out) = (self.vm, self.ctx0, self.args, self.argc, self.out);
        let cell = self.i64c(self.landing as i64);
        let la = self.b.ins().load(types::I64, T, cell, 0);
        let lazy = self.b.create_block();
        let go = self.b.create_block();
        self.b.append_block_param(go, types::I64);
        self.b.set_cold_block(lazy);
        self.b.ins().brif(la, go, &[ir::BlockArg::Value(la)], lazy, &[]);
        self.b.switch_to_block(lazy);
        let mut lsig = ir::Signature::new(self.b.func.signature.call_conv);
        lsig.params.push(ir::AbiParam::new(types::I64));
        lsig.returns.push(ir::AbiParam::new(types::I64));
        let lsr = self.b.import_signature(lsig);
        let lfp = self.i64c(crate::ssa::land::ov_ssa_land as *const () as i64);
        let lc = self.b.ins().call_indirect(lsr, lfp, &[cell]);
        let lr = self.b.inst_results(lc)[0];
        self.b.ins().jump(go, &[ir::BlockArg::Value(lr)]);
        self.b.switch_to_block(go);
        let target = self.b.block_params(go)[0];
        let sr = self.b.import_signature(crate::emit::landing_sig(self.b.func.signature.call_conv));
        let c = self.b.ins().call_indirect(sr, target, &[vm, ctx0, args, argc, out, fa, xa, pc]);
        let r = self.b.inst_results(c)[0];
        self.b.ins().return_(&[r]);
    }

    fn unwind(&mut self, held: &[NodeId]) {
        for &h in held {
            if self.g.may_rc(h) {
                let v = self.vals[h.idx()].expect("held value");
                self.release(v);
            }
        }
        self.gen_cleanup();
        let es = self.exc;
        let a = self.addr(es, 0);
        let e = self.ld(a, 0);
        let out = self.out;
        self.st(e, out, 0);
        let one = self.i32c(1);
        self.b.ins().return_(&[one]);
    }

    fn fail_path(&mut self, n: NodeId, cleanup: Option<(usize, usize)>) {
        let node = self.g.node(n);
        let (cfs, held) = (node.cfs, node.fail.clone());
        if let Some((s, k)) = cleanup {
            if k > 0 {
                let a = self.w(s);
                let kc = self.i32c(k as i64);
                self.call("ov_f_cleanup", &[a, kc]);
            }
        }
        match cfs {
            Some(f) => self.exit(f, &held),
            None => self.unwind(&held),
        }
    }

    fn check(&mut self, st: Value, n: NodeId, cleanup: Option<(usize, usize)>) {
        let bad = self.b.create_block();
        let cont = self.b.create_block();
        self.b.set_cold_block(bad);
        self.b.ins().brif(st, bad, &[], cont, &[]);
        self.b.switch_to_block(bad);
        self.fail_path(n, cleanup);
        self.b.switch_to_block(cont);
    }

    fn exit_if(&mut self, cond: Value, n: NodeId) {
        let cont = self.b.create_block();
        if let Some(&bad) = self.exit_blocks.get(&n) {
            self.b.ins().brif(cond, bad, &[], cont, &[]);
            self.b.switch_to_block(cont);
            return;
        }
        let node = self.g.node(n);
        let f = node.fs.expect("exit state");
        let held = node.fail.clone();
        let bad = self.b.create_block();
        self.exit_blocks.insert(n, bad);
        self.b.set_cold_block(bad);
        self.b.ins().brif(cond, bad, &[], cont, &[]);
        self.b.switch_to_block(bad);
        if node.kind != Kind::ForcePoint {
            let kind = exit_kind_of(&node.kind);
            self.note_exit(node.pc, kind);
        }
        self.exit(f, &held);
        self.b.switch_to_block(cont);
    }

    fn note_exit(&mut self, pc: u32, kind: crate::ssa::exit_profile::ExitKind) {
        if self.ocb == 0 {
            return;
        }
        let ix = self.exit_sites.len();
        self.exit_sites.push((pc, kind));
        let mut sig = ir::Signature::new(self.b.func.signature.call_conv);
        sig.params.push(ir::AbiParam::new(types::I64));
        sig.params.push(ir::AbiParam::new(types::I32));
        let sr = self.b.import_signature(sig);
        let fp = self.i64c(crate::ssa::reopt::ov_ssa_exit as *const () as i64);
        let o = self.i64c(self.ocb as i64);
        let iv = self.i32c(ix as i64);
        self.b.ins().call_indirect(sr, fp, &[o, iv]);
    }

    fn optr(&mut self, e: Edge) -> Value {
        if let Some(&(o, _)) = self.optr.get(&e.node()) {
            return o;
        }
        let a = self.val(e);
        let o = self.obj_ptr(a);
        self.optr.insert(e.node(), (o, None));
        o
    }

    fn vals_ptr(&mut self, e: Edge) -> Value {
        let o = self.optr(e);
        if let Some(&(_, Some(vp))) = self.optr.get(&e.node()) {
            return vp;
        }
        let l = self.layout.unwrap();
        let vp = self.b.ins().load(types::I64, self.meta, o, l.vals_ptr as i32);
        self.optr.insert(e.node(), (o, Some(vp)));
        vp
    }

    fn check_shape(&mut self, n: NodeId, a: Value, shape: u64, named: bool, known: bool) {
        let l = self.layout.unwrap();
        if !known {
            let t = self.b.ins().ushr_imm(a, TAG_SHIFT as i64);
            let nobj = self.b.ins().icmp_imm(IntCC::NotEqual, t, T_OBJ as i64);
            self.exit_if(nobj, n);
        }
        let o = self.obj_ptr(a);
        let raw = self.b.ins().load(types::I64, self.meta, o, l.shape as i32);
        let bad = if shape == 1 {
            self.b.ins().icmp_imm(IntCC::UnsignedGreaterThan, raw, 1)
        } else {
            self.b.ins().icmp_imm(IntCC::NotEqual, raw, shape as i64)
        };
        self.exit_if(bad, n);
        let fl = self.b.ins().load(types::I8, self.meta, o, if named { l.named } else { l.plain } as i32);
        let off = self.b.ins().icmp_imm(IntCC::Equal, fl, 0);
        self.exit_if(off, n);
        self.optr.insert(n, (o, None));
    }

    fn get_by_offset(&mut self, n: NodeId, e: Edge, idx: u32, holder: u64, hshape: u64, num: bool) -> Value {
        let l = self.layout.unwrap();
        let vp = if holder == 0 {
            self.vals_ptr(e)
        } else {
            let o = self.optr(e);
            let prw = self.b.ins().load(types::I64, self.meta, o, l.proto as i32);
            let ne = self.b.ins().icmp_imm(IntCC::NotEqual, prw, holder as i64);
            self.exit_if(ne, n);
            let pr = self.obj_ptr(prw);
            let hs = self.b.ins().load(types::I64, self.meta, pr, l.shape as i32);
            let bad = self.b.ins().icmp_imm(IntCC::NotEqual, hs, hshape as i64);
            self.exit_if(bad, n);
            self.b.ins().load(types::I64, self.meta, pr, l.vals_ptr as i32)
        };
        let w = self.b.ins().load(types::I64, self.heap, vp, (idx * l.prop_size) as i32);
        if num {
            let big = self.not_num(w);
            self.exit_if(big, n);
            self.numeric.insert(n);
            return w;
        }
        let join = self.b.create_block();
        let other = self.b.create_block();
        let isn = self.is_num(w);
        self.b.ins().brif(isn, join, &[], other, &[]);
        self.b.switch_to_block(other);
        let issym = self.sym_or_acc(w);
        let isempty = self.b.ins().icmp_imm(IntCC::Equal, w, EMPTY_BITS as i64);
        let bad = self.b.ins().bor(issym, isempty);
        self.exit_if(bad, n);
        self.retain(w);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(join);
        w
    }

    fn env_slot(&mut self, cell: Edge, hops: u32, slot: u32) -> (Value, Value) {
        let l = self.layout.unwrap();
        let ep = self.val(cell);
        let mut e = self.b.ins().load(types::I64, T, ep, 0);
        for _ in 0..hops {
            let p = self.obj_ptr(e);
            e = self.b.ins().load(types::I64, self.meta, p, l.env_parent as i32);
        }
        let p = self.obj_ptr(e);
        let vars = self.b.ins().load(types::I64, self.meta, p, l.env_vars_ptr as i32);
        (p, self.b.ins().iadd_imm(vars, slot as i64 * 8))
    }

    fn guard_ok(&mut self, e: Edge, want: u64, site: u64) -> Value {
        use overture_engine::fast::{CC_CODE, CC_OBJ, CC_REALM, VM_REALM};
        let vm = self.vm;
        let a = self.val(e);
        let s = self.i64c(site as i64);
        let cobj = self.b.ins().load(types::I64, T, s, CC_OBJ);
        let same = self.b.ins().icmp(IntCC::Equal, a, cobj);
        let isobj = self.tag_is(a, T_OBJ);
        let realm = self.b.ins().load(types::I32, T, vm, VM_REALM);
        let crealm = self.b.ins().load(types::I32, T, s, CC_REALM);
        let sr = self.b.ins().icmp(IntCC::Equal, realm, crealm);
        let cc = self.b.ins().load(types::I64, T, s, CC_CODE);
        let sf = self.b.ins().icmp_imm(IntCC::Equal, cc, want as i64);
        let c1 = self.b.ins().band(same, isobj);
        let c2 = self.b.ins().band(sr, sf);
        self.b.ins().band(c1, c2)
    }

    fn get_env_var(&mut self, n: NodeId, ae: Edge) -> Value {
        let a = self.val(ae);
        let w = self.b.ins().load(types::I64, self.heap, a, 0);
        let join = self.b.create_block();
        let other = self.b.create_block();
        let isn = self.is_num(w);
        self.b.ins().brif(isn, join, &[], other, &[]);
        self.b.switch_to_block(other);
        let issym = self.sym_or_acc(w);
        let isempty = self.b.ins().icmp_imm(IntCC::Equal, w, EMPTY_BITS as i64);
        let bad = self.b.ins().bor(issym, isempty);
        self.exit_if(bad, n);
        self.retain(w);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(join);
        w
    }

    fn set_env_var(&mut self, n: NodeId, cell: Edge, ae: Edge, v: Value, hops: u32, slot: u32, boxed: bool, old_num: bool) {
        let a = self.val(ae);
        if !old_num {
            let old = self.b.ins().load(types::I64, self.heap, a, 0);
            let isempty = self.b.ins().icmp_imm(IntCC::Equal, old, EMPTY_BITS as i64);
            let acc = self.tag_is(old, T_ACC);
            let bad = self.b.ins().bor(isempty, acc);
            self.exit_if(bad, n);
            self.release(old);
        }
        if boxed {
            let (o, _) = self.env_slot(cell, hops, slot);
            let f = self.b.ins().load(types::I8, self.meta, o, -12);
            let t = self.b.ins().band_imm(f, (F_OLD | F_REMEMBERED) as i64);
            let bar = self.b.create_block();
            let done = self.b.create_block();
            self.b.set_cold_block(bar);
            self.b.ins().brif(t, bar, &[], done, &[]);
            self.b.switch_to_block(bar);
            self.call("ov_f_barrier", &[o]);
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(done);
        }
        self.b.ins().store(self.heap, v, a, 0);
    }

    fn get_length(&mut self, n: NodeId, e: Edge) -> Value {
        let l = self.layout.unwrap();
        let a = self.val(e);
        let join = self.b.create_block();
        self.b.append_block_param(join, types::I64);
        let t = self.b.ins().ushr_imm(a, TAG_SHIFT as i64);
        let objb = self.b.create_block();
        let other = self.b.create_block();
        let isobj = self.b.ins().icmp_imm(IntCC::Equal, t, T_OBJ as i64);
        self.b.ins().brif(isobj, objb, &[], other, &[]);
        self.b.switch_to_block(other);
        let isstr = self.b.ins().icmp_imm(IntCC::NotEqual, t, T_STR as i64);
        self.exit_if(isstr, n);
        let sp = self.b.ins().band_imm(a, PTR_MASK as i64);
        let len = self.b.ins().load(types::I32, T, sp, 8);
        let lf = self.b.ins().fcvt_from_uint(types::F64, len);
        let lw = self.box_num(lf);
        self.b.ins().jump(join, &[lw.into()]);
        self.b.switch_to_block(objb);
        let o = self.obj_ptr(a);
        let af = self.b.ins().load(types::I8, self.meta, o, l.array as i32);
        let na = self.b.ins().icmp_imm(IntCC::Equal, af, 0);
        self.exit_if(na, n);
        let ad = self.b.ins().load(types::I64, self.meta, o, l.dict as i32);
        self.exit_if(ad, n);
        let vp = self.b.ins().load(types::I64, self.meta, o, l.vals_ptr as i32);
        let w = self.b.ins().load(types::I64, self.heap, vp, 0);
        self.b.ins().jump(join, &[w.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn load_elem(&mut self, n: NodeId, oe: Edge, ke: Edge, obj: bool) -> Value {
        let l = self.layout.unwrap();
        let a = self.val(oe);
        let k = self.val(ke);
        let t = self.b.ins().ushr_imm(a, TAG_SHIFT as i64);
        let nobj = self.b.ins().icmp_imm(IntCC::NotEqual, t, T_OBJ as i64);
        self.exit_if(nobj, n);
        let o = self.obj_ptr(a);
        let fl = self.b.ins().load(types::I8, self.meta, o, l.plain as i32);
        let np = self.b.ins().icmp_imm(IntCC::Equal, fl, 0);
        self.exit_if(np, n);
        let ii = match self.int_of(ke) {
            Some(ii) => ii,
            None => {
                let x = self.f(k);
                let ii = self.b.ins().fcvt_to_sint_sat(types::I64, x);
                let back = self.b.ins().fcvt_from_sint(types::F64, ii);
                let inexact = self.b.ins().fcmp(FloatCC::NotEqual, back, x);
                self.exit_if(inexact, n);
                ii
            }
        };
        let len = self.b.ins().load(types::I64, self.meta, o, l.elems_len as i32);
        let oob = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, ii, len);
        self.exit_if(oob, n);
        let ep = self.b.ins().load(types::I64, self.meta, o, l.elems_ptr as i32);
        let kind = self.b.ins().load(types::I8, self.meta, o, l.elems_kind as i32);
        if obj {
            let nv = self.b.ins().icmp_imm(IntCC::NotEqual, kind, 0);
            self.exit_if(nv, n);
            let off = self.b.ins().ishl_imm(ii, 3);
            let el = self.b.ins().iadd(ep, off);
            let w = self.b.ins().load(types::I64, self.heap, el, 0);
            let no = self.b.ins().ushr_imm(w, TAG_SHIFT as i64);
            let no = self.b.ins().icmp_imm(IntCC::NotEqual, no, T_OBJ as i64);
            self.exit_if(no, n);
            return w;
        }
        let join = self.b.create_block();
        self.b.append_block_param(join, types::I64);
        let valb = self.b.create_block();
        let notval = self.b.create_block();
        self.b.ins().brif(kind, notval, &[], valb, &[]);
        self.b.switch_to_block(valb);
        let off = self.b.ins().ishl_imm(ii, 3);
        let el = self.b.ins().iadd(ep, off);
        let w = self.b.ins().load(types::I64, self.heap, el, 0);
        let isn = self.is_num(w);
        let chk = self.b.create_block();
        self.b.ins().brif(isn, join, &[w.into()], chk, &[]);
        self.b.switch_to_block(chk);
        let issym = self.sym_or_acc(w);
        let isempty = self.b.ins().icmp_imm(IntCC::Equal, w, EMPTY_BITS as i64);
        let bad = self.b.ins().bor(issym, isempty);
        self.exit_if(bad, n);
        self.retain(w);
        self.b.ins().jump(join, &[w.into()]);
        self.b.switch_to_block(notval);
        let isd = self.b.ins().icmp_imm(IntCC::Equal, kind, 1);
        let kd = self.b.create_block();
        let kn = self.b.create_block();
        self.b.ins().brif(isd, kd, &[], kn, &[]);
        self.b.switch_to_block(kd);
        let off = self.b.ins().ishl_imm(ii, 3);
        let el = self.b.ins().iadd(ep, off);
        let w = self.b.ins().load(types::I64, self.heap, el, 0);
        let hole = self.b.ins().icmp_imm(IntCC::Equal, w, HOLE_BITS as i64);
        self.exit_if(hole, n);
        self.b.ins().jump(join, &[w.into()]);
        self.b.switch_to_block(kn);
        let nint = self.b.ins().icmp_imm(IntCC::NotEqual, kind, 3);
        self.exit_if(nint, n);
        let off = self.b.ins().ishl_imm(ii, 2);
        let el = self.b.ins().iadd(ep, off);
        let xi = self.b.ins().load(types::I32, self.heap, el, 0);
        let hole = self.b.ins().icmp_imm(IntCC::Equal, xi, HOLE_INT as i64);
        self.exit_if(hole, n);
        let xf = self.b.ins().fcvt_from_sint(types::F64, xi);
        let xw = self.box_num(xf);
        self.b.ins().jump(join, &[xw.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn put_by_offset(&mut self, n: NodeId, e: Edge, v: Value, idx: u32, boxed: bool, old_num: bool) {
        let l = self.layout.unwrap();
        let vp = self.vals_ptr(e);
        let off = (idx * l.prop_size) as i32;
        let old = if old_num {
            None
        } else {
            let old = self.b.ins().load(types::I64, self.heap, vp, off);
            let acc = self.tag_is(old, T_ACC);
            self.exit_if(acc, n);
            Some(old)
        };
        if let Some(old) = old {
            self.release(old);
        }
        if boxed {
            let o = self.optr(e);
            let f = self.b.ins().load(types::I8, self.meta, o, -12);
            let t = self.b.ins().band_imm(f, (F_OLD | F_REMEMBERED) as i64);
            let bar = self.b.create_block();
            let done = self.b.create_block();
            self.b.set_cold_block(bar);
            self.b.ins().brif(t, bar, &[], done, &[]);
            self.b.switch_to_block(bar);
            self.call("ov_f_barrier", &[o]);
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(done);
        }
        self.b.ins().store(self.heap, v, vp, off);
    }

    fn put(&mut self, kids: &[Edge], from: usize) {
        for (i, e) in kids.iter().enumerate() {
            let v = self.val(*e);
            let a = self.w(from + i);
            self.st(v, a, 0);
        }
    }

    fn exc_addr(&mut self) -> Value {
        let es = self.exc;
        self.addr(es, 0)
    }

    fn truthy(&mut self, v: Value) -> Value {
        let join = self.b.create_block();
        self.b.append_block_param(join, types::I8);
        let notbool = self.b.create_block();
        let numb = self.b.create_block();
        let slow = self.b.create_block();
        self.b.set_cold_block(slow);
        let tag = self.b.ins().ushr_imm(v, TAG_SHIFT as i64);
        let isb = self.b.ins().icmp_imm(IntCC::Equal, tag, T_BOOL as i64);
        let lowbit = self.b.ins().band_imm(v, 1);
        let lb = self.b.ins().ireduce(types::I8, lowbit);
        self.b.ins().brif(isb, join, &[lb.into()], notbool, &[]);
        self.b.switch_to_block(notbool);
        let isn = self.is_num(v);
        self.b.ins().brif(isn, numb, &[], slow, &[]);
        self.b.switch_to_block(numb);
        let x = self.f(v);
        let z = self.b.ins().f64const(0.0);
        let t = self.b.ins().fcmp(FloatCC::OrderedNotEqual, x, z);
        self.b.ins().jump(join, &[t.into()]);
        self.b.switch_to_block(slow);
        let tmp = self.tmp;
        let a = self.addr(tmp, 0);
        self.st(v, a, 0);
        let r = self.call("ov_f_truthy_ref", &[a]).unwrap();
        let t = self.b.ins().icmp_imm(IntCC::NotEqual, r, 0);
        self.b.ins().jump(join, &[t.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn to_i32(&mut self, x: Value, slow: ir::Block) -> Value {
        let wi = self.b.ins().fcvt_to_sint_sat(types::I64, x);
        let lo = self.b.ins().icmp_imm(IntCC::Equal, wi, i64::MIN);
        let hi = self.b.ins().icmp_imm(IntCC::Equal, wi, i64::MAX);
        let out = self.b.ins().bor(lo, hi);
        let ok = self.b.create_block();
        self.b.ins().brif(out, slow, &[], ok, &[]);
        self.b.switch_to_block(ok);
        self.b.ins().ireduce(types::I32, wi)
    }

    fn int_op(&mut self, c: u8, x: Value, y: Value) -> Value {
        let join = self.b.create_block();
        self.b.append_block_param(join, types::F64);
        let slow = self.b.create_block();
        self.b.set_cold_block(slow);
        if c == 4 {
            let xi = self.b.ins().fcvt_to_sint_sat(types::I32, x);
            let yi = self.b.ins().fcvt_to_sint_sat(types::I32, y);
            let xb = self.b.ins().fcvt_from_sint(types::F64, xi);
            let yb = self.b.ins().fcvt_from_sint(types::F64, yi);
            let xbw = self.box_num(xb);
            let ybw = self.box_num(yb);
            let xw = self.box_num(x);
            let yw = self.box_num(y);
            let ex = self.b.ins().icmp(IntCC::Equal, xbw, xw);
            let ey = self.b.ins().icmp(IntCC::Equal, ybw, yw);
            let nn = self.b.ins().icmp_imm(IntCC::SignedGreaterThanOrEqual, xi, 0);
            let yp = self.b.ins().icmp_imm(IntCC::SignedGreaterThan, yi, 0);
            let a1 = self.b.ins().band(ex, ey);
            let a2 = self.b.ins().band(nn, yp);
            let ok = self.b.ins().band(a1, a2);
            let fast = self.b.create_block();
            self.b.ins().brif(ok, fast, &[], slow, &[]);
            self.b.switch_to_block(fast);
            let r = self.b.ins().srem(xi, yi);
            let rf = self.b.ins().fcvt_from_sint(types::F64, r);
            self.b.ins().jump(join, &[rf.into()]);
        } else {
            let a = self.to_i32(x, slow);
            let b = self.to_i32(y, slow);
            let r = match c {
                6 => self.b.ins().band(a, b),
                7 => self.b.ins().bor(a, b),
                8 => self.b.ins().bxor(a, b),
                9 => {
                    let s = self.b.ins().band_imm(b, 31);
                    self.b.ins().ishl(a, s)
                }
                10 => {
                    let s = self.b.ins().band_imm(b, 31);
                    self.b.ins().sshr(a, s)
                }
                _ => {
                    let s = self.b.ins().band_imm(b, 31);
                    self.b.ins().ushr(a, s)
                }
            };
            let rf = if c == 11 {
                let u = self.b.ins().uextend(types::I64, r);
                self.b.ins().fcvt_from_sint(types::F64, u)
            } else {
                self.b.ins().fcvt_from_sint(types::F64, r)
            };
            self.b.ins().jump(join, &[rf.into()]);
        }
        self.b.switch_to_block(slow);
        let code = self.i32c(c as i64);
        let r = self.call("ov_f_numop", &[code, x, y]).unwrap();
        self.b.ins().jump(join, &[r.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn fop(&mut self, c: u8, x: Value, y: Value) -> Value {
        match c {
            0 => self.b.ins().fadd(x, y),
            1 => self.b.ins().fsub(x, y),
            2 => self.b.ins().fmul(x, y),
            3 => self.b.ins().fdiv(x, y),
            _ => {
                let code = self.i32c(if c == 5 { 25 } else { c as i64 });
                self.call("ov_f_numop", &[code, x, y]).unwrap()
            }
        }
    }

    fn cond_of(&mut self, e: Edge) -> Value {
        if let Some(v) = self.bools.get(&e.node()) {
            return *v;
        }
        let v = self.val(e);
        let t = self.g.ty(e.node());
        if t.within(SpecType::BOOL) && !t.is_none() {
            let lowbit = self.b.ins().band_imm(v, 1);
            return self.b.ins().ireduce(types::I8, lowbit);
        }
        if t.within(SpecType::NUMBER) && !t.is_none() {
            let x = self.f(v);
            let z = self.b.ins().f64const(0.0);
            return self.b.ins().fcmp(FloatCC::OrderedNotEqual, x, z);
        }
        self.truthy(v)
    }

    fn fcc(c: u8) -> FloatCC {
        match c {
            0 | 2 => FloatCC::Equal,
            1 | 3 => FloatCC::NotEqual,
            4 => FloatCC::LessThan,
            5 => FloatCC::LessThanOrEqual,
            6 => FloatCC::GreaterThan,
            _ => FloatCC::GreaterThanOrEqual,
        }
    }

    fn node(&mut self, n: NodeId) {
        let node = self.g.node(n).clone();
        if !matches!(
            node.kind,
            Kind::CheckShape { .. }
                | Kind::GetByOffset { .. }
                | Kind::PutByOffset { .. }
                | Kind::GetLength
                | Kind::LoadElem
                | Kind::LoadElemObj
                | Kind::CheckCallee(_)
                | Kind::Intrinsic(_)
                | Kind::CheckNum
                | Kind::CheckInt
                | Kind::CheckNotEmpty
                | Kind::NumBinop(_)
                | Kind::NumCmp(_)
                | Kind::Const(_)
                | Kind::Retain
                | Kind::Release
                | Kind::Truthy
                | Kind::Not
                | Kind::IsNullish
                | Kind::IsUndef
                | Kind::ForcePoint
        ) {
            self.optr.clear();
        }
        if self.srcloc {
            self.b.set_srcloc(SourceLoc::new(node.pc));
        }
        let (vm, ctx) = (self.vm, self.ctx);
        let res: Option<Value> = match &node.kind {
            Kind::Const(bits) => Some(self.i64c(*bits as i64)),
            Kind::Arg(i) => {
                let inr = self.b.ins().icmp_imm(IntCC::UnsignedGreaterThan, self.argc, *i as i64);
                let p = self.b.ins().iadd_imm(self.args, (*i as i64) * 8);
                let us = self.undef_ss;
                let u = self.addr(us, 0);
                let a = self.b.ins().select(inr, p, u);
                Some(self.ld(a, 0))
            }
            Kind::OsrLoad(k) => {
                let k = *k as usize;
                let nl = self.lay.mem_of.len();
                let (fr, xf) = (self.osr_frame.unwrap(), self.osr_xfer.unwrap());
                if let Some((mem, num)) = &self.lay.remap {
                    let m = if k < nl { self.lay.mem_of[k] } else { Some(self.lay.nmem + k - nl) };
                    let from_mem = m.and_then(|m| mem.get(&m).copied());
                    let from_num = if k < nl && self.lay.xfer_of[k].is_some() { num.get(&k).copied() } else { None };
                    if let Some(o) = from_mem {
                        Some(self.b.ins().load(types::I64, T, fr, (o * 8) as i32))
                    } else if let Some(x) = from_num {
                        let sa = self.b.ins().iadd_imm(xf, (x * 8) as i64);
                        let f = heap::unbox_f64(&mut self.b, sa);
                        let w = self.box_num(f);
                        Some(self.canon(w))
                    } else {
                        Some(self.i64c(UNDEFINED_BITS as i64))
                    }
                } else if k < nl {
                    if let Some(m) = self.lay.mem_of[k] {
                        Some(self.b.ins().load(types::I64, T, fr, (m * 8) as i32))
                    } else if let Some(x) = self.lay.xfer_of[k] {
                        let sa = self.b.ins().iadd_imm(xf, (x * 8) as i64);
                        let f = heap::unbox_f64(&mut self.b, sa);
                        let w = self.box_num(f);
                        Some(self.canon(w))
                    } else {
                        Some(self.i64c(UNDEFINED_BITS as i64))
                    }
                } else {
                    Some(self.b.ins().load(types::I64, T, fr, ((self.lay.nmem + k - nl) * 8) as i32))
                }
            }
            Kind::Param | Kind::ExcValue => None,
            Kind::Special(k) => {
                let kc = self.i32c(*k as i64);
                let d = self.w(0);
                let e = self.exc_addr();
                let st = self.call("ov_f_special", &[vm, ctx, kc, d, e]).unwrap();
                self.check(st, n, None);
                let d = self.w(0);
                Some(self.ld(d, 0))
            }
            Kind::LoadThis => {
                let d = self.w(0);
                self.call("ov_f_loadthis", &[vm, d]);
                Some(self.ld(d, 0))
            }
            Kind::Str(i) => {
                let d = self.w(0);
                let ic = self.i32c(*i as i64);
                self.call("ov_f_str", &[ctx, ic, d]);
                Some(self.ld(d, 0))
            }
            Kind::Closure(i) => {
                let d = self.w(0);
                let ic = self.i32c(*i as i64);
                self.call("ov_f_closure_plain", &[vm, ctx, ic, d]);
                Some(self.ld(d, 0))
            }
            Kind::NewObject(cap) => {
                let d = self.w(0);
                let ic = self.i32c(*cap as i64);
                self.call("ov_f_newobject", &[vm, d, ic]);
                Some(self.ld(d, 0))
            }
            Kind::NewArray => {
                let d = self.w(0);
                self.call("ov_f_newarray", &[vm, d]);
                Some(self.ld(d, 0))
            }
            Kind::NumBinop(c)
                if *c <= 2 && node.fs.is_some() && self.int_phi(n) =>
            {
                Some(self.int_arith(n, *c, node.kids[0], node.kids[1]))
            }
            Kind::NumBinop(c)
                if (6..=11).contains(c) && self.int_of(node.kids[0]).is_some() && self.int_of(node.kids[1]).is_some() =>
            {
                let a = self.int_of(node.kids[0]).unwrap();
                let b = self.int_of(node.kids[1]).unwrap();
                let a = self.b.ins().ireduce(types::I32, a);
                let b = self.b.ins().ireduce(types::I32, b);
                let r = match c {
                    6 => self.b.ins().band(a, b),
                    7 => self.b.ins().bor(a, b),
                    8 => self.b.ins().bxor(a, b),
                    9 => {
                        let s = self.b.ins().band_imm(b, 31);
                        self.b.ins().ishl(a, s)
                    }
                    10 => {
                        let s = self.b.ins().band_imm(b, 31);
                        self.b.ins().sshr(a, s)
                    }
                    _ => {
                        let s = self.b.ins().band_imm(b, 31);
                        self.b.ins().ushr(a, s)
                    }
                };
                let r = if *c == 11 { self.b.ins().uextend(types::I64, r) } else { self.b.ins().sextend(types::I64, r) };
                Some(self.set_int(n, r))
            }
            Kind::NumBinop(c) => {
                let (x, y) = (self.fv(node.kids[0]), self.fv(node.kids[1]));
                let r = if *c == 4 || (6..=11).contains(c) { self.int_op(*c, x, y) } else { self.fop(*c, x, y) };
                self.floats.insert(n, r);
                Some(self.i(r))
            }
            Kind::CharCodeAt => {
                let s = self.val(node.kids[0]);
                let xw = self.val(node.kids[1]);
                let x = self.f(xw);
                let nstr = self.b.ins().ushr_imm(s, TAG_SHIFT as i64);
                let bad = self.b.ins().icmp_imm(IntCC::NotEqual, nstr, T_STR as i64);
                self.exit_if(bad, n);
                let hp = self.b.ins().band_imm(s, PTR_MASK as i64);
                let meta = self.b.ins().load(types::I32, self.heap, hp, overture_engine::string::META_OFF);
                let rope = self.b.ins().band_imm(meta, overture_engine::string::M_ROPE as i64);
                self.exit_if(rope, n);
                let len32 = self.b.ins().load(types::I32, self.heap, hp, overture_engine::string::LEN_OFF);
                let len = self.b.ins().uextend(types::I64, len32);
                let ptr = self.b.ins().load(types::I64, self.heap, hp, overture_engine::string::DATA_OFF);
                let xi = self.b.ins().fcvt_to_sint_sat(types::I64, x);
                let inside = self.b.ins().icmp(IntCC::UnsignedLessThan, xi, len);
                let fin = self.b.create_block();
                self.b.append_block_param(fin, types::F64);
                let read = self.b.create_block();
                let outside = self.b.create_block();
                self.b.ins().brif(inside, read, &[], outside, &[]);
                self.b.switch_to_block(read);
                let w16 = self.b.create_block();
                let w8 = self.b.create_block();
                let got = self.b.create_block();
                self.b.append_block_param(got, types::I64);
                let wbit = self.b.ins().band_imm(meta, overture_engine::string::M_WIDE as i64);
                self.b.ins().brif(wbit, w16, &[], w8, &[]);
                self.b.switch_to_block(w16);
                let off = self.b.ins().ishl_imm(xi, 1);
                let addr = self.b.ins().iadd(ptr, off);
                let u16v = self.b.ins().uload16(types::I64, self.heap, addr, 0);
                self.b.ins().jump(got, &[u16v.into()]);
                self.b.switch_to_block(w8);
                let addr = self.b.ins().iadd(ptr, xi);
                let u8v = self.b.ins().uload8(types::I64, self.heap, addr, 0);
                self.b.ins().jump(got, &[u8v.into()]);
                self.b.switch_to_block(got);
                let unit = self.b.block_params(got)[0];
                let r = self.b.ins().fcvt_from_uint(types::F64, unit);
                self.b.ins().jump(fin, &[r.into()]);
                self.b.switch_to_block(outside);
                let nan = self.b.ins().f64const(f64::NAN);
                self.b.ins().jump(fin, &[nan.into()]);
                self.b.switch_to_block(fin);
                let r = self.b.block_params(fin)[0];
                let w = self.box_num(r);
                Some(self.canon(w))
            }
            Kind::FromCharCode => {
                let xw = self.val(node.kids[0]);
                let x = self.f(xw);
                let xi = self.b.ins().fcvt_to_sint_sat(types::I64, x);
                let back = self.b.ins().fcvt_from_sint(types::F64, xi);
                let exact = self.b.ins().fcmp(FloatCC::Equal, back, x);
                let small = self.b.ins().icmp_imm(IntCC::UnsignedLessThan, xi, 256);
                let ok = self.b.ins().band(exact, small);
                let bad = self.b.ins().icmp_imm(IntCC::Equal, ok, 0);
                self.exit_if(bad, n);
                let vm = self.vm;
                let table = self.b.ins().load(types::I64, self.meta, vm, overture_engine::fast::VM_SINGLES);
                let off = self.b.ins().ishl_imm(xi, 3);
                let src = self.b.ins().iadd(table, off);
                let w = self.b.ins().load(types::I64, self.meta, src, 0);
                self.retain(w);
                Some(w)
            }
            Kind::Binop(c) => {
                let (a, b) = (self.val(node.kids[0]), self.val(node.kids[1]));
                let join = self.b.create_block();
                self.b.append_block_param(join, types::I64);
                let slow = self.b.create_block();
                if *c <= 3 {
                    let fast = self.b.create_block();
                    let na = self.is_num(a);
                    let nb = self.is_num(b);
                    let both = self.b.ins().band(na, nb);
                    self.b.ins().brif(both, fast, &[], slow, &[]);
                    self.b.switch_to_block(fast);
                    let (x, y) = (self.f(a), self.f(b));
                    let r = self.fop(*c, x, y);
                    let r = self.i(r);
                    self.b.ins().jump(join, &[r.into()]);
                } else {
                    self.b.ins().jump(slow, &[]);
                }
                self.b.switch_to_block(slow);
                self.put(&node.kids, 0);
                let (w0, w1, w2) = (self.w(0), self.w(1), self.w(2));
                let e = self.exc_addr();
                let cc = self.i32c(*c as i64);
                let st = self.call("ov_f_binop", &[vm, cc, w0, w1, w2, e]).unwrap();
                self.check(st, n, Some((0, 2)));
                let w2 = self.w(2);
                let r = self.ld(w2, 0);
                self.b.ins().jump(join, &[r.into()]);
                self.b.switch_to_block(join);
                Some(self.b.block_params(join)[0])
            }
            Kind::NumCmp(c) => {
                let ia = self.int_of(node.kids[0]);
                let ib = self.int_of(node.kids[1]);
                let t = match (ia, ib) {
                    (Some(x), Some(y)) => self.b.ins().icmp(Self::icc(*c), x, y),
                    _ => {
                        let (x, y) = (self.fv(node.kids[0]), self.fv(node.kids[1]));
                        self.b.ins().fcmp(Self::fcc(*c), x, y)
                    }
                };
                self.bools.insert(n, t);
                Some(self.box_bool(t))
            }
            Kind::Cmp(c) => {
                let (a, b) = (self.val(node.kids[0]), self.val(node.kids[1]));
                let join = self.b.create_block();
                self.b.append_block_param(join, types::I8);
                let slow = self.b.create_block();
                let fast = self.b.create_block();
                let na = self.is_num(a);
                let nb = self.is_num(b);
                let both = self.b.ins().band(na, nb);
                self.b.ins().brif(both, fast, &[], slow, &[]);
                self.b.switch_to_block(fast);
                let (x, y) = (self.f(a), self.f(b));
                let t = self.b.ins().fcmp(Self::fcc(*c), x, y);
                self.b.ins().jump(join, &[t.into()]);
                self.b.switch_to_block(slow);
                self.put(&node.kids, 0);
                let (w0, w1) = (self.w(0), self.w(1));
                let e = self.exc_addr();
                let cc = self.i32c(*c as i64);
                let r = self.call("ov_f_cmp", &[vm, cc, w0, w1, e]).unwrap();
                let bad = self.b.ins().icmp_imm(IntCC::Equal, r, 2);
                self.check(bad, n, Some((0, 2)));
                let t = self.b.ins().icmp_imm(IntCC::NotEqual, r, 0);
                self.b.ins().jump(join, &[t.into()]);
                self.b.switch_to_block(join);
                let t = self.b.block_params(join)[0];
                self.bools.insert(n, t);
                Some(self.box_bool(t))
            }
            Kind::Unop(c) => {
                self.put(&node.kids, 0);
                let w0 = self.w(0);
                let e = self.exc_addr();
                let cc = self.i32c(*c as i64);
                let st = self.call("ov_f_unop", &[vm, cc, w0, e]).unwrap();
                self.check(st, n, Some((0, 1)));
                let w0 = self.w(0);
                Some(self.ld(w0, 0))
            }
            Kind::Not => {
                let t = self.cond_of(node.kids[0]);
                let nt = self.b.ins().bxor_imm(t, 1);
                self.bools.insert(n, nt);
                Some(self.box_bool(nt))
            }
            Kind::Truthy => Some(self.cond_of(node.kids[0])),
            Kind::IsNullish => {
                let a = self.val(node.kids[0]);
                let u = self.b.ins().icmp_imm(IntCC::Equal, a, UNDEFINED_BITS as i64);
                let l = self.b.ins().icmp_imm(IntCC::Equal, a, NULL_BITS as i64);
                Some(self.b.ins().bor(u, l))
            }
            Kind::IsUndef => {
                let a = self.val(node.kids[0]);
                Some(self.b.ins().icmp_imm(IntCC::Equal, a, UNDEFINED_BITS as i64))
            }
            Kind::CheckGuard(want, site) => {
                let ok = self.guard_ok(node.kids[0], *want, *site);
                let bad = self.b.ins().icmp_imm(IntCC::Equal, ok, 0);
                self.exit_if(bad, n);
                None
            }
            Kind::GuardCode(want, site) if *site != 0 => Some(self.guard_ok(node.kids[0], *want, *site)),
            Kind::EnvSlot(h, s) => Some(self.env_slot(node.kids[0], *h, *s).1),
            Kind::GuardCode(want, site) => {
                let a = self.val(node.kids[0]);
                let join = self.b.create_block();
                self.b.append_block_param(join, types::I8);
                let slow = self.b.create_block();
                if *site != 0 {
                    self.b.set_cold_block(slow);
                    use overture_engine::fast::{CC_CODE, CC_OBJ, CC_REALM, VM_REALM};
                    let s = self.i64c(*site as i64);
                    let cobj = self.b.ins().load(types::I64, T, s, CC_OBJ);
                    let same = self.b.ins().icmp(IntCC::Equal, a, cobj);
                    let isobj = self.tag_is(a, T_OBJ);
                    let realm = self.b.ins().load(types::I32, T, vm, VM_REALM);
                    let crealm = self.b.ins().load(types::I32, T, s, CC_REALM);
                    let sr = self.b.ins().icmp(IntCC::Equal, realm, crealm);
                    let cc = self.b.ins().load(types::I64, T, s, CC_CODE);
                    let sf = self.b.ins().icmp_imm(IntCC::Equal, cc, *want as i64);
                    let c1 = self.b.ins().band(same, isobj);
                    let c2 = self.b.ins().band(sr, sf);
                    let ok = self.b.ins().band(c1, c2);
                    let one = self.b.ins().iconst(types::I8, 1);
                    self.b.ins().brif(ok, join, &[one.into()], slow, &[]);
                } else {
                    self.b.ins().jump(slow, &[]);
                }
                self.b.switch_to_block(slow);
                let tmp = self.tmp;
                let t = self.addr(tmp, 0);
                self.st(a, t, 0);
                let wv = self.i64c(*want as i64);
                let r = self.call("ov_f_guardcode", &[vm, t, wv]).unwrap();
                let rb = self.b.ins().icmp_imm(IntCC::NotEqual, r, 0);
                self.b.ins().jump(join, &[rb.into()]);
                self.b.switch_to_block(join);
                Some(self.b.block_params(join)[0])
            }
            Kind::GuardProp(idx) => {
                let a = self.val(node.kids[0]);
                let tmp = self.tmp;
                let t = self.addr(tmp, 0);
                self.st(a, t, 0);
                let ic = self.i32c(*idx as i64);
                let r = self.call("ov_f_guardprop", &[vm, ctx, ic, t]).unwrap();
                Some(self.b.ins().icmp_imm(IntCC::NotEqual, r, 0))
            }
            Kind::GetGlobal { idx, site } if self.layout.is_some() && *site != 0 => {
                Some(self.inline_getglobal(n, *idx, *site))
            }
            Kind::GetGlobal { idx, site } => {
                let d = self.w(0);
                let e = self.exc_addr();
                let ic = self.i32c(*idx as i64);
                let s = self.i64c(*site as i64);
                let st = self.call("ov_f_getglobal_cached", &[vm, ctx, ic, d, e, s]).unwrap();
                self.check(st, n, None);
                let d = self.w(0);
                Some(self.ld(d, 0))
            }
            Kind::SetGlobal(idx) => {
                self.put(&node.kids, 0);
                let d = self.w(0);
                let e = self.exc_addr();
                let ic = self.i32c(*idx as i64);
                let st = self.call("ov_f_setglobal", &[vm, ctx, ic, d, e]).unwrap();
                self.check(st, n, Some((0, 1)));
                None
            }
            Kind::GetProp { idx, site } if self.layout.is_some() => {
                let a = self.val(node.kids[0]);
                Some(self.inline_getprop(n, *idx, *site, a))
            }
            Kind::SetProp { idx, site } if self.layout.is_some() => {
                let (a, v) = (self.val(node.kids[0]), self.val(node.kids[1]));
                let vty = self.g.ty(node.kids[1].node());
                Some(self.inline_setprop(n, *idx, *site, a, v, vty))
            }
            Kind::HasProp { idx, site } if self.layout.is_some() && *site != 0 => {
                let a = self.val(node.kids[0]);
                Some(self.inline_hasprop(n, *idx, *site, a))
            }
            Kind::HasProp { idx, site } => {
                self.put(&node.kids, 0);
                let d = self.w(0);
                let e = self.exc_addr();
                let ic = self.i32c(*idx as i64);
                let s = self.i64c(*site as i64);
                let st = self.call("ov_f_hasprop_ic", &[vm, ctx, ic, d, e, s]).unwrap();
                self.check(st, n, Some((0, 1)));
                let d = self.w(0);
                Some(self.ld(d, 0))
            }
            Kind::InOp { site } => {
                self.put(&node.kids, 0);
                let d = self.w(0);
                let e = self.exc_addr();
                let s = self.i64c(*site as i64);
                let st = self.call("ov_f_in_ic", &[vm, d, e, s]).unwrap();
                self.check(st, n, Some((0, 2)));
                let d = self.w(0);
                Some(self.ld(d, 0))
            }
            Kind::InstOf => {
                self.put(&node.kids, 0);
                let d = self.w(0);
                let e = self.exc_addr();
                let st = self.call("ov_f_instanceof", &[vm, d, e]).unwrap();
                self.check(st, n, Some((0, 2)));
                let d = self.w(0);
                Some(self.ld(d, 0))
            }
            Kind::GetProp { idx, site } | Kind::SetProp { idx, site } | Kind::InitProp { idx, site } => {
                self.put(&node.kids, 0);
                let d = self.w(0);
                let e = self.exc_addr();
                let ic = self.i32c(*idx as i64);
                let s = self.i64c(*site as i64);
                let name = match node.kind {
                    Kind::GetProp { .. } => "ov_f_getprop_ic",
                    Kind::SetProp { .. } => "ov_f_setprop_ic",
                    _ => "ov_f_initprop_ic",
                };
                let st = self.call(name, &[vm, ctx, ic, d, e, s]).unwrap();
                let cl = if matches!(node.kind, Kind::InitProp { .. }) { (1, 1) } else { (0, node.kids.len()) };
                self.check(st, n, Some(cl));
                if matches!(node.kind, Kind::InitProp { .. }) {
                    None
                } else {
                    let d = self.w(0);
                    Some(self.ld(d, 0))
                }
            }
            Kind::GetElem if self.layout.is_some() => {
                let (a, k) = (self.val(node.kids[0]), self.val(node.kids[1]));
                Some(self.inline_getelem(n, a, k))
            }
            Kind::SetElem if self.layout.is_some() => {
                let (a, k, v) = (self.val(node.kids[0]), self.val(node.kids[1]), self.val(node.kids[2]));
                let vty = self.g.ty(node.kids[2].node());
                Some(self.inline_setelem(n, a, k, v, vty))
            }
            Kind::GetElem | Kind::SetElem => {
                self.put(&node.kids, 0);
                let d = self.w(0);
                let e = self.exc_addr();
                let st = if matches!(node.kind, Kind::GetElem) {
                    self.call("ov_f_getelem_ic", &[vm, d, e]).unwrap()
                } else {
                    self.call("ov_f_setelem_ic", &[vm, ctx, d, e]).unwrap()
                };
                self.check(st, n, Some((0, node.kids.len())));
                let d = self.w(0);
                Some(self.ld(d, 0))
            }
            Kind::ArrayPush => {
                self.put(&node.kids, 0);
                let d = self.w(0);
                self.call("ov_f_arraypush", &[vm, d]);
                None
            }
            Kind::Call { argc, site } if self.intr_known(*argc, *site).is_some() => {
                let id = self.intr_known(*argc, *site).unwrap();
                Some(self.intr_call(n, &node.kids, *argc, *site, id))
            }
            Kind::Call { argc, site } => {
                self.put(&node.kids, 0);
                let kids = node.kids.clone();
                let st = self.direct_call(&kids, *argc, *site);
                self.check(st, n, Some((0, kids.len())));
                let d = self.w(0);
                Some(self.ld(d, 0))
            }
            Kind::New(argc) => {
                self.put(&node.kids, 0);
                let d = self.w(0);
                let e = self.exc_addr();
                let ac = self.i32c(*argc as i64);
                let st = self.call("ov_f_new", &[vm, ac, d, e]).unwrap();
                self.check(st, n, Some((0, node.kids.len())));
                let d = self.w(0);
                Some(self.ld(d, 0))
            }
            Kind::EnvCell(site) => {
                let fb = self.layout.map_or(0, |l| l.fn_box);
                if fb == 0 || node.kids.is_empty() {
                    let s = self.i64c(*site as i64);
                    Some(self.b.ins().load(types::I64, T, s, overture_engine::fast::CC_ENV))
                } else {
                    let l = self.layout.unwrap();
                    let c = self.val(node.kids[0]);
                    let o = self.obj_ptr(c);
                    let kt = self.b.ins().load(types::I64, self.meta, o, l.fn_box as i32);
                    let k = self.b.ins().band_imm(kt, -2);
                    Some(self.b.ins().iadd_imm(k, overture_engine::fast::FK_ENV as i64))
                }
            }
            Kind::GetEnvVar(_, _, true) => {
                let a = self.val(node.kids[0]);
                let w = self.b.ins().load(types::I64, self.heap, a, 0);
                let big = self.not_num(w);
                self.exit_if(big, n);
                self.numeric.insert(n);
                Some(w)
            }
            Kind::GetEnvVar(..) => Some(self.get_env_var(n, node.kids[0])),
            Kind::SetEnvVar(h, s, old_num) => {
                let v = self.val(node.kids[2]);
                let boxed = !self
                    .g
                    .ty(node.kids[2].node())
                    .within(SpecType(SpecType::NUMBER.0 | SpecType::BOOL.0 | SpecType::UNDEFINED.0 | SpecType::NULL.0));
                self.set_env_var(n, node.kids[0], node.kids[1], v, *h, *s, boxed, *old_num);
                None
            }
            Kind::GetOuter(h, s) => {
                let d = self.w(0);
                let e = self.exc_addr();
                let (hc, sc) = (self.i32c(*h as i64), self.i32c(*s as i64));
                let st = self.call("ov_f_getouter", &[vm, ctx, hc, sc, d, e]).unwrap();
                self.check(st, n, None);
                let d = self.w(0);
                Some(self.ld(d, 0))
            }
            Kind::SetOuter(h, s) => {
                self.put(&node.kids, 0);
                let d = self.w(0);
                let e = self.exc_addr();
                let (hc, sc) = (self.i32c(*h as i64), self.i32c(*s as i64));
                let st = self.call("ov_f_setouter", &[vm, ctx, hc, sc, d, e]).unwrap();
                self.check(st, n, Some((0, 1)));
                None
            }
            Kind::Generic { pc, pops, pushes } => {
                self.put(&node.kids, 0);
                let g = self.gen.expect("generic frame");
                let gf = self.addr(g, 0);
                let base = self.w(0);
                let d = self.i32c(*pops as i64);
                let cap = self.i32c(self.win_n as i64);
                let p = self.i32c(*pc as i64);
                let e = self.exc_addr();
                let st = self.call("ov_f_op", &[vm, ctx, gf, base, d, cap, p, e]).unwrap();
                let wn = self.win_n;
                self.check(st, n, Some((0, wn)));
                let mut outs = Vec::new();
                for i in 0..*pushes as usize {
                    let a = self.w(i);
                    outs.push(self.ld(a, 0));
                }
                if *pushes == 1 {
                    Some(outs[0])
                } else {
                    for (k, &m) in self.g.block(node.block).insts.iter().enumerate() {
                        let _ = k;
                        if let Kind::Proj(i) = self.g.kind(m) {
                            if self.g.node(m).kids[0].node() == n {
                                self.vals[m.idx()] = Some(outs[*i as usize]);
                            }
                        }
                    }
                    None
                }
            }
            Kind::Proj(_) => self.vals[n.idx()],
            Kind::PushNum => {
                let r = self.push_num(n, node.kids[0], node.kids[1]);
                self.optr.clear();
                Some(r)
            }
            Kind::HofGuard(id) => {
                let v = self.val(node.kids[0]);
                let d = self.w(0);
                self.st(v, d, 0);
                let kc = self.i32c(*id as i64);
                let ok = self.call("ov_f_hofguard", &[vm, d, kc]).unwrap();
                Some(self.b.ins().icmp_imm(IntCC::NotEqual, ok, 0))
            }
            Kind::HofElem => {
                let a = self.val(node.kids[0]);
                let k = self.val(node.kids[1]);
                let (ok, v) = self.hof_elem(a, k);
                let projs: Vec<NodeId> = self
                    .g
                    .block(node.block)
                    .insts
                    .iter()
                    .copied()
                    .filter(|&m| matches!(self.g.kind(m), Kind::Proj(_)) && self.g.node(m).kids[0].node() == n)
                    .collect();
                for m in projs {
                    self.vals[m.idx()] = Some(v);
                }
                Some(ok)
            }
            Kind::VecLoop(k) => {
                self.put(&node.kids, 0);
                let base = self.w(0);
                let kv = self.i32c(*k as i64);
                let e = self.exc_addr();
                let ctx = self.ctx;
                let st = self.call("ov_f_vecloop", &[vm, ctx, kv, base, e]).unwrap();
                let projs: Vec<(NodeId, usize)> = self
                    .g
                    .block(node.block)
                    .insts
                    .iter()
                    .filter_map(|&m| match self.g.kind(m) {
                        Kind::Proj(i) if self.g.node(m).kids[0].node() == n => Some((m, *i as usize)),
                        _ => None,
                    })
                    .collect();
                for (m, i) in projs {
                    let a = self.w(i);
                    let v = self.ld(a, 0);
                    self.vals[m.idx()] = Some(v);
                }
                Some(self.b.ins().icmp_imm(IntCC::Equal, st, 0))
            }
            Kind::CheckInt => {
                let a = self.val(node.kids[0]);
                let bad = self.not_num(a);
                self.exit_if(bad, n);
                let x = self.f(a);
                let r = self.b.ins().fcvt_to_sint_sat(types::I64, x);
                let back = self.b.ins().fcvt_from_sint(types::F64, r);
                let inexact = self.b.ins().fcmp(FloatCC::NotEqual, back, x);
                self.exit_if(inexact, n);
                let t = self.b.ins().iadd_imm(r, 1i64 << 53);
                let out = self.b.ins().icmp_imm(IntCC::UnsignedGreaterThanOrEqual, t, 1i64 << 54);
                self.exit_if(out, n);
                let mz = self.b.ins().icmp_imm(IntCC::Equal, a, i64::MIN);
                self.exit_if(mz, n);
                self.ints.insert(n, r);
                self.numeric.insert(node.kids[0].node());
                Some(a)
            }
            Kind::CheckNum => {
                let a = self.val(node.kids[0]);
                let bad = self.not_num(a);
                self.exit_if(bad, n);
                self.numeric.insert(node.kids[0].node());
                Some(a)
            }
            Kind::CheckShape { shape, named } => {
                let a = self.val(node.kids[0]);
                let k = node.kids[0].node();
                let same = matches!(self.g.kind(k), Kind::CheckShape { shape: s2, .. } if s2 == shape);
                match self.optr.get(&k).copied() {
                    Some((o, vp)) if same => {
                        let l = self.layout.unwrap();
                        let fl = self.b.ins().load(types::I8, self.meta, o, if *named { l.named } else { l.plain } as i32);
                        let off = self.b.ins().icmp_imm(IntCC::Equal, fl, 0);
                        self.exit_if(off, n);
                        self.optr.insert(n, (o, vp));
                    }
                    _ => {
                        let known = matches!(self.g.kind(k), Kind::LoadElemObj);
                        self.check_shape(n, a, *shape, *named, known)
                    }
                }
                Some(a)
            }
            Kind::GetByOffset { idx, holder, hshape, num } => {
                Some(self.get_by_offset(n, node.kids[0], *idx, *holder, *hshape, *num))
            }
            Kind::PutByOffset { idx, boxed, old_num } => {
                let v = match self.floats.get(&node.kids[1].node()) {
                    Some(&x) if !*boxed => x,
                    _ => self.val(node.kids[1]),
                };
                self.put_by_offset(n, node.kids[0], v, *idx, *boxed, *old_num);
                None
            }
            Kind::GetLength => {
                let w = self.get_length(n, node.kids[0]);
                let x = self.f(w);
                let r = self.b.ins().fcvt_to_sint_sat(types::I64, x);
                self.ints.insert(n, r);
                Some(w)
            }
            Kind::LoadGlobal { site, .. } => Some(self.load_global(n, *site)),
            Kind::CheckCallee(nobj) => {
                let f = self.val(node.kids[0]);
                let bad = self.b.ins().icmp_imm(IntCC::NotEqual, f, *nobj as i64);
                self.exit_if(bad, n);
                None
            }
            Kind::Tni(id) => Some(self.lower_tni(n, *id, &node.kids)),
            Kind::Intrinsic(id) => {
                let x = self.fv(node.kids[0]);
                let y = match node.kids.get(1) {
                    Some(e) => Some(self.fv(*e)),
                    None => None,
                };
                let r = self.intr_calc(*id as i64, x, y);
                let rb = self.box_num(r);
                let rb = if (1..=7).contains(id) {
                    self.floats.insert(n, r);
                    rb
                } else {
                    self.canon(rb)
                };
                Some(rb)
            }
            Kind::LoadElem => Some(self.load_elem(n, node.kids[0], node.kids[1], false)),
            Kind::LoadElemObj => Some(self.load_elem(n, node.kids[0], node.kids[1], true)),
            Kind::CheckNotEmpty => {
                let a = self.val(node.kids[0]);
                let bad = self.b.ins().icmp_imm(IntCC::Equal, a, EMPTY_BITS as i64);
                self.exit_if(bad, n);
                None
            }
            Kind::Reprofile => {
                self.note_exit(node.pc, crate::ssa::exit_profile::ExitKind::InadequateCoverage);
                None
            }
            Kind::ForcePoint => {
                if self.force > 0 {
                    let addr = self.i64c(&FORCE as *const _ as i64);
                    let c = self.b.ins().load(types::I64, T, addr, 0);
                    let c1 = self.b.ins().iadd_imm(c, 1);
                    self.b.ins().store(T, c1, addr, 0);
                    let r = self.b.ins().urem_imm(c1, self.force as i64);
                    let hit = self.b.ins().icmp_imm(IntCC::Equal, r, 0);
                    self.exit_if(hit, n);
                }
                None
            }
            Kind::Retain | Kind::Release if self.numeric.contains(&node.kids[0].node()) => None,
            Kind::Retain => {
                let a = self.val(node.kids[0]);
                self.retain(a);
                None
            }
            Kind::Release => {
                let a = self.val(node.kids[0]);
                self.release(a);
                None
            }
            Kind::Tick => {
                let bud = self.b.use_var(self.budget);
                let nb = self.b.ins().iadd_imm(bud, -1);
                self.b.def_var(self.budget, nb);
                let z = self.b.ins().icmp_imm(IntCC::Equal, nb, 0);
                let tb = self.b.create_block();
                let cont = self.b.create_block();
                self.b.set_cold_block(tb);
                self.b.ins().brif(z, tb, &[], cont, &[]);
                self.b.switch_to_block(tb);
                let e = self.exc_addr();
                let p = self.i32c(-1);
                let st = self.call("ov_f_tick", &[vm, e, ctx, p]).unwrap();
                self.check(st, n, None);
                let r = self.i32c(1024);
                self.b.def_var(self.budget, r);
                self.b.ins().jump(cont, &[]);
                self.b.switch_to_block(cont);
                None
            }
        };
        if let Some(v) = res {
            self.vals[n.idx()] = Some(v);
        }
    }

    fn int_phi(&self, p: NodeId) -> bool {
        let t = self.g.ty(p);
        overture_base::options().ssa_int && !t.is_none() && t.within(SpecType::INTEGRAL)
    }

    fn int_of(&mut self, e: Edge) -> Option<Value> {
        let n = e.node();
        if let Some(&v) = self.ints.get(&n) {
            return Some(v);
        }
        if let Some(b) = self.g.konst(n) {
            let t = SpecType::of_bits(b);
            if !t.is_none() && t.within(SpecType::INTEGRAL) {
                return Some(self.i64c(f64::from_bits(b) as i64));
            }
        }
        None
    }

    fn int_or_conv(&mut self, e: Edge) -> Value {
        if let Some(v) = self.int_of(e) {
            return v;
        }
        let x = self.fv(e);
        self.b.ins().fcvt_to_sint_sat(types::I64, x)
    }

    fn lower_tni(&mut self, n: NodeId, id: u32, kids: &[Edge]) -> Value {
        use overture_engine::tni::Ty;
        let d = overture_engine::tni::decl(id);
        let vm = self.vm;
        let mut args = vec![vm];
        let tys: Vec<Ty> = (d.recv != Ty::Void).then_some(d.recv).into_iter().chain(d.params.iter().copied()).collect();
        for (k, e) in kids.iter().enumerate() {
            let v = match tys.get(k) {
                Some(Ty::F64) => self.fv(*e),
                Some(Ty::I32 | Ty::Bool) => {
                    let x = self.fv(*e);
                    self.b.ins().fcvt_to_sint_sat(types::I32, x)
                }
                _ => self.val(*e),
            };
            args.push(v);
        }
        let r = self.call(d.sym, &args);
        if d.eff.throws() {
            let fl = self.b.ins().load(types::I8, T, vm, overture_engine::fast::VM_NFLAG);
            let bad = self.b.create_block();
            let cont = self.b.create_block();
            self.b.set_cold_block(bad);
            self.b.ins().brif(fl, bad, &[], cont, &[]);
            self.b.switch_to_block(bad);
            let nret = self.b.ins().iadd_imm_s(vm, overture_engine::fast::VM_NRET as i64);
            let z8 = self.b.ins().iconst(types::I8, 0);
            self.b.ins().store(T, z8, vm, overture_engine::fast::VM_NFLAG);
            let w = self.ld(nret, 0);
            let e = self.exc_addr();
            self.st(w, e, 0);
            let u = self.i64c(UNDEFINED_BITS as i64);
            self.st(u, nret, 0);
            self.fail_path(n, None);
            self.b.switch_to_block(cont);
        }
        match (d.ret, r) {
            (Ty::F64, Some(x)) => {
                self.floats.insert(n, x);
                let i = self.b.ins().fcvt_to_sint_sat(types::I32, x);
                let back = self.b.ins().fcvt_from_sint(types::F64, i);
                let eq = self.b.ins().fcmp(FloatCC::Equal, back, x);
                let w = self.box_num(x);
                let pos = self.b.ins().icmp_imm(IntCC::NotEqual, w, i64::MIN);
                let ok = self.b.ins().band(eq, pos);
                let wi = self.b.ins().uextend(types::I64, i);
                let wi = self.b.ins().bor_imm(wi, overture_engine::value::INT_BASE as i64);
                let wd = self.canon(w);
                self.b.ins().select(ok, wi, wd)
            }
            (Ty::I32, Some(x)) => {
                let f = self.b.ins().fcvt_from_sint(types::F64, x);
                self.floats.insert(n, f);
                let wi = self.b.ins().uextend(types::I64, x);
                self.b.ins().bor_imm(wi, overture_engine::value::INT_BASE as i64)
            }
            (Ty::Bool, Some(x)) => {
                let w = self.b.ins().uextend(types::I64, x);
                let nz = self.b.ins().icmp_imm(IntCC::NotEqual, w, 0);
                let w = self.b.ins().uextend(types::I64, nz);
                self.b.ins().bor_imm(w, (T_BOOL << TAG_SHIFT) as i64)
            }
            (_, Some(x)) => x,
            _ => self.i64c(UNDEFINED_BITS as i64),
        }
    }

    fn fv(&mut self, e: Edge) -> Value {
        if let Some(&x) = self.floats.get(&e.node()) {
            return x;
        }
        let v = self.val(e);
        self.f(v)
    }

    fn set_int(&mut self, n: NodeId, r: Value) -> Value {
        let fx = self.b.ins().fcvt_from_sint(types::F64, r);
        self.ints.insert(n, r);
        self.i(fx)
    }

    fn int_arith(&mut self, n: NodeId, c: u8, ka: Edge, kb: Edge) -> Value {
        let a = self.int_or_conv(ka);
        let b = self.int_or_conv(kb);
        let r = match c {
            0 => self.b.ins().iadd(a, b),
            1 => self.b.ins().isub(a, b),
            _ if [ka, kb].iter().any(|e| self.g.konst(e.node()).is_some_and(|k| (1.0..=1024.0).contains(&f64::from_bits(k)) && f64::from_bits(k).fract() == 0.0)) => {
                self.b.ins().imul(a, b)
            }
            _ => {
                let r = self.b.ins().imul(a, b);
                let hi = self.b.ins().smulhi(a, b);
                let sign = self.b.ins().sshr_imm(r, 63);
                let of = self.b.ins().icmp(IntCC::NotEqual, hi, sign);
                self.exit_if(of, n);
                let z = self.b.ins().icmp_imm(IntCC::Equal, r, 0);
                let neg = self.b.ins().bor(a, b);
                let negs = self.b.ins().icmp_imm(IntCC::SignedLessThan, neg, 0);
                if !self.neg_zero_ok.contains(&n) {
                    let mz = self.b.ins().band(z, negs);
                    self.exit_if(mz, n);
                }
                r
            }
        };
        if !self.bounded.contains(&n) {
            let t = self.b.ins().iadd_imm(r, 1i64 << 53);
            let out = self.b.ins().icmp_imm(IntCC::UnsignedGreaterThanOrEqual, t, 1i64 << 54);
            self.exit_if(out, n);
        }
        self.set_int(n, r)
    }

    fn icc(c: u8) -> IntCC {
        match c {
            0 | 2 => IntCC::Equal,
            1 | 3 => IntCC::NotEqual,
            4 => IntCC::SignedLessThan,
            5 => IntCC::SignedLessThanOrEqual,
            6 => IntCC::SignedGreaterThan,
            _ => IntCC::SignedGreaterThanOrEqual,
        }
    }

    fn num_phi(&self, p: NodeId) -> bool {
        let t = self.g.ty(p);
        !t.is_none() && t.within(SpecType::NUMBER)
    }

    fn jump_args(&mut self, t: &Target) -> Vec<ir::BlockArg> {
        let params = self.g.block(t.block).params.clone();
        let mut out = Vec::with_capacity(t.args.len());
        for (k, e) in t.args.iter().enumerate() {
            let v = match params.get(k).copied() {
                Some(p) if self.int_phi(p) => self.int_or_conv(*e),
                Some(p) if self.num_phi(p) => self.fv(*e),
                _ => self.val(*e),
            };
            out.push(v.into());
        }
        out
    }

    fn term(&mut self, b: BlockId) {
        let blk = self.g.block(b).clone();
        match &blk.term {
            Term::Jump(t) => {
                let args = self.jump_args(t);
                let tb = self.block(t.block);
                self.b.ins().jump(tb, &args);
            }
            Term::Branch { cond, t, f } => {
                let c = self.val(*cond);
                let ta = self.jump_args(t);
                let fa = self.jump_args(f);
                let tb = self.block(t.block);
                let fb = self.block(f.block);
                self.b.ins().brif(c, tb, &ta, fb, &fa);
            }
            Term::Return(e) => {
                let v = self.val(*e);
                let out = self.out;
                self.st(v, out, 0);
                self.gen_cleanup();
                let z = self.i32c(0);
                self.b.ins().return_(&[z]);
            }
            Term::Throw { v, cfs } => {
                let x = self.val(*v);
                match cfs {
                    Some(f) => {
                        let a = self.exc_addr();
                        self.st(x, a, 0);
                        self.exit(*f, &blk.fail);
                    }
                    None => {
                        for &h in &blk.fail {
                            let hv = self.vals[h.idx()].unwrap();
                            self.release(hv);
                        }
                        let out = self.out;
                        self.st(x, out, 0);
                        self.gen_cleanup();
                        let one = self.i32c(1);
                        self.b.ins().return_(&[one]);
                    }
                }
            }
            Term::Exit(f) => {
                self.exit(*f, &blk.fail);
            }
            Term::None => {
                self.b.ins().trap(ir::TrapCode::unwrap_user(7));
            }
        }
    }

    pub fn run(&mut self) {
        self.bounded = crate::ssa::passes::types::bounded_steps(self.g);
        if overture_base::options().ssa_dfg_int_range {
            self.bounded.extend(crate::ssa::dfg::integer_range_optimization::run(self.g));
        }
        if overture_base::options().ssa_dfg_int_check_combining {
            self.bounded.extend(crate::ssa::dfg::integer_check_combining::run(self.g));
        }
        if overture_base::options().ssa_dfg_backwards_propagation {
            self.neg_zero_ok = crate::ssa::dfg::backwards_propagation::run(self.g);
        }
        let entry = self.b.create_block();
        self.b.append_block_params_for_function_params(entry);
        self.b.switch_to_block(entry);
        let p = self.b.block_params(entry).to_vec();
        self.vm = p[0];
        self.ctx = p[1];
        self.ctx0 = p[1];
        self.args = p[2];
        self.argc = p[3];
        self.out = p[4];
        if p.len() >= 7 {
            self.osr_frame = Some(p[5]);
            self.osr_xfer = Some(p[6]);
        }
        if let Some(cp) = self.ctx_code {
            let rs = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 40, 3));
            let nc = self.b.ins().stack_addr(types::I64, rs, 0);
            for off in [8, 16, 24, 32] {
                let w = self.b.ins().load(types::I64, T, self.ctx, off);
                self.b.ins().store(T, w, nc, off);
            }
            let cpv = self.b.ins().iconst(types::I64, cp as i64);
            self.b.ins().store(T, cpv, nc, 0);
            self.ctx = nc;
        }
        let us = self.undef_ss;
        let ua = self.addr(us, 0);
        let uv = self.i64c(UNDEFINED_BITS as i64);
        self.st(uv, ua, 0);
        if let Some(g) = self.gen {
            let a = self.addr(g, 0);
            let z = self.b.ins().iconst(types::I8, 0);
            self.b.ins().store(T, z, a, 0);
        }
        let bud = self.i32c(1024);
        self.b.def_var(self.budget, bud);
        self.blocks[self.g.entry.idx()] = Some(entry);
        let order = self.g.rpo();
        for (k, &bid) in order.iter().enumerate() {
            let cb = self.block(bid);
            if k > 0 {
                self.b.switch_to_block(cb);
                let params = self.g.block(bid).params.clone();
                for p in params {
                    if self.int_phi(p) {
                        let x = self.b.append_block_param(cb, types::I64);
                        let v = self.set_int(p, x);
                        self.vals[p.idx()] = Some(v);
                    } else if self.num_phi(p) {
                        let x = self.b.append_block_param(cb, types::F64);
                        self.floats.insert(p, x);
                        let v = self.i(x);
                        self.vals[p.idx()] = Some(v);
                    } else {
                        let v = self.b.append_block_param(cb, types::I64);
                        self.vals[p.idx()] = Some(v);
                    }
                }
            }
            let insts = self.g.block(bid).insts.clone();
            self.numeric.clear();
            self.optr.clear();
            for n in insts {
                self.node(n);
            }
            self.term(bid);
        }
        self.b.seal_all_blocks();
    }
}

fn exit_kind_of(k: &Kind) -> crate::ssa::exit_profile::ExitKind {
    use crate::ssa::exit_profile::ExitKind as E;
    match k {
        Kind::CheckInt | Kind::NumBinop(_) => E::Overflow,
        Kind::CheckShape { .. } | Kind::PutByOffset { .. } | Kind::LoadGlobal { .. } | Kind::CheckGuard(..) => E::BadCache,
        Kind::CheckCallee(_) => E::BadConstantValue,
        Kind::CheckNotEmpty => E::TDZFailure,
        Kind::GetLength => E::BadIndexingType,
        Kind::LoadElem | Kind::LoadElemObj => E::OutOfBounds,
        _ => E::BadType,
    }
}
