use super::{Emitter, Opd, TRUSTED};
use cranelift_codegen::entity::EntityRef;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{self, types, InstBuilder, InstructionData, MemFlagsData, StackSlotData, StackSlotKind, Value};
use overture_engine::bytecode::Op;
use overture_engine::inline_alloc as ia;
use overture_engine::layout::Layout;
use std::collections::HashMap;

const RO: MemFlagsData = MemFlagsData::trusted().with_readonly(true).with_can_move(true);
const PROP: usize = 16;
const ARR_INLINE_MAX: usize = 16;

#[derive(Default)]
pub(crate) struct AllocState {
    pub gv: Option<ir::GlobalValue>,
    lit: HashMap<usize, (u32, usize)>,
    fresh: HashMap<usize, usize>,
    from: HashMap<usize, usize>,
    pub skip_wb: bool,
}

struct Lit {
    props: Vec<(usize, u32)>,
    plain: bool,
}

pub(crate) const SAFE_CALLS: &[&str] = &["ov_f_cell_alloc", "ov_f_newlit", "ov_f_barrier", "ov_f_clone", "ov_f_drop"];

impl<'a, 'b> Emitter<'a, 'b> {
    pub fn set_alloc_symbol(&mut self, gv: ir::GlobalValue) {
        self.alloc.gv = Some(gv);
    }

    fn alloc_layout(&self) -> Option<Layout> {
        let l = self.layout?;
        self.alloc.gv?;
        if !overture_base::options().opt_inline_alloc {
            return None;
        }
        let aligned = [l.proto, l.shape, l.vals_ptr, l.vals_len, l.vals_cap, l.obj_inline, l.obj_base].iter().all(|o| o % 8 == 0);
        if !aligned || (l.obj_base as usize + PROP) / 8 > ia::TMPL_WORDS || l.prop_size as usize != PROP || l.prop_flags != 8 || l.obj_inline > l.obj_base {
            return None;
        }
        Some(l)
    }

    fn ia_base(&mut self) -> Value {
        let gv = self.alloc.gv.unwrap();
        self.b.ins().symbol_value(types::I64, gv)
    }

    pub(super) fn alloc_cell(&mut self, kind: u8, total: usize) -> Value {
        let total = (total + 15) & !15;
        let g = self.ia_base();
        let curp = self.b.ins().load(types::I64, RO, g, ia::IA_CURSOR);
        let cur = self.b.ins().load(types::I64, TRUSTED, curp, 0);
        let limp = self.b.ins().load(types::I64, RO, g, ia::IA_LIMIT);
        let lim = self.b.ins().load(types::I64, TRUSTED, limp, 0);
        let end = self.b.ins().iadd_imm_s(cur, total as i64);
        let fits = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, end, lim);
        let fast = self.b.create_block();
        let slow = self.b.create_block();
        self.b.set_cold_block(slow);
        let join = self.b.create_block();
        let q = self.b.append_block_param(join, types::I64);
        self.b.ins().brif(fits, fast, &[], slow, &[]);
        self.b.switch_to_block(fast);
        self.b.ins().store(TRUSTED, end, curp, 0);
        let sp = self.b.ins().load(types::I64, RO, g, ia::IA_SERIAL);
        let s = self.b.ins().load(types::I32, TRUSTED, sp, 0);
        let s1 = self.b.ins().iadd_imm_s(s, 1);
        self.b.ins().store(TRUSTED, s1, sp, 0);
        let lp = self.b.ins().load(types::I64, RO, g, ia::IA_LIVE);
        let lv = self.b.ins().load(types::I64, TRUSTED, lp, 0);
        let lv1 = self.b.ins().iadd_imm_s(lv, 1);
        self.b.ins().store(TRUSTED, lv1, lp, 0);
        let s64 = self.b.ins().uextend(types::I64, s1);
        let w0 = self.b.ins().bor_imm(s64, (kind as i64) << 40);
        self.b.ins().store(TRUSTED, w0, cur, 0);
        let sz = self.b.ins().iconst(types::I64, total as i64);
        self.b.ins().store(TRUSTED, sz, cur, 8);
        let qf = self.b.ins().iadd_imm_s(cur, overture_engine::gc::handle::HEADER as i64);
        let base = self.b.ins().load(types::I64, RO, g, ia::IA_BASE);
        let starts = self.b.ins().load(types::I64, RO, g, ia::IA_STARTS);
        let rel = self.b.ins().isub(qf, base);
        let o = self.b.ins().ushr_imm(rel, 4);
        let wi = self.b.ins().ushr_imm(o, 6);
        let wo = self.b.ins().ishl_imm(wi, 3);
        let wa = self.b.ins().iadd(starts, wo);
        let one = self.b.ins().iconst(types::I64, 1);
        let bit = self.b.ins().ishl(one, o);
        let word = self.b.ins().load(types::I64, TRUSTED, wa, 0);
        let nw = self.b.ins().bor(word, bit);
        self.b.ins().store(TRUSTED, nw, wa, 0);
        self.b.ins().jump(join, &[qf.into()]);
        self.b.switch_to_block(slow);
        let k = self.b.ins().iconst(types::I32, kind as i64);
        let t = self.b.ins().iconst(types::I64, total as i64);
        let r = self.hrefs["ov_f_cell_alloc"];
        let c = self.b.ins().call(r, &[k, t]);
        let qs = self.b.inst_results(c)[0];
        self.b.ins().jump(join, &[qs.into()]);
        self.b.switch_to_block(join);
        q
    }

    fn obj_total(l: &Layout, cap: usize) -> usize {
        l.obj_base as usize + overture_engine::gc::handle::HEADER + cap * PROP
    }

    fn init_obj(&mut self, l: &Layout, q: Value, proto: Value, cap: usize, len: usize, shape: Value) {
        let g = self.ia_base();
        let fix = [l.proto, l.shape, l.vals_ptr, l.vals_len, l.vals_cap];
        for w in 0..(l.obj_base / 8) {
            let off = w * 8;
            if fix.contains(&off) {
                continue;
            }
            let v = self.b.ins().load(types::I64, RO, g, ia::IA_OBJ_TMPL + off as i32);
            self.b.ins().store(TRUSTED, v, q, off as i32);
        }
        self.b.ins().store(TRUSTED, proto, q, l.proto as i32);
        self.b.ins().store(TRUSTED, shape, q, l.shape as i32);
        let inl = self.b.ins().iadd_imm_s(q, l.obj_inline as i64);
        self.b.ins().store(TRUSTED, inl, q, l.vals_ptr as i32);
        let c = self.b.ins().iconst(types::I64, cap as i64);
        self.b.ins().store(TRUSTED, c, q, l.vals_cap as i32);
        let n = self.b.ins().iconst(types::I64, len as i64);
        self.b.ins().store(TRUSTED, n, q, l.vals_len as i32);
    }

    fn object_proto(&mut self, l: &Layout) -> Value {
        let vm = self.vm;
        self.b.ins().load(types::I64, TRUSTED, vm, l.vm_object_proto as i32)
    }

    fn obj_word(&mut self, q: Value) -> Value {
        self.b.ins().bor_imm(q, (overture_engine::value::T_OBJ << overture_engine::value::TAG_SHIFT) as i64)
    }

    fn scan_lit(&self, pc: usize) -> Option<Lit> {
        let d = self.plan.depth[pc];
        if d < 0 {
            return None;
        }
        let mut props = Vec::new();
        let mut plain = true;
        for k in pc + 1..self.code.ops.len() {
            let e = self.plan.depth[k];
            if e < 0 {
                return None;
            }
            if e <= d {
                break;
            }
            let op = &self.code.ops[k];
            let (pops, pushes) = crate::plan::effect(op)?;
            if e == d + 1 {
                if pops == 0 && pushes > 0 {
                    continue;
                }
                break;
            }
            if e - pops as i32 > d {
                continue;
            }
            match op {
                Op::InitProp(i) if e == d + 2 => props.push((k, *i)),
                _ => {
                    plain = false;
                    if !matches!(op, Op::InitGetter(_) | Op::InitSetter(_) | Op::InitProto | Op::ObjectSpread | Op::InitElem | Op::InitGetterElem | Op::InitSetterElem | Op::SetHome(_) | Op::SetFunctionNameElem | Op::ToPropertyKeyOf) {
                        return None;
                    }
                }
            }
        }
        Some(Lit { props, plain })
    }

    fn lit_keys_ok(&self, props: &[(usize, u32)]) -> bool {
        if props.is_empty() || props.len() > overture_engine::objref::MAX_INLINE {
            return false;
        }
        let mut seen: Vec<&overture_engine::string::JsStr> = Vec::with_capacity(props.len());
        for (_, i) in props {
            let Some(s) = self.code.strs.get(*i as usize) else { return false };
            if s.array_index().is_some() || seen.iter().any(|x| *x == s) {
                return false;
            }
            seen.push(s);
        }
        true
    }

    fn mark(&self) -> usize {
        self.b.func.dfg.num_insts()
    }

    fn fresh_since(&self, mark: usize) -> bool {
        if self.resumable {
            return false;
        }
        let dfg = &self.b.func.dfg;
        let safe: Vec<ir::FuncRef> = SAFE_CALLS.iter().filter_map(|n| self.hrefs.get(n).copied()).collect();
        for i in mark..dfg.num_insts() {
            let data = &dfg.insts[ir::Inst::new(i)];
            let opc = data.opcode();
            if opc.is_call() {
                match data {
                    InstructionData::Call { func_ref, .. } if safe.contains(func_ref) => {}
                    _ => return false,
                }
            } else if opc.is_return() {
                return false;
            }
        }
        true
    }

    pub(super) fn emit_new_object(&mut self, pc: usize) -> bool {
        let Some(l) = self.alloc_layout() else { return false };
        let scan = self.scan_lit(pc);
        if let Some(lit) = &scan {
            if lit.plain && self.lit_keys_ok(&lit.props) {
                let props = lit.props.clone();
                for (k, _) in &props {
                    self.alloc.from.insert(*k, pc);
                }
                self.emit_lit(&l, &props);
                return true;
            }
        }
        let w = self.literal_width(pc);
        let cap = if w == 0 { 4 } else { w.min(overture_engine::objref::MAX_INLINE) };
        let p = self.stack.len();
        self.stack.push(Opd::Mem);
        let dst = self.pos(p);
        let q = self.alloc_cell(overture_engine::gc::handle::K_OBJ, Self::obj_total(&l, cap));
        let proto = self.object_proto(&l);
        let z = self.b.ins().iconst(types::I64, 0);
        self.init_obj(&l, q, proto, cap, 0, z);
        let w = self.obj_word(q);
        self.b.ins().store(TRUSTED, w, dst, 0);
        if let Some(lit) = scan {
            let m = self.mark();
            for (k, _) in lit.props {
                self.alloc.fresh.insert(k, m);
                self.alloc.from.insert(k, pc);
            }
        }
        true
    }

    fn emit_lit(&mut self, l: &Layout, props: &[(usize, u32)]) {
        let n = props.len();
        let saved = self.cur_pc;
        self.cur_pc = props[0].0;
        let cache = self.prop_site();
        self.cur_pc = saved;
        let p = self.stack.len();
        self.stack.push(Opd::Mem);
        let dst = self.pos(p);
        let keys: Vec<_> = props.iter().map(|(_, k)| self.code.strs[*k as usize].units()).collect();
        let hash = ia::lit_hash(keys.iter().map(|u| &**u));
        let kind = self.b.ins().load(types::I32, TRUSTED, cache, overture_engine::fast_ic::PC_KIND);
        let k_ok = self.b.ins().icmp_imm(IntCC::Equal, kind, overture_engine::fast_ic::KIND_LIT as i64);
        let hv = self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast_ic::PC_HOLDER);
        let h_ok = self.b.ins().icmp_imm(IntCC::Equal, hv, hash as i64);
        let hit = self.b.ins().band(k_ok, h_ok);
        let fast = self.b.create_block();
        let slow = self.b.create_block();
        self.b.set_cold_block(slow);
        let join = self.b.create_block();
        self.b.ins().brif(hit, fast, &[], slow, &[]);
        self.b.switch_to_block(fast);
        let to = self.b.ins().load(types::I64, TRUSTED, cache, overture_engine::fast_ic::PC_TO);
        let q = self.alloc_cell(overture_engine::gc::handle::K_OBJ, Self::obj_total(l, n));
        let proto = self.object_proto(l);
        self.init_obj(l, q, proto, n, n, to);
        let und = self.b.ins().iconst(types::I64, overture_engine::value::UNDEFINED_BITS as i64);
        let fl = self.b.ins().iconst(types::I64, overture_engine::property::ALL as i64);
        for i in 0..n {
            let off = (l.obj_inline as usize + i * PROP) as i32;
            self.b.ins().store(TRUSTED, und, q, off);
            self.b.ins().store(TRUSTED, fl, q, off + 8);
        }
        let w = self.obj_word(q);
        self.b.ins().store(TRUSTED, w, dst, 0);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(slow);
        let ks = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, (n * 4) as u32, 2));
        for (i, (_, k)) in props.iter().enumerate() {
            let v = self.b.ins().iconst(types::I32, *k as i64);
            self.b.ins().stack_store(types::I64, v, ks, (i * 4) as i32);
        }
        let keys = self.b.ins().stack_addr(types::I64, ks, 0);
        let (vm, ctx) = (self.vm, self.ctx);
        let nn = self.b.ins().iconst(types::I32, n as i64);
        let hc = self.b.ins().iconst(types::I64, hash as i64);
        let r = self.hrefs["ov_f_newlit"];
        self.b.ins().call(r, &[vm, ctx, dst, cache, keys, nn, hc]);
        self.b.ins().jump(join, &[]);
        self.b.switch_to_block(join);
        let m = self.mark();
        for (i, (k, _)) in props.iter().enumerate() {
            self.alloc.lit.insert(*k, (i as u32, m));
        }
    }

    pub(super) fn emit_lit_store(&mut self, pc: usize) -> bool {
        let Some((slot, mark)) = self.alloc.lit.get(&pc).copied() else { return false };
        if self.entered_since(pc) {
            return false;
        }
        let Some(l) = self.layout else { return false };
        let n = self.stack.len();
        self.materialize(n - 2);
        let a = self.pos(n - 2);
        let q = self.load_obj(a);
        let dst = self.b.ins().iadd_imm_s(q, l.obj_inline as i64 + slot as i64 * PROP as i64);
        match self.stack[n - 1] {
            Opd::Num(x) => self.box_num(dst, x),
            Opd::Int(x) => self.box_int(dst, x),
            Opd::Bool(x) => self.store_bool(dst, x),
            Opd::Mem => {
                if !self.fresh_since(mark) {
                    self.gc_barrier(q);
                }
                let v = self.pos(n - 1);
                self.copy_val(dst, v);
                self.store_tag(v, 0);
            }
            Opd::Ref(_, src) => {
                if !self.fresh_since(mark) {
                    self.gc_barrier(q);
                }
                self.copy_or_clone(dst, src);
            }
        }
        self.stack.pop();
        true
    }

    fn array_lit_count(&self, pc: usize) -> usize {
        let Some(&d) = self.plan.depth.get(pc) else { return 0 };
        if d < 0 {
            return 0;
        }
        let mut k = 0usize;
        let end = self.code.ops.len().min(pc + 1 + 512);
        for q in pc + 1..end {
            let dq = self.plan.depth[q];
            if dq <= d || self.plan.leaders[q] {
                break;
            }
            match &self.code.ops[q] {
                Op::ArrayPush if dq == d + 2 => k += 1,
                Op::ArrayHole | Op::ArraySpread => return 0,
                _ => {}
            }
        }
        k
    }

    pub(super) fn emit_new_array(&mut self) -> bool {
        let Some(l) = self.alloc_layout() else { return false };
        if l.vm_array_proto == 0 || l.elems_inl == 0 {
            return false;
        }
        let k = self.array_lit_count(self.cur_pc).min(ARR_INLINE_MAX);
        let p = self.stack.len();
        self.stack.push(Opd::Mem);
        let dst = self.pos(p);
        let q = self.alloc_cell(overture_engine::gc::handle::K_OBJ, Self::obj_total(&l, 1) + k * 8);
        let g = self.ia_base();
        for w in 0..(l.obj_base as usize + PROP) / 8 {
            let off = w * 8;
            if off == l.proto as usize || off == l.vals_ptr as usize {
                continue;
            }
            let at = if off < l.obj_base as usize { off } else { l.obj_inline as usize + off - l.obj_base as usize };
            let v = self.b.ins().load(types::I64, RO, g, ia::IA_ARR_TMPL + at as i32);
            self.b.ins().store(TRUSTED, v, q, at as i32);
        }
        let vm = self.vm;
        let proto = self.b.ins().load(types::I64, TRUSTED, vm, l.vm_array_proto as i32);
        self.b.ins().store(TRUSTED, proto, q, l.proto as i32);
        let inl = self.b.ins().iadd_imm_s(q, l.obj_inline as i64);
        self.b.ins().store(TRUSTED, inl, q, l.vals_ptr as i32);
        if k > 0 {
            let eb = self.b.ins().iadd_imm_s(q, l.obj_inline as i64 + PROP as i64);
            self.b.ins().store(TRUSTED, eb, q, l.elems_ptr as i32);
            let cap = self.b.ins().iconst(types::I64, (k * 8) as i64);
            self.b.ins().store(TRUSTED, cap, q, l.elems_cap as i32);
            let kb = self.b.ins().iconst(types::I8, overture_engine::elems::BOOL as i64);
            self.b.ins().store(TRUSTED, kb, q, l.elems_kind as i32);
            let one = self.b.ins().iconst(types::I8, 1);
            self.b.ins().store(TRUSTED, one, q, l.elems_inl as i32);
        }
        let w = self.obj_word(q);
        self.b.ins().store(TRUSTED, w, dst, 0);
        true
    }

    pub(super) fn fresh_target(&self, pc: usize) -> bool {
        !self.entered_since(pc) && self.alloc.fresh.get(&pc).is_some_and(|m| self.fresh_since(*m))
    }

    fn entered_since(&self, pc: usize) -> bool {
        let Some(&from) = self.alloc.from.get(&pc) else { return true };
        let inside = |e: usize| e > from && e <= pc;
        self.osr_pc.is_some_and(inside) || self.landing.as_ref().is_some_and(|ls| ls.iter().any(|&e| inside(e)))
    }
}
