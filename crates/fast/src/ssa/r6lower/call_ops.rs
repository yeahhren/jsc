// Ported from JavaScriptCore ftl/FTLLowerDFGToB3.cpp, BSD-2-Clause, Copyright Apple Inc.
use super::{helper_address, LowerDfgToB3, LowerResult, Unsupported};
use crate::ssa::r6lower::abstract_heap::{ObjectFields, TypedPointer};
use crate::ssa::r6lower::output::{rarely, unsure, usually};
use crate::ssa::ir::*;
use overture_r6::stackmap::{ConstrainedValue, StackmapGenerationParams, StackmapGenerator};
use overture_r6::{BlockId as B3Block, Reg, RegisterSet, StackSlotId, Type, ValueId, ValueRep};
use overture_engine::elems::{HOLE_BITS, HOLE_INT};
use overture_engine::gc::handle::{F_OLD, F_REMEMBERED};
use overture_engine::layout::Layout as ObjectLayout;
use overture_engine::property::T_ACC;
use overture_engine::value::{EMPTY_BITS, INT_BASE, PTR_MASK, TAG_SHIFT, T_OBJ, T_STR, T_SYM, UNDEFINED_BITS};
use overture_air::fx::HashMap;
use std::sync::Arc;

#[derive(Default)]
pub struct CallState {
    pub gen: Option<ValueId>,
    cx: Option<StackSlotId>,
    win_n: usize,
    layout: Option<ObjectLayout>,
    projections: HashMap<NodeId, Vec<ValueId>>,
    forin_slots: HashMap<NodeId, ValueId>,
}

pub fn supports(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::GetElem
            | Kind::SetElem
            | Kind::ArrayPush
            | Kind::LoadElem
            | Kind::LoadElemObj
            | Kind::GetLength
            | Kind::PushNum
            | Kind::Call { .. }
            | Kind::New(_)
            | Kind::Generic { .. }
            | Kind::Proj(_)
            | Kind::VecLoop(_)
            | Kind::HofGuard(_)
            | Kind::HofElem
            | Kind::ForInStart
            | Kind::ForInNext
            | Kind::CharCodeAt
            | Kind::FromCharCode
            | Kind::Intrinsic(_)
            | Kind::Tni(_)
    )
}

pub fn window_words(g: &Graph) -> usize {
    let mut words = 4;
    for n in &g.nodes {
        if n.dead {
            continue;
        }
        words = words.max(n.kids.len() + 1);
        match n.kind {
            Kind::Generic { pops, pushes, .. } => words = words.max(pops as usize + 1).max(pushes as usize + 1),
            Kind::VecLoop(k) => words = words.max((k & 0xff) as usize + 1),
            _ => {}
        }
    }
    words
}

fn intrinsic_of(argc: u32, site: u64) -> Option<i64> {
    if site == 0 || !(argc == 1 || argc == 2) {
        return None;
    }
    let cache = site as usize as *const overture_engine::fast::CallCache;
    let id = unsafe { std::ptr::read_volatile(std::ptr::addr_of!((*cache).intr)) } as i64;
    let unary = [1, 2, 3, 4, 5, 8, 9, 10, 11, 12, 16, 17, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55];
    let binary = [6, 7, 13, 14, 15, 60];
    if (argc == 1 && unary.contains(&id)) || (argc == 2 && binary.contains(&id)) {
        Some(id)
    } else {
        None
    }
}

fn js_call_clobbers() -> (RegisterSet, RegisterSet) {
    use overture_air::reg::{GPRInfo, RegisterSet as AirRegisterSet, FRAME_POINTER_REGISTER, STACK_POINTER_REGISTER};
    let mut late = AirRegisterSet::registers_to_save_for_c_call(AirRegisterSet::all_scalar_registers());
    late.remove(STACK_POINTER_REGISTER.into());
    late.remove(FRAME_POINTER_REGISTER.into());
    late.remove(GPRInfo::RETURN_VALUE_GPR.into());
    (RegisterSet::from_air(&AirRegisterSet::macro_clobbered_gprs()), RegisterSet::from_air(&late))
}

impl<'a, 'g> LowerDfgToB3<'a, 'g> {
    pub(super) fn lower_call_prologue(&mut self) {
        self.calls.win_n = window_words(self.graph);
        self.calls.layout = crate::layout();
        let has_generic = self.graph.nodes.iter().any(|n| !n.dead && matches!(n.kind, Kind::Generic { .. }));
        if has_generic {
            let slot = self.out.locked_stack_slot(overture_engine::fast::GEN_FRAME_SIZE);
            let base = self.out.slot_base(slot);
            let zero = self.out.int32_zero();
            let p = self.out.address(self.out.heaps.stack, base, 0);
            self.out.store8(zero, p);
            self.calls.gen = Some(base);
        }
        if self.calls.layout.is_some() {
            let starts: Vec<NodeId> = self.graph.nodes.iter().enumerate().filter(|(_, n)| !n.dead && matches!(n.kind, Kind::ForInStart)).map(|(i, _)| NodeId(i as u32)).collect();
            for st in starts {
                let slot = self.out.locked_stack_slot(16);
                let base = self.out.slot_base(slot);
                let zero = self.out.int64_zero();
                let p = self.out.address(self.out.heaps.stack, base, 0);
                self.out.store64(zero, p);
                let p = self.out.address(self.out.heaps.stack, base, 8);
                self.out.store64(zero, p);
                self.calls.forin_slots.insert(st, base);
            }
        }
    }

    fn forin_origin(&self, e: Edge) -> Option<NodeId> {
        let mut seen = std::collections::HashSet::new();
        let mut work = vec![e.node()];
        let mut found = None;
        while let Some(v) = work.pop() {
            if !seen.insert(v) {
                continue;
            }
            match self.graph.kind(v) {
                Kind::ForInStart => {
                    if found.is_some_and(|f| f != v) {
                        return None;
                    }
                    found = Some(v);
                }
                Kind::Param => {
                    let (b, i) = self.graph.blocks.iter().enumerate().find_map(|(bi, blk)| blk.params.iter().position(|&p| p == v).map(|i| (bi, i)))?;
                    for blk in &self.graph.blocks {
                        if blk.dead {
                            continue;
                        }
                        for t in blk.term.targets() {
                            if t.block.idx() == b {
                                work.push(t.args.get(i)?.node());
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        found
    }

    pub(super) fn gen_cleanup(&mut self) {
        let Some(gf) = self.calls.gen else { return };
        let p = self.out.address(self.out.heaps.stack, gf, 0);
        let live = self.out.load8_zero_ext32(p);
        let drop_frame = self.out.new_block();
        let continuation = self.out.new_block();
        self.out.branch(live, rarely(drop_frame), usually(continuation));
        self.out.append_to(drop_frame);
        self.call_operation(overture_engine::fast::ov_f_gen_drop as *const () as usize, Type::Void, &[gf]);
        self.out.jump(continuation);
        self.out.append_to(continuation);
    }

    fn object_field(&mut self, f: impl Fn(&ObjectFields) -> crate::ssa::r6lower::abstract_heap::HeapId, o: ValueId) -> TypedPointer {
        let h = self.out.heaps.field(f);
        self.out.address(h, o, 0)
    }

    fn object_at(&mut self, o: ValueId, offset: i32) -> TypedPointer {
        self.out.address(self.out.heaps.object, o, offset)
    }

    fn indexed_at(&mut self, p: ValueId) -> TypedPointer {
        self.out.address(self.out.heaps.indexed_properties, p, 0)
    }

    fn guard_or(&mut self, ok: ValueId, slow_path: B3Block) {
        let continuation = self.out.new_block();
        self.out.branch(ok, usually(continuation), rarely(slow_path));
        self.out.append_to(continuation);
    }

    fn bail_if_not(&mut self, ok: ValueId, other: B3Block) {
        let continuation = self.out.new_block();
        self.out.branch(ok, usually(continuation), unsure(other));
        self.out.append_to(continuation);
    }

    fn bail_if(&mut self, bad: ValueId, slow_path: B3Block) {
        let continuation = self.out.new_block();
        self.out.branch(bad, rarely(slow_path), usually(continuation));
        self.out.append_to(continuation);
    }

    fn feed(&mut self, value: ValueId, phi: ValueId, join: B3Block) {
        self.out.upsilon(value, phi);
        self.out.jump(join);
    }

    fn tag_is(&mut self, v: ValueId, tag: u64) -> ValueId {
        let t = self.out.l_shr_imm(v, TAG_SHIFT as i32);
        self.out.equal_imm(t, tag as i64)
    }

    fn tag_is_not(&mut self, v: ValueId, tag: u64) -> ValueId {
        let t = self.out.l_shr_imm(v, TAG_SHIFT as i32);
        self.out.not_equal_imm(t, tag as i64)
    }

    fn object_pointer(&mut self, v: ValueId) -> ValueId {
        self.out.bit_and_imm(v, PTR_MASK as i64)
    }

    fn is_unreadable_element(&mut self, w: ValueId) -> ValueId {
        let special = self.is_symbol_or_accessor(w);
        let empty = self.out.equal_imm(w, EMPTY_BITS as i64);
        self.out.bit_or(special, empty)
    }

    fn element_address(&mut self, ep: ValueId, index: ValueId, shift: i32) -> TypedPointer {
        let off = self.out.shl_imm(index, shift);
        let p = self.out.add(ep, off);
        self.indexed_at(p)
    }

    fn saturated_int64(&mut self, x: ValueId) -> ValueId {
        let wide = self.out.double_to_int64(x);
        let nan = self.out.double_not_equal_or_unordered(x, x);
        let zero = self.out.int64_zero();
        self.out.select(nan, zero, wide)
    }

    fn saturated_int32(&mut self, x: ValueId) -> ValueId {
        let narrow = self.out.double_to_int(x);
        let hi_bound = self.out.const_double(i32::MAX as f64);
        let lo_bound = self.out.const_double(i32::MIN as f64);
        let hi = self.out.double_greater_than_or_equal(x, hi_bound);
        let lo = self.out.double_less_than_or_equal(x, lo_bound);
        let nan = self.out.double_not_equal_or_unordered(x, x);
        let max = self.out.const_int32(i32::MAX);
        let min = self.out.const_int32(i32::MIN);
        let zero = self.out.int32_zero();
        let r = self.out.select(nan, zero, narrow);
        let r = self.out.select(lo, min, r);
        self.out.select(hi, max, r)
    }

    fn int32_argument(&mut self, e: Edge) -> LowerResult<ValueId> {
        if let Some(b) = self.low_boolean(e) {
            return Ok(b);
        }
        if let Some(i) = self.low_strict_int52(e) {
            return Ok(self.out.cast_to_int32(i));
        }
        let x = self.low_double(e)?;
        Ok(self.saturated_int32(x))
    }

    fn box_int32(&mut self, x: ValueId) -> ValueId {
        let w = self.out.z_ext32(x);
        self.out.bit_or_imm(w, INT_BASE as i64)
    }

    fn element_head(&mut self, a: ValueId, k: ValueId, ki: Option<ValueId>, slow_path: B3Block) -> (ValueId, ValueId, ValueId, ValueId) {
        let is_object = self.tag_is(a, T_OBJ);
        self.guard_or(is_object, slow_path);
        let o = self.object_pointer(a);
        let p = self.object_field(|f| f.plain, o);
        let plain = self.out.load8_zero_ext32(p);
        self.guard_or(plain, slow_path);
        let ii = match ki {
            Some(i) => i,
            None => {
                let is_num = self.is_number(k);
                self.guard_or(is_num, slow_path);
                let x = self.unbox_double(k);
                let ii = self.out.double_to_int64(x);
                let back = self.out.int_to_double(ii);
                let exact = self.out.double_equal(back, x);
                self.guard_or(exact, slow_path);
                ii
            }
        };
        let p = self.object_field(|f| f.elems_len, o);
        let len = self.out.load64(p);
        let in_bounds = self.out.below(ii, len);
        self.guard_or(in_bounds, slow_path);
        let p = self.object_field(|f| f.elems_ptr, o);
        let ep = self.out.load64(p);
        let p = self.object_field(|f| f.elems_kind, o);
        let kind = self.out.load8_zero_ext32(p);
        (o, ii, ep, kind)
    }

    fn element_fast_path(&mut self, a: ValueId, k: ValueId, ki: Option<ValueId>, slow_path: B3Block, phi: ValueId, join: B3Block) {
        let (_, ii, ep, kind) = self.element_head(a, k, ki, slow_path);
        let contiguous = self.out.new_block();
        let not_contiguous = self.out.new_block();
        self.out.branch(kind, unsure(not_contiguous), unsure(contiguous));
        self.out.append_to(contiguous);
        let p = self.element_address(ep, ii, 3);
        let w = self.out.load64(p);
        let is_object = self.tag_is(w, T_OBJ);
        let object_case = self.out.new_block();
        let check_case = self.out.new_block();
        self.out.branch(is_object, unsure(object_case), unsure(check_case));
        self.out.append_to(object_case);
        self.feed(w, phi, join);
        self.out.append_to(check_case);
        let bad = self.is_unreadable_element(w);
        self.bail_if(bad, slow_path);
        self.feed(w, phi, join);
        self.out.append_to(not_contiguous);
        let is_double = self.out.equal_imm(kind, 1);
        let double_case = self.out.new_block();
        let other_case = self.out.new_block();
        self.out.branch(is_double, unsure(double_case), unsure(other_case));
        self.out.append_to(double_case);
        let p = self.element_address(ep, ii, 3);
        let w = self.out.load64(p);
        let hole = self.out.equal_imm(w, HOLE_BITS as i64);
        self.bail_if(hole, slow_path);
        self.feed(w, phi, join);
        self.out.append_to(other_case);
        let is_int32 = self.out.equal_imm(kind, 3);
        self.guard_or(is_int32, slow_path);
        let p = self.element_address(ep, ii, 2);
        let xi = self.out.load32(p);
        let hole = self.out.equal_imm(xi, HOLE_INT as i64);
        self.bail_if(hole, slow_path);
        let xf = self.out.int_to_double(xi);
        let xw = self.box_double(xf);
        self.feed(xw, phi, join);
    }

    pub(super) fn compile_get_by_val(&mut self, n: NodeId, node: &Node) -> LowerResult<()> {
        let a = self.low_js_value(node.kids[0])?;
        let k = self.low_js_value(node.kids[1])?;
        let ki = self.low_strict_int52(node.kids[1]);
        let phi = self.out.detached_phi(Type::Int64);
        let join = self.out.new_block();
        let slow_path = self.out.new_block();
        let kty = self.graph.ty(node.kids[1].node());
        let maybe_string = ki.is_none() && !(kty.within(SpecType::NUMBER) && !kty.is_none());
        match self.calls.layout {
            Some(_) => {
                if maybe_string {
                    let elements = self.out.new_block();
                    self.string_key_get(a, k, phi, join, elements, slow_path)?;
                    self.out.append_to(elements);
                }
                self.element_fast_path(a, k, ki, slow_path, phi, join)
            }
            None => self.out.jump(slow_path),
        }
        self.out.append_to(slow_path);
        self.store_window(&[a, k], 0);
        let st = self.call_helper("ov_f_getelem_ic", &[self.vm, self.win, self.exc])?.unwrap();
        let failed = self.out.not_zero32(st);
        self.check_status(failed, n, Some((0, 2)))?;
        let r = self.load_window(0);
        self.feed(r, phi, join);
        self.out.append_to(join);
        self.out.insert(phi);
        self.set_js_value(n, phi);
        Ok(())
    }

    pub(super) fn compile_put_by_val(&mut self, n: NodeId, node: &Node) -> LowerResult<()> {
        let a = self.low_js_value(node.kids[0])?;
        let k = self.low_js_value(node.kids[1])?;
        let v = self.low_js_value(node.kids[2])?;
        let ki = self.low_strict_int52(node.kids[1]);
        let vty = self.graph.ty(node.kids[2].node());
        let phi = self.out.detached_phi(Type::Int64);
        let join = self.out.new_block();
        let slow_path = self.out.new_block();
        if let Some(l) = self.calls.layout {
            let kty = self.graph.ty(node.kids[1].node());
            if ki.is_none() && !(kty.within(SpecType::NUMBER) && !kty.is_none()) {
                let plain_value = vty.within(SpecType(SpecType::NUMBER.0 | SpecType::BOOL.0 | SpecType::OTHER.0)) && !vty.is_none();
                let elements = self.out.new_block();
                self.string_key_put(a, k, v, plain_value, phi, join, elements, slow_path)?;
                self.out.append_to(elements);
            }
            let (o, ii, ep, kind) = self.element_head(a, k, ki, slow_path);
            let el = self.element_address(ep, ii, 3);
            let contiguous = self.out.new_block();
            let not_contiguous = self.out.new_block();
            self.out.branch(kind, unsure(not_contiguous), unsure(contiguous));
            self.out.append_to(contiguous);
            let old = self.out.load64(el);
            let empty = self.out.equal_imm(old, EMPTY_BITS as i64);
            self.bail_if(empty, slow_path);
            let plain = SpecType(SpecType::NUMBER.0 | SpecType::BOOL.0 | SpecType::OTHER.0);
            if !(vty.within(plain) && !vty.is_none()) {
                let p = self.object_at(o, -12);
                let flags = self.out.load8_zero_ext32(p);
                let tracked = self.out.bit_and_imm(flags, (F_OLD | F_REMEMBERED) as i64);
                let barrier = self.out.new_block();
                let done = self.out.new_block();
                self.out.branch(tracked, rarely(barrier), usually(done));
                self.out.append_to(barrier);
                self.call_helper("ov_f_barrier", &[o])?;
                self.out.jump(done);
                self.out.append_to(done);
                let i32v = self.out.cast_to_int32(ii);
                let p = self.object_at(o, l.elems_lo as i32);
                let lo = self.out.load32(p);
                let lower = self.out.below(lo, i32v);
                let m = self.out.select(lower, lo, i32v);
                self.out.store32(m, p);
            }
            self.out.store64(v, el);
            self.feed(v, phi, join);
            self.out.append_to(not_contiguous);
            let is_double = self.out.equal_imm(kind, 1);
            self.guard_or(is_double, slow_path);
            let is_num = self.is_number(v);
            self.guard_or(is_num, slow_path);
            let old = self.out.load64(el);
            let hole = self.out.equal_imm(old, HOLE_BITS as i64);
            self.bail_if(hole, slow_path);
            let value_hole = self.out.equal_imm(v, HOLE_BITS as i64);
            self.bail_if(value_hole, slow_path);
            self.out.store64(v, el);
            self.feed(v, phi, join);
        } else {
            self.out.jump(slow_path);
        }
        self.out.append_to(slow_path);
        self.store_window(&[a, k, v], 0);
        let st = self.call_helper("ov_f_setelem_ic", &[self.vm, self.ctx, self.win, self.exc])?.unwrap();
        let failed = self.out.not_zero32(st);
        self.check_status(failed, n, Some((0, 3)))?;
        let r = self.load_window(0);
        self.feed(r, phi, join);
        self.out.append_to(join);
        self.out.insert(phi);
        self.set_js_value(n, phi);
        Ok(())
    }

    pub(super) fn compile_array_push(&mut self, _n: NodeId, node: &Node) -> LowerResult<()> {
        self.put_window(&node.kids, 0)?;
        self.call_helper("ov_f_arraypush", &[self.vm, self.win])?;
        Ok(())
    }

    fn speculate_object(&mut self, e: Edge, a: ValueId) -> LowerResult<ValueId> {
        let t = self.graph.ty(e.node());
        if !(t.within(SpecType::OBJECT) && !t.is_none()) {
            let not_object = self.tag_is_not(a, T_OBJ);
            self.speculate(not_object)?;
        }
        Ok(self.object_pointer(a))
    }

    pub(super) fn compile_load_elem(&mut self, n: NodeId, node: &Node, object_result: bool) -> LowerResult<()> {
        self.object_layout()?;
        let (oe, ke) = (node.kids[0], node.kids[1]);
        let a = self.low_js_value(oe)?;
        let index = match self.low_strict_int52(ke) {
            Some(i) => i,
            None => {
                let x = self.low_double(ke)?;
                let ii = self.out.double_to_int64(x);
                let back = self.out.int_to_double(ii);
                let inexact = self.out.double_not_equal_or_unordered(back, x);
                self.speculate(inexact)?;
                ii
            }
        };
        let not_object = self.tag_is_not(a, T_OBJ);
        self.speculate(not_object)?;
        let o = self.object_pointer(a);
        let p = self.object_field(|f| f.plain, o);
        let plain = self.out.load8_zero_ext32(p);
        let not_plain = self.out.is_zero32(plain);
        self.speculate(not_plain)?;
        let p = self.object_field(|f| f.elems_len, o);
        let len = self.out.load64(p);
        let out_of_bounds = self.out.above_or_equal(index, len);
        self.speculate(out_of_bounds)?;
        let p = self.object_field(|f| f.elems_ptr, o);
        let ep = self.out.load64(p);
        let p = self.object_field(|f| f.elems_kind, o);
        let kind = self.out.load8_zero_ext32(p);
        if object_result {
            let not_contiguous = self.out.not_zero32(kind);
            self.speculate(not_contiguous)?;
            let p = self.element_address(ep, index, 3);
            let w = self.out.load64(p);
            let not_cell = self.tag_is_not(w, T_OBJ);
            self.speculate(not_cell)?;
            self.set_js_value(n, w);
            return Ok(());
        }
        let phi = self.out.detached_phi(Type::Int64);
        let join = self.out.new_block();
        let contiguous = self.out.new_block();
        let not_contiguous = self.out.new_block();
        self.out.branch(kind, unsure(not_contiguous), unsure(contiguous));
        self.out.append_to(contiguous);
        let p = self.element_address(ep, index, 3);
        let w = self.out.load64(p);
        let is_num = self.is_number(w);
        let number_case = self.out.new_block();
        let check_case = self.out.new_block();
        self.out.branch(is_num, usually(number_case), unsure(check_case));
        self.out.append_to(number_case);
        self.feed(w, phi, join);
        self.out.append_to(check_case);
        let bad = self.is_unreadable_element(w);
        self.speculate(bad)?;
        self.feed(w, phi, join);
        self.out.append_to(not_contiguous);
        let is_double = self.out.equal_imm(kind, 1);
        let double_case = self.out.new_block();
        let int_case = self.out.new_block();
        self.out.branch(is_double, unsure(double_case), unsure(int_case));
        self.out.append_to(double_case);
        let p = self.element_address(ep, index, 3);
        let w = self.out.load64(p);
        let hole = self.out.equal_imm(w, HOLE_BITS as i64);
        self.speculate(hole)?;
        self.feed(w, phi, join);
        self.out.append_to(int_case);
        let not_int32 = self.out.not_equal_imm(kind, 3);
        self.speculate(not_int32)?;
        let p = self.element_address(ep, index, 2);
        let xi = self.out.load32(p);
        let hole = self.out.equal_imm(xi, HOLE_INT as i64);
        self.speculate(hole)?;
        let xf = self.out.int_to_double(xi);
        let xw = self.box_double(xf);
        self.feed(xw, phi, join);
        self.out.append_to(join);
        self.out.insert(phi);
        self.set_js_value(n, phi);
        Ok(())
    }

    pub(super) fn compile_get_array_length(&mut self, n: NodeId, node: &Node) -> LowerResult<()> {
        self.object_layout()?;
        let a = self.low_js_value(node.kids[0])?;
        let word = self.out.detached_phi(Type::Int64);
        let length = self.out.detached_phi(Type::Int64);
        let join = self.out.new_block();
        let object_case = self.out.new_block();
        let other_case = self.out.new_block();
        let is_object = self.tag_is(a, T_OBJ);
        self.out.branch(is_object, usually(object_case), unsure(other_case));
        self.out.append_to(other_case);
        let not_string = self.tag_is_not(a, T_STR);
        self.speculate(not_string)?;
        let sp = self.object_pointer(a);
        let p = self.out.address(self.out.heaps.string_data, sp, overture_engine::string::LEN_OFF);
        let len = self.out.load32(p);
        let li = self.out.z_ext32(len);
        let lf = self.out.int_to_double(li);
        let lw = self.box_double(lf);
        self.out.upsilon(lw, word);
        self.out.upsilon(li, length);
        self.out.jump(join);
        self.out.append_to(object_case);
        let o = self.object_pointer(a);
        let p = self.object_field(|f| f.array, o);
        let is_array = self.out.load8_zero_ext32(p);
        let not_array = self.out.is_zero32(is_array);
        self.speculate(not_array)?;
        let p = self.object_field(|f| f.dict, o);
        let dict = self.out.load64(p);
        let is_dict = self.out.not_zero64(dict);
        self.speculate(is_dict)?;
        let p = self.object_field(|f| f.vals_ptr, o);
        let vp = self.out.load64(p);
        let p = self.out.address(self.out.heaps.properties, vp, 0);
        let w = self.out.load64(p);
        let x = self.unbox_double(w);
        let li = self.out.double_to_int64(x);
        self.out.upsilon(w, word);
        self.out.upsilon(li, length);
        self.out.jump(join);
        self.out.append_to(join);
        self.out.insert(word);
        self.out.insert(length);
        self.set_js_value(n, word);
        self.set_strict_int52(n, length);
        Ok(())
    }

    pub(super) fn compile_push_num(&mut self, n: NodeId, node: &Node) -> LowerResult<()> {
        let l = self.object_layout()?;
        let (e, xe) = (node.kids[0], node.kids[1]);
        let a = self.low_js_value(e)?;
        let xw = self.low_js_value(xe)?;
        let (xi, int_ok) = match self.low_strict_int52(xe) {
            Some(s) => {
                let xi = self.out.cast_to_int32(s);
                let back = self.out.s_ext32(xi);
                let exact = self.out.equal(back, s);
                let not_hole = self.out.not_equal_imm(xi, i32::MIN as i64);
                (xi, self.out.bit_and(exact, not_hole))
            }
            None => {
                let x = self.low_double(xe)?;
                let xi = self.out.double_to_int(x);
                let back = self.out.int_to_double(xi);
                let exact = self.out.double_equal(back, x);
                let not_hole = self.out.not_equal_imm(xi, i32::MIN as i64);
                let bits = self.box_double(x);
                let not_negative_zero = self.out.not_equal_imm(bits, i64::MIN);
                let ok = self.out.bit_and(exact, not_hole);
                (xi, self.out.bit_and(ok, not_negative_zero))
            }
        };
        let o = self.speculate_object(e, a)?;
        let p = self.object_field(|f| f.array, o);
        let is_array = self.out.load8_zero_ext32(p);
        let p = self.object_field(|f| f.extensible, o);
        let extensible = self.out.load8_zero_ext32(p);
        let p = self.object_field(|f| f.dict, o);
        let dict = self.out.load64(p);
        let p = self.object_field(|f| f.has_ro, o);
        let read_only = self.out.load8_zero_ext32(p);
        let p = self.object_field(|f| f.elems_kind, o);
        let kind = self.out.load8_zero_ext32(p);
        let not_array = self.out.is_zero32(is_array);
        let not_extensible = self.out.is_zero32(extensible);
        let is_dict = self.out.not_zero64(dict);
        let has_read_only = self.out.not_zero32(read_only);
        let boolean_kind = self.out.equal_imm(kind, 2);
        let f1 = self.out.bit_or(not_array, not_extensible);
        let f2 = self.out.bit_or(is_dict, has_read_only);
        let f3 = self.out.bit_or(f1, f2);
        let bad_shape = self.out.bit_or(f3, boolean_kind);
        self.speculate(bad_shape)?;
        let p = self.object_field(|f| f.vals_ptr, o);
        let vp = self.out.load64(p);
        let length_pointer = self.out.address(self.out.heaps.properties, vp, 0);
        let length_word = self.out.load64(length_pointer);
        let p = self.object_field(|f| f.elems_len, o);
        let elen = self.out.load64(p);
        let not_num = self.is_not_number(length_word);
        let lenf = self.out.int_to_double(elen);
        let lf = self.unbox_double(length_word);
        let differ = self.out.double_not_equal_or_unordered(lenf, lf);
        let bad_length = self.out.bit_or(not_num, differ);
        self.speculate(bad_length)?;
        let phi = self.out.detached_phi(Type::Int64);
        let join = self.out.new_block();
        let fast = self.out.new_block();
        let grow = self.out.new_block();
        let p = self.object_field(|f| f.elems_cap, o);
        let ecap = self.out.load64(p);
        let room = self.out.below(elen, ecap);
        self.out.branch(room, usually(fast), rarely(grow));
        self.out.append_to(fast);
        let p = self.object_field(|f| f.elems_ptr, o);
        let ep = self.out.load64(p);
        let store_word = self.out.new_block();
        let not_double = self.out.new_block();
        let int_case = self.out.new_block();
        let int_store = self.out.new_block();
        let stored = self.out.new_block();
        let is_double = self.out.equal_imm(kind, 1);
        self.out.branch(is_double, unsure(store_word), unsure(not_double));
        self.out.append_to(not_double);
        let is_int32 = self.out.equal_imm(kind, 3);
        self.out.branch(is_int32, unsure(int_case), unsure(store_word));
        self.out.append_to(int_case);
        self.out.branch(int_ok, usually(int_store), rarely(grow));
        self.out.append_to(int_store);
        let p = self.element_address(ep, elen, 2);
        self.out.store32(xi, p);
        self.out.jump(stored);
        self.out.append_to(store_word);
        let p = self.element_address(ep, elen, 3);
        self.out.store64(xw, p);
        self.out.jump(stored);
        self.out.append_to(stored);
        let new_length = self.out.add_imm(elen, 1);
        let p = self.object_field(|f| f.elems_len, o);
        self.out.store64(new_length, p);
        let n1 = self.out.int_to_double(new_length);
        self.out.store_double(n1, length_pointer);
        let n1w = self.box_double(n1);
        self.feed(n1w, phi, join);
        self.out.append_to(grow);
        self.store_window(&[a, xw], 0);
        self.call_helper("ov_f_arraypush", &[self.vm, self.win])?;
        let o2 = self.object_pointer(a);
        let p = self.object_at(o2, l.vals_ptr as i32);
        let vp2 = self.out.load64(p);
        let p = self.out.address(self.out.heaps.properties, vp2, 0);
        let n2 = self.out.load64(p);
        self.feed(n2, phi, join);
        self.out.append_to(join);
        self.out.insert(phi);
        self.set_js_value(n, phi);
        Ok(())
    }

    fn js_call(&mut self, callee: ValueId, args: &[ValueId]) -> ValueId {
        use crate::r6emit::cl::frontend::{arg_locations, ArgLoc};
        use crate::r6emit::cl::ir::types as clt;
        let tys = [clt::I64, clt::I64, clt::I64, clt::I32, clt::I64];
        let locs = arg_locations(&tys);
        let ret = Reg::gpr(overture_air::reg::GPRInfo::RETURN_VALUE_GPR.0);
        let patchpoint = self.out.patchpoint(Type::Int32);
        self.out.proc.append_stackmap_child(patchpoint, ConstrainedValue::new(callee, ValueRep::reg(ret)));
        for (loc, &a) in locs.into_iter().zip(args) {
            let rep = match loc {
                ArgLoc::Gpr(r) => ValueRep::reg(Reg::gpr(r)),
                ArgLoc::Fpr(r) => ValueRep::reg(Reg::fpr(r)),
                ArgLoc::Stack(off) => ValueRep::stack_argument((off - 16) as i64),
            };
            self.out.proc.append_stackmap_child(patchpoint, ConstrainedValue::new(a, rep));
        }
        let (early, late) = js_call_clobbers();
        let generator: StackmapGenerator = Arc::new(|jit: &mut dyn overture_air::masm::MacroAssembler, params: &mut StackmapGenerationParams<'_>| {
            let target = params.get(1).get_reg().to_air().gpr();
            jit.call_reg(target);
        });
        let sm = self.out.proc.value_mut(patchpoint).stackmap_mut().unwrap();
        sm.clobber(&early);
        sm.clobber_late(&late);
        sm.patchpoint.as_mut().unwrap().result_constraints = vec![ValueRep::reg(ret)];
        sm.generator = Some(generator);
        patchpoint
    }

    fn call_frame_slot(&mut self) -> ValueId {
        let slot = match self.calls.cx {
            Some(s) => s,
            None => {
                let s = self.out.locked_stack_slot(48);
                self.calls.cx = Some(s);
                s
            }
        };
        self.out.slot_base(slot)
    }

    pub(super) fn compile_call_or_construct(&mut self, n: NodeId, node: &Node, argc: u32, site: u64) -> LowerResult<()> {
        if let Some(id) = intrinsic_of(argc, site) {
            return self.compile_intrinsic_call(n, node, argc, site, id);
        }
        use overture_engine::fast::{CC_CODE, CC_ENV, CC_FF, CC_OBJ, CC_REALM, FC_CTOR, FC_FAST, FK_CLOSURE, FK_CODE, FK_ENV, FK_REALM, VM_DEPTH, VM_MAX_DEPTH, VM_REALM};
        let mut values = Vec::with_capacity(node.kids.len());
        for e in &node.kids {
            values.push(self.low_js_value(*e)?);
        }
        self.store_window(&values, 0);
        let f = values[0];
        let ac = self.out.const_int32(argc as i32);
        let cache = self.out.const_int_ptr(site as usize);
        let status = self.out.detached_phi(Type::Int32);
        let continuation = self.out.new_block();
        let slow_path = self.out.new_block();
        if site != 0 {
            let ic = self.out.heaps.inline_caches;
            let vmh = self.out.heaps.vm;
            let is_object = self.tag_is(f, T_OBJ);
            self.guard_or(is_object, slow_path);
            let p = self.out.address(ic, cache, CC_OBJ);
            let cached = self.out.load64(p);
            let same = self.out.equal(f, cached);
            let p = self.out.address(vmh, self.vm, VM_REALM);
            let realm = self.out.load32(p);
            let p = self.out.address(ic, cache, CC_REALM);
            let cached_realm = self.out.load32(p);
            let same_realm = self.out.equal(realm, cached_realm);
            let hit = self.out.bit_and(same, same_realm);
            let code_phi = self.out.detached_phi(Type::Int64);
            let env_phi = self.out.detached_phi(Type::Int64);
            let ff_phi = self.out.detached_phi(Type::Int64);
            let go = self.out.new_block();
            let mono = self.out.new_block();
            let link = crate::layout().filter(|l| l.fn_box != 0 && overture_base::options().opt_call_link);
            let alt = if link.is_some() { self.out.new_block() } else { slow_path };
            self.out.branch(hit, usually(mono), unsure(alt));
            self.out.append_to(mono);
            let p = self.out.address(ic, cache, CC_CODE);
            let code = self.out.load64(p);
            let p = self.out.address(ic, cache, CC_ENV);
            let env = self.out.load64(p);
            let p = self.out.address(ic, cache, CC_FF);
            let ff = self.out.load64(p);
            self.out.upsilon(code, code_phi);
            self.out.upsilon(env, env_phi);
            self.out.upsilon(ff, ff_phi);
            self.out.jump(go);
            if let Some(l) = link {
                self.out.append_to(alt);
                let o = self.object_pointer(f);
                let p = self.out.address(self.out.heaps.object, o, l.fn_cls as i32);
                let class = self.out.load8_zero_ext32(p);
                let is_fn = self.out.equal_imm(class, l.fn_tag as i64);
                self.guard_or(is_fn, slow_path);
                let p = self.out.address(self.out.heaps.object, o, l.fn_box as i32);
                let boxed = self.out.load64(p);
                let k = self.out.bit_and_imm(boxed, -2);
                let p = self.out.address(ic, k, 0);
                let fk = self.out.load8_zero_ext32(p);
                let is_closure = self.out.equal_imm(fk, FK_CLOSURE as i64);
                self.guard_or(is_closure, slow_path);
                let p = self.out.address(ic, k, FK_REALM);
                let fn_realm = self.out.load32(p);
                let local = self.out.equal(fn_realm, realm);
                let p = self.out.address(ic, k, FK_CODE);
                let rc = self.out.load64(p);
                let code = self.out.add_imm(rc, l.rc_val as i64);
                let p = self.out.address(ic, code, FC_FAST);
                let ff = self.out.load64(p);
                let p = self.out.address(ic, code, FC_CTOR);
                let ctor = self.out.load8_zero_ext32(p);
                let has_fast = self.out.not_zero64(ff);
                let plain = self.out.is_zero32(ctor);
                let ok = self.out.bit_and(local, has_fast);
                let ok = self.out.bit_and(ok, plain);
                self.guard_or(ok, slow_path);
                let env = self.out.add_imm(k, FK_ENV as i64);
                self.out.upsilon(code, code_phi);
                self.out.upsilon(env, env_phi);
                self.out.upsilon(ff, ff_phi);
                self.out.jump(go);
            }
            self.out.append_to(go);
            let code = self.out.insert(code_phi);
            let env = self.out.insert(env_phi);
            let ff = self.out.insert(ff_phi);
            let depth_pointer = self.out.address(vmh, self.vm, VM_DEPTH);
            let depth = self.out.load64(depth_pointer);
            let p = self.out.address(vmh, self.vm, VM_MAX_DEPTH);
            let max = self.out.load64(p);
            let room = self.out.below(depth, max);
            self.guard_or(room, slow_path);
            let d1 = self.out.add_imm(depth, 1);
            self.out.store64(d1, depth_pointer);
            let cx = self.call_frame_slot();
            let stack = self.out.heaps.stack;
            let p = self.out.address(stack, cx, 40);
            self.out.store64(f, p);
            let q = self.out.address(stack, cx, 0);
            self.out.store64(code, q);
            let q = self.out.address(stack, cx, 8);
            self.out.store64(env, q);
            let this = self.window(1);
            let q = self.out.address(stack, cx, 16);
            self.out.store64(this, q);
            let keep = self.out.add_imm(cx, 40);
            let q = self.out.address(stack, cx, 24);
            self.out.store64(keep, q);
            let zero = self.out.int64_zero();
            let q = self.out.address(stack, cx, 32);
            self.out.store64(zero, q);
            let args = self.window(2);
            let st = self.js_call(ff, &[self.vm, cx, args, ac, self.win]);
            self.out.store64(depth, depth_pointer);
            let good = self.out.new_block();
            let bad = self.out.new_block();
            self.out.branch(st, rarely(bad), usually(good));
            self.out.append_to(bad);
            let r = self.load_window(0);
            let p = self.out.address(self.out.heaps.stack, self.exc, 0);
            self.out.store64(r, p);
            let w0 = self.window_pointer(0);
            self.out.store64(f, w0);
            let one = self.out.int32_one();
            self.feed(one, status, continuation);
            self.out.append_to(good);
            let zero = self.out.int32_zero();
            self.feed(zero, status, continuation);
        } else {
            self.out.jump(slow_path);
        }
        self.out.append_to(slow_path);
        if site != 0 {
            use overture_engine::fast::{CC_NCTX, CC_NFAST, CC_NOBJ};
            let ic = self.out.heaps.inline_caches;
            let generic = self.out.new_block();
            let is_object = self.tag_is(f, T_OBJ);
            self.bail_if_not(is_object, generic);
            let p = self.out.address(ic, cache, CC_NOBJ);
            let native = self.out.load64(p);
            let same = self.out.equal(f, native);
            self.bail_if_not(same, generic);
            let p = self.out.address(ic, cache, CC_NFAST);
            let nf = self.out.load64(p);
            let has = self.out.not_zero64(nf);
            self.bail_if_not(has, generic);
            let p = self.out.address(ic, cache, CC_NCTX);
            let nctx = self.out.load64(p);
            let this = self.window(1);
            let args = self.window(2);
            let st = self.out.call(Type::Int32, nf, &[self.vm, this, args, ac, self.win, nctx]);
            let handled = self.out.new_block();
            let nonzero = self.out.new_block();
            let thrown = self.out.new_block();
            self.out.branch(st, unsure(nonzero), usually(handled));
            self.out.append_to(handled);
            let zero = self.out.int32_zero();
            self.feed(zero, status, continuation);
            self.out.append_to(nonzero);
            let is_throw = self.out.equal_imm(st, 1);
            self.out.branch(is_throw, rarely(thrown), unsure(generic));
            self.out.append_to(thrown);
            let r = self.load_window(0);
            let p = self.out.address(self.out.heaps.stack, self.exc, 0);
            self.out.store64(r, p);
            let w0 = self.window_pointer(0);
            self.out.store64(f, w0);
            let one = self.out.int32_one();
            self.feed(one, status, continuation);
            self.out.append_to(generic);
        }
        let st = self.call_helper("ov_f_call_cached", &[self.vm, ac, self.win, self.exc, cache])?.unwrap();
        self.feed(st, status, continuation);
        self.out.append_to(continuation);
        self.out.insert(status);
        let failed = self.out.not_zero32(status);
        self.check_status(failed, n, Some((0, values.len())))?;
        let r = self.load_window(0);
        self.set_js_value(n, r);
        Ok(())
    }

    fn compile_intrinsic_call(&mut self, n: NodeId, node: &Node, argc: u32, site: u64, id: i64) -> LowerResult<()> {
        use overture_engine::fast::{CC_INTR, CC_NOBJ};
        let mut values = Vec::with_capacity(node.kids.len());
        for e in &node.kids {
            values.push(self.low_js_value(*e)?);
        }
        let f = values[0];
        let cache = self.out.const_int_ptr(site as usize);
        let phi = self.out.detached_phi(Type::Int64);
        let join = self.out.new_block();
        let slow_path = self.out.new_block();
        let ic = self.out.heaps.inline_caches;
        let is_object = self.tag_is(f, T_OBJ);
        self.guard_or(is_object, slow_path);
        let p = self.out.address(ic, cache, CC_NOBJ);
        let native = self.out.load64(p);
        let same = self.out.equal(f, native);
        self.guard_or(same, slow_path);
        let p = self.out.address(ic, cache, CC_INTR);
        let intr = self.out.load32(p);
        let is = self.out.equal_imm(intr, id);
        self.guard_or(is, slow_path);
        let mut xs = Vec::with_capacity(argc as usize);
        for k in 0..argc as usize {
            let v = values[2 + k];
            let is_num = self.is_number(v);
            self.guard_or(is_num, slow_path);
            xs.push(self.unbox_double(v));
        }
        let r = self.compile_arith_math(id, xs[0], xs.get(1).copied())?;
        let rb = self.box_double(r);
        let rb = self.purify_nan(rb);
        self.feed(rb, phi, join);
        self.out.append_to(slow_path);
        self.store_window(&values, 0);
        let ac = self.out.const_int32(argc as i32);
        let st = self.call_helper("ov_f_call_cached", &[self.vm, ac, self.win, self.exc, cache])?.unwrap();
        let failed = self.out.not_zero32(st);
        self.check_status(failed, n, Some((0, values.len())))?;
        let r = self.load_window(0);
        self.feed(r, phi, join);
        self.out.append_to(join);
        self.out.insert(phi);
        self.set_js_value(n, phi);
        Ok(())
    }

    pub(super) fn compile_construct(&mut self, n: NodeId, node: &Node, argc: u32) -> LowerResult<()> {
        self.put_window(&node.kids, 0)?;
        let ac = self.out.const_int32(argc as i32);
        let st = self.call_helper("ov_f_new", &[self.vm, ac, self.win, self.exc])?.unwrap();
        let failed = self.out.not_zero32(st);
        self.check_status(failed, n, Some((0, node.kids.len())))?;
        let r = self.load_window(0);
        self.set_js_value(n, r);
        Ok(())
    }

    pub(super) fn compile_generic(&mut self, n: NodeId, node: &Node, pc: u32, pops: u8, pushes: u8) -> LowerResult<()> {
        let gf = self.calls.gen.ok_or_else(|| Unsupported("generic frame missing".into()))?;
        self.put_window(&node.kids, 0)?;
        let win_n = self.calls.win_n;
        let depth = self.out.const_int32(pops as i32);
        let cap = self.out.const_int32(win_n as i32);
        let pcv = self.out.const_int32(pc as i32);
        let st = self.call_helper("ov_f_op", &[self.vm, self.ctx, gf, self.win, depth, cap, pcv, self.exc])?.unwrap();
        let failed = self.out.not_zero32(st);
        self.check_status(failed, n, Some((0, win_n)))?;
        let mut outs = Vec::with_capacity(pushes as usize);
        for i in 0..pushes as usize {
            outs.push(self.load_window(i));
        }
        if pushes == 1 {
            self.set_js_value(n, outs[0]);
        }
        self.calls.projections.insert(n, outs);
        Ok(())
    }

    pub(super) fn compile_proj(&mut self, n: NodeId, node: &Node, i: u8) -> LowerResult<()> {
        let parent = node.kids[0].node();
        let values = self.calls.projections.get(&parent).ok_or_else(|| Unsupported(format!("v{} projects an unlowered tuple", n.0)))?;
        let index = if matches!(self.graph.kind(parent), Kind::HofElem | Kind::ForInNext) { 0 } else { i as usize };
        let v = *values.get(index).ok_or_else(|| Unsupported(format!("v{} projects past the tuple", n.0)))?;
        self.set_js_value(n, v);
        Ok(())
    }

    fn projection_count(&self, n: NodeId, block: BlockId) -> usize {
        let mut count = 0;
        for &m in &self.graph.block(block).insts {
            let mn = self.graph.node(m);
            if mn.dead || mn.kids.first().map(|e| e.node()) != Some(n) {
                continue;
            }
            if let Kind::Proj(i) = mn.kind {
                count = count.max(i as usize + 1);
            }
        }
        count
    }

    pub(super) fn compile_vec_loop(&mut self, n: NodeId, node: &Node, k: u32) -> LowerResult<()> {
        self.put_window(&node.kids, 0)?;
        let kc = self.out.const_int32(k as i32);
        let st = self.call_helper("ov_f_vecloop", &[self.vm, self.ctx, kc, self.win, self.exc])?.unwrap();
        let count = self.projection_count(n, node.block);
        let mut outs = Vec::with_capacity(count);
        for i in 0..count {
            outs.push(self.load_window(i));
        }
        self.calls.projections.insert(n, outs);
        let ok = self.out.is_zero32(st);
        self.set_boolean(n, ok);
        Ok(())
    }

    pub(super) fn compile_forin_start(&mut self, n: NodeId, node: &Node) -> LowerResult<()> {
        let v = self.low_js_value(node.kids[0])?;
        self.store_window(&[v], 0);
        let st = self.call_helper("ov_f_forin_start", &[self.vm, self.win, self.exc])?.unwrap();
        let failed = self.out.not_zero32(st);
        self.check_status(failed, n, Some((0, 1)))?;
        let r = self.load_window(0);
        if let Some(&slot) = self.calls.forin_slots.get(&n) {
            let sp = self.call_operation(overture_engine::fast::ov_f_forin_state as *const () as usize, Type::Int64, &[self.win]);
            let stack = self.out.heaps.stack;
            let p = self.out.address(stack, slot, 0);
            self.out.store64(r, p);
            let p = self.out.address(stack, slot, 8);
            self.out.store64(sp, p);
        }
        self.set_js_value(n, r);
        Ok(())
    }

    pub(super) fn compile_forin_next(&mut self, n: NodeId, node: &Node) -> LowerResult<()> {
        use overture_engine::fast::{FI_HSHAPE, FI_INDEX, FI_KEYS, FI_LEN, FI_OBJ, FI_SHAPE, VM_FORIN_HINT};
        let v = self.low_js_value(node.kids[0])?;
        let slot = self.forin_origin(node.kids[0]).and_then(|o| self.calls.forin_slots.get(&o).copied());
        let key_phi = self.out.detached_phi(Type::Int64);
        let ok_phi = self.out.detached_phi(Type::Int32);
        let continuation = self.out.new_block();
        let slow_path = self.out.new_block();
        if let (Some(slot), Some(l)) = (slot, self.calls.layout) {
            let stack = self.out.heaps.stack;
            let ic = self.out.heaps.inline_caches;
            let p = self.out.address(stack, slot, 0);
            let owner = self.out.load64(p);
            let p = self.out.address(stack, slot, 8);
            let sp = self.out.load64(p);
            let mine = self.out.equal(owner, v);
            let live = self.out.not_zero64(sp);
            let ok = self.out.bit_and(mine, live);
            self.guard_or(ok, slow_path);
            let p = self.out.address(ic, sp, FI_INDEX);
            let idx = self.out.load64(p);
            let p = self.out.address(ic, sp, FI_LEN);
            let len = self.out.load64(p);
            let more = self.out.below(idx, len);
            self.guard_or(more, slow_path);
            let p = self.out.address(ic, sp, FI_OBJ);
            let ow = self.out.load64(p);
            let o = self.object_pointer(ow);
            let p = self.object_field(|f| f.shape, o);
            let sh = self.out.load64(p);
            let p = self.out.address(ic, sp, FI_SHAPE);
            let want = self.out.load64(p);
            let same = self.out.equal(sh, want);
            self.guard_or(same, slow_path);
            let p = self.object_field(|f| f.dict, o);
            let dict = self.out.load64(p);
            let plain = self.out.is_zero64(dict);
            self.guard_or(plain, slow_path);
            let p = self.out.address(ic, sp, FI_KEYS);
            let keys = self.out.load64(p);
            let off = self.out.shl_imm(idx, 3);
            let ka = self.out.add(keys, off);
            let p = self.out.address(ic, ka, 0);
            let key = self.out.load64(p);
            let next = self.out.add_imm(idx, 1);
            let p = self.out.address(ic, sp, FI_INDEX);
            self.out.store64(next, p);
            let p = self.out.address(ic, sp, FI_HSHAPE);
            let hs = self.out.load64(p);
            let vmh = self.out.heaps.vm;
            let p = self.out.address(vmh, self.vm, VM_FORIN_HINT);
            self.out.store64(hs, p);
            let p = self.out.address(vmh, self.vm, VM_FORIN_HINT + 8);
            self.out.store64(key, p);
            let p = self.out.address(vmh, self.vm, VM_FORIN_HINT + 16);
            self.out.store64(idx, p);
            self.out.upsilon(key, key_phi);
            let one = self.out.int32_one();
            self.out.upsilon(one, ok_phi);
            self.out.jump(continuation);
        } else {
            self.out.jump(slow_path);
        }
        self.out.append_to(slow_path);
        self.store_window(&[v], 0);
        let dst = self.out.add_imm(self.win, 8);
        let st = self.call_helper("ov_f_forin_next", &[self.vm, self.win, dst, self.exc])?.unwrap();
        let failed = self.out.equal_imm(st, 1);
        self.check_status(failed, n, Some((0, 1)))?;
        let key = self.load_window(1);
        let ok = self.out.is_zero32(st);
        self.out.upsilon(key, key_phi);
        self.out.upsilon(ok, ok_phi);
        self.out.jump(continuation);
        self.out.append_to(continuation);
        self.out.insert(key_phi);
        self.out.insert(ok_phi);
        self.set_boolean(n, ok_phi);
        self.calls.projections.insert(n, vec![key_phi]);
        Ok(())
    }

    pub(super) fn compile_hof_guard(&mut self, n: NodeId, node: &Node, id: u32) -> LowerResult<()> {
        let v = self.low_js_value(node.kids[0])?;
        self.store_window(&[v], 0);
        let kc = self.out.const_int32(id as i32);
        let ok = self.call_helper("ov_f_hofguard", &[self.vm, self.win, kc])?.unwrap();
        let t = self.out.not_zero32(ok);
        self.set_boolean(n, t);
        Ok(())
    }

    pub(super) fn compile_hof_elem(&mut self, n: NodeId, node: &Node) -> LowerResult<()> {
        let a = self.low_js_value(node.kids[0])?;
        let k = self.low_js_value(node.kids[1])?;
        let ki = self.low_strict_int52(node.kids[1]);
        let ok_phi = self.out.detached_phi(Type::Int32);
        let value_phi = self.out.detached_phi(Type::Int64);
        let fast_value = self.out.detached_phi(Type::Int64);
        let finish = self.out.new_block();
        let fast_join = self.out.new_block();
        let slow_path = self.out.new_block();
        let fast = self.calls.layout.is_some();
        if fast {
            self.element_fast_path(a, k, ki, slow_path, fast_value, fast_join);
        } else {
            self.out.jump(slow_path);
        }
        self.out.append_to(slow_path);
        self.store_window(&[a, k], 0);
        let st = self.call_helper("ov_f_hofelem", &[self.vm, self.win])?.unwrap();
        let ok = self.out.is_zero32(st);
        let r = self.load_window(0);
        self.out.upsilon(ok, ok_phi);
        self.out.upsilon(r, value_phi);
        self.out.jump(finish);
        if fast {
            self.out.append_to(fast_join);
            self.out.insert(fast_value);
            let one = self.out.int32_one();
            self.out.upsilon(one, ok_phi);
            self.out.upsilon(fast_value, value_phi);
            self.out.jump(finish);
        }
        self.out.append_to(finish);
        self.out.insert(ok_phi);
        self.out.insert(value_phi);
        self.set_boolean(n, ok_phi);
        self.calls.projections.insert(n, vec![value_phi]);
        Ok(())
    }

    pub(super) fn compile_string_char_code_at(&mut self, n: NodeId, node: &Node) -> LowerResult<()> {
        use overture_engine::string::{DATA_OFF, LEN_OFF, M_ROPE, M_WIDE};
        let s = self.low_js_value(node.kids[0])?;
        let index = match self.low_strict_int52(node.kids[1]) {
            Some(i) => i,
            None => {
                let x = self.low_double(node.kids[1])?;
                self.saturated_int64(x)
            }
        };
        let not_string = self.tag_is_not(s, T_STR);
        self.speculate(not_string)?;
        let hp = self.object_pointer(s);
        let p = self.out.address(self.out.heaps.string_meta, hp, 0);
        let meta = self.out.load32(p);
        let rope = self.out.bit_and_imm(meta, M_ROPE as i64);
        self.speculate(rope)?;
        let p = self.out.address(self.out.heaps.string_data, hp, LEN_OFF);
        let len32 = self.out.load32(p);
        let len = self.out.z_ext32(len32);
        let p = self.out.address(self.out.heaps.string_data, hp, DATA_OFF);
        let data = self.out.load64(p);
        let result = self.out.detached_phi(Type::Double);
        let unit = self.out.detached_phi(Type::Int32);
        let continuation = self.out.new_block();
        let read = self.out.new_block();
        let outside = self.out.new_block();
        let inside = self.out.below(index, len);
        self.out.branch(inside, usually(read), rarely(outside));
        self.out.append_to(read);
        let wide = self.out.bit_and_imm(meta, M_WIDE as i64);
        let is16 = self.out.new_block();
        let is8 = self.out.new_block();
        let got = self.out.new_block();
        self.out.branch(wide, unsure(is16), unsure(is8));
        self.out.append_to(is16);
        let off = self.out.shl_imm(index, 1);
        let addr = self.out.add(data, off);
        let p = self.out.address(self.out.heaps.string_data, addr, 0);
        let u16v = self.out.load16_zero_ext32(p);
        self.feed(u16v, unit, got);
        self.out.append_to(is8);
        let addr = self.out.add(data, index);
        let p = self.out.address(self.out.heaps.string_data, addr, 0);
        let u8v = self.out.load8_zero_ext32(p);
        self.feed(u8v, unit, got);
        self.out.append_to(got);
        self.out.insert(unit);
        let r = self.out.int_to_double(unit);
        self.feed(r, result, continuation);
        self.out.append_to(outside);
        let nan = self.out.const_double(f64::NAN);
        self.feed(nan, result, continuation);
        self.out.append_to(continuation);
        self.out.insert(result);
        self.set_double(n, result);
        Ok(())
    }

    pub(super) fn compile_string_from_char_code(&mut self, n: NodeId, node: &Node) -> LowerResult<()> {
        let (xi, ok) = match self.low_strict_int52(node.kids[0]) {
            Some(i) => {
                let ok = self.out.below_imm(i, 256);
                (i, ok)
            }
            None => {
                let x = self.low_double(node.kids[0])?;
                let xi = self.out.double_to_int64(x);
                let back = self.out.int_to_double(xi);
                let exact = self.out.double_equal(back, x);
                let small = self.out.below_imm(xi, 256);
                (xi, self.out.bit_and(exact, small))
            }
        };
        let bad = self.out.is_zero32(ok);
        self.speculate(bad)?;
        let p = self.out.address(self.out.heaps.vm, self.vm, overture_engine::fast::VM_SINGLES);
        let table = self.out.load64(p);
        let off = self.out.shl_imm(xi, 3);
        let src = self.out.add(table, off);
        let p = self.out.address(self.out.heaps.vm, src, 0);
        let w = self.out.load64(p);
        self.set_js_value(n, w);
        Ok(())
    }

    fn compile_arith_min_or_max(&mut self, x: ValueId, y: ValueId, max: bool) -> ValueId {
        let first = if max { self.out.double_greater_than(x, y) } else { self.out.double_less_than(x, y) };
        let second = if max { self.out.double_less_than(x, y) } else { self.out.double_greater_than(x, y) };
        let equal = self.out.double_equal(x, y);
        let xb = self.out.bitwise_cast(x, Type::Int64);
        let yb = self.out.bitwise_cast(y, Type::Int64);
        let merged = if max { self.out.bit_and(xb, yb) } else { self.out.bit_or(xb, yb) };
        let merged = self.out.bitwise_cast(merged, Type::Double);
        let nan = self.out.const_double(f64::NAN);
        let r = self.out.select(equal, merged, nan);
        let r = self.out.select(second, y, r);
        self.out.select(first, x, r)
    }

    fn compile_arith_math(&mut self, id: i64, x: ValueId, y: Option<ValueId>) -> LowerResult<ValueId> {
        Ok(match id {
            1 => self.out.double_sqrt(x),
            2 => self.out.double_floor(x),
            3 => self.out.double_ceil(x),
            4 => self.out.double_trunc(x),
            5 => self.out.double_abs(x),
            6 | 7 => {
                let y = y.ok_or_else(|| Unsupported("binary intrinsic without operand".into()))?;
                self.compile_arith_min_or_max(x, y, id == 7)
            }
            _ => {
                let code = match id {
                    8..=17 => id + 12,
                    other => other,
                };
                let yv = match y {
                    Some(v) => v,
                    None => self.out.const_double(0.0),
                };
                self.numop(code as u8, x, yv)?
            }
        })
    }

    pub(super) fn compile_arith_intrinsic(&mut self, n: NodeId, node: &Node, id: u8) -> LowerResult<()> {
        let x = self.low_double(node.kids[0])?;
        let y = match node.kids.get(1) {
            Some(e) => Some(self.low_double(*e)?),
            None => None,
        };
        let r = self.compile_arith_math(id as i64, x, y)?;
        self.set_double(n, r);
        if !(1..=7).contains(&id) {
            let w = self.box_double(r);
            let w = self.purify_nan(w);
            self.set_js_value(n, w);
        }
        Ok(())
    }

    pub(super) fn compile_tni(&mut self, n: NodeId, node: &Node, id: u32) -> LowerResult<()> {
        use overture_engine::fast::{VM_NFLAG, VM_NRET};
        use overture_engine::tni::Ty;
        let d = overture_engine::tni::decl(id);
        let address = helper_address(d.sym)?;
        let tys: Vec<Ty> = (d.recv != Ty::Void).then_some(d.recv).into_iter().chain(d.params.iter().copied()).collect();
        let mut args = vec![self.vm];
        for (k, e) in node.kids.iter().enumerate() {
            let v = match tys.get(k) {
                Some(Ty::F64) => self.low_double(*e)?,
                Some(Ty::I32 | Ty::Bool) => self.int32_argument(*e)?,
                _ => self.low_js_value(*e)?,
            };
            args.push(v);
        }
        let ret = match d.ret {
            Ty::Void => Type::Void,
            Ty::F64 => Type::Double,
            Ty::I32 | Ty::Bool => Type::Int32,
            Ty::Str | Ty::Obj | Ty::Any => Type::Int64,
        };
        let r = self.call_operation(address, ret, &args);
        if d.eff.throws() {
            let vmh = self.out.heaps.vm;
            let flag = self.out.address(vmh, self.vm, VM_NFLAG);
            let raised = self.out.load8_zero_ext32(flag);
            let bad = self.out.new_block();
            let continuation = self.out.new_block();
            self.out.branch(raised, rarely(bad), usually(continuation));
            self.out.append_to(bad);
            let zero = self.out.int32_zero();
            self.out.store8(zero, flag);
            let nret = self.out.address(vmh, self.vm, VM_NRET);
            let w = self.out.load64(nret);
            let p = self.out.address(self.out.heaps.stack, self.exc, 0);
            self.out.store64(w, p);
            let u = self.out.const_int64(UNDEFINED_BITS as i64);
            self.out.store64(u, nret);
            self.fail_path(n, None)?;
            self.out.append_to(continuation);
        }
        match d.ret {
            Ty::F64 => {
                self.set_double(n, r);
                let i = self.out.double_to_int(r);
                let back = self.out.int_to_double(i);
                let eq = self.out.double_equal(back, r);
                let w = self.box_double(r);
                let positive = self.out.not_equal_imm(w, i64::MIN);
                let ok = self.out.bit_and(eq, positive);
                let wi = self.box_int32(i);
                let wd = self.purify_nan(w);
                let v = self.out.select(ok, wi, wd);
                self.set_js_value(n, v);
            }
            Ty::I32 => {
                let s = self.out.s_ext32(r);
                self.set_strict_int52(n, s);
                let v = self.box_int32(r);
                self.set_js_value(n, v);
            }
            Ty::Bool => {
                let t = self.out.not_zero32(r);
                self.set_boolean(n, t);
            }
            Ty::Void => {
                let u = self.out.const_int64(UNDEFINED_BITS as i64);
                self.set_js_value(n, u);
            }
            _ => self.set_js_value(n, r),
        }
        Ok(())
    }
}
