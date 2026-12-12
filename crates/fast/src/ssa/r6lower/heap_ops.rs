// Ported from JavaScriptCore ftl/FTLLowerDFGToB3.cpp, ftl/FTLPatchpointExceptionHandle.cpp and ftl/FTLLazySlowPath.cpp, BSD-2-Clause, Copyright Apple Inc.
use super::super::abstract_heap::{HeapId, ObjectFields};
use super::super::output::{rarely, unsure, usually, WeightedTarget};
use super::{LowerDfgToB3, LowerResult, Unsupported};
use crate::r6emit::cl::Syms;
use crate::r6emit::ic_patch::{gen_get, gen_put, volatile_set, GetIc, PutIc};
use crate::ssa::ir::*;
use overture_r6::stackmap::{ConstrainedValue, StackmapGenerator};
use overture_r6::value_rep::{RegisterSet as BSet, ValueRep, ValueRepKind};
use overture_r6::{Effects, FrequentedBlock, Opcode, Type, ValueId};
use overture_engine::fast::{CC_CODE, CC_ENV, CC_OBJ, CC_REALM, FK_ENV, GC_EPOCH, GC_GEN, GC_REALM, GC_SLOT, VM_EPOCH, VM_GLOBAL, VM_REALM};
use overture_engine::gc::handle::{F_OLD, F_REMEMBERED};
use overture_engine::layout::Layout as ObjectLayout;
use overture_engine::property::T_ACC;
use overture_engine::value::{EMPTY_BITS, PTR_MASK, TAG_SHIFT, T_OBJ, T_SYM};
use std::sync::{Arc, Mutex};

fn plain_spec(t: SpecType) -> bool {
    let plain = SpecType(SpecType::NUMBER.0 | SpecType::BOOL.0 | SpecType::OTHER.0);
    !t.is_none() && t.within(plain)
}

fn jit_syms(names: &[&str]) -> (Arc<Mutex<Syms>>, Vec<u32>) {
    let mut syms = Syms { jit: true, ..Default::default() };
    let ids = names.iter().map(|n| syms.intern(n)).collect();
    (Arc::new(Mutex::new(syms)), ids)
}

impl<'a, 'g> LowerDfgToB3<'a, 'g> {
    pub(super) fn object_layout(&self) -> LowerResult<ObjectLayout> {
        crate::layout().ok_or_else(|| Unsupported("no object layout".into()))
    }

    fn ic_patchpoints(&self) -> bool {
        cfg!(target_arch = "x86_64") && crate::layout().is_some()
    }

    pub(super) fn mask_cell(&mut self, w: ValueId) -> ValueId {
        self.out.bit_and_imm(w, PTR_MASK as i64)
    }

    pub(super) fn is_cell_with_tag(&mut self, v: ValueId, tag: u64) -> ValueId {
        let t = self.out.l_shr_imm(v, TAG_SHIFT as i32);
        self.out.equal_imm(t, tag as i64)
    }

    pub(super) fn is_symbol_or_accessor(&mut self, v: ValueId) -> ValueId {
        let t = self.out.l_shr_imm(v, TAG_SHIFT as i32);
        let t = self.out.bit_or_imm(t, (T_SYM ^ T_ACC) as i64);
        self.out.equal_imm(t, T_ACC as i64)
    }

    pub(super) fn is_unreadable_slot(&mut self, w: ValueId) -> ValueId {
        let sym = self.is_symbol_or_accessor(w);
        let empty = self.out.equal_imm(w, EMPTY_BITS as i64);
        self.out.bit_or(sym, empty)
    }

    pub(super) fn load_field64(&mut self, f: impl Fn(&ObjectFields) -> HeapId, o: ValueId) -> ValueId {
        let h = self.out.heaps.field(f);
        let p = self.out.address(h, o, 0);
        self.out.load64(p)
    }

    pub(super) fn load_field8(&mut self, f: impl Fn(&ObjectFields) -> HeapId, o: ValueId) -> ValueId {
        let h = self.out.heaps.field(f);
        let p = self.out.address(h, o, 0);
        self.out.load8_zero_ext32(p)
    }

    fn load_cache64(&mut self, cache: ValueId, off: i32) -> ValueId {
        let p = self.out.address(self.out.heaps.inline_caches, cache, off);
        self.out.load64(p)
    }

    fn load_cache32(&mut self, cache: ValueId, off: i32) -> ValueId {
        let p = self.out.address(self.out.heaps.inline_caches, cache, off);
        self.out.load32(p)
    }

    fn load_vm32(&mut self, off: i32) -> ValueId {
        let p = self.out.address(self.out.heaps.vm, self.vm, off);
        self.out.load32(p)
    }

    fn emit_store_barrier(&mut self, cell: ValueId) -> LowerResult<()> {
        let p = self.out.address(self.out.heaps.object, cell, -12);
        let state = self.out.load8_zero_ext32(p);
        let is_old = self.out.bit_and_imm(state, (F_OLD | F_REMEMBERED) as i64);
        let slow_path = self.out.new_block();
        let continuation = self.out.new_block();
        self.out.branch(is_old, rarely(slow_path), usually(continuation));
        self.out.append_to(slow_path);
        self.call_helper("ov_f_barrier", &[cell])?;
        self.out.jump(continuation);
        self.out.append_to(continuation);
        Ok(())
    }

    fn status_call(&mut self, n: NodeId, name: &str, args: &[ValueId], cleanup: Option<(usize, usize)>) -> LowerResult<()> {
        let st = self.call_helper(name, args)?.unwrap();
        let failed = self.out.not_zero32(st);
        self.check_status(failed, n, cleanup)
    }

    fn by_id_slow_call(&mut self, n: NodeId, name: &str, idx: u32, site: u64, cleanup: Option<(usize, usize)>) -> LowerResult<ValueId> {
        let ic = self.out.const_int32(idx as i32);
        let cache = self.out.const_int_ptr(site as usize);
        self.status_call(n, name, &[self.vm, self.ctx, ic, self.win, self.exc, cache], cleanup)?;
        Ok(self.load_window(0))
    }

    fn ic_patchpoint(&mut self, result: bool, inputs: &[(ValueId, ValueRepKind)], gp_scratch: u8, successors: &[WeightedTarget], clobbers: &[(usize, BSet)], generator: StackmapGenerator) -> Option<ValueId> {
        let ty = if result { Type::Int64 } else { Type::Void };
        let origin = self.out.origin();
        let pp = self.out.proc.add_patchpoint(ty, origin);
        self.out.proc.value_mut(pp).set_kind_unsafely(overture_r6::opcode::cloning_forbidden(Opcode::Patchpoint));
        {
            let sm = self.out.proc.value_mut(pp).stackmap_mut().unwrap();
            sm.generator = Some(generator);
            sm.clobber(&BSet::from_air(&overture_air::reg::RegisterSet::macro_clobbered_gprs()));
            let p = sm.patchpoint.as_mut().unwrap();
            let mut effects = Effects::for_call();
            effects.terminal = true;
            p.effects = effects;
            if result {
                p.result_constraints = vec![ValueRep::new(ValueRepKind::SomeRegister)];
            }
            p.num_gp_scratch_registers = gp_scratch;
            for (i, set) in clobbers {
                p.clobber_late_on_successor(*i, set);
            }
        }
        for &(v, k) in inputs {
            self.out.proc.append_stackmap_child(pp, ConstrainedValue::new(v, ValueRep::new(k)));
        }
        let block = self.out.current_block();
        self.out.proc.append(block, pp);
        let targets: Vec<FrequentedBlock> = successors.iter().map(|t| t.frequented_block()).collect();
        self.out.proc.set_successors(block, &targets);
        self.out.proc.set_needs_used_registers(true);
        result.then_some(pp)
    }

    pub(super) fn compile_check_is_code(&mut self, n: NodeId, node: &Node, want: u64, site: u64) -> LowerResult<()> {
        let a = self.low_js_value(node.kids[0])?;
        if site != 0 {
            let ok = self.guard_matches_call_cache(a, want, site);
            self.set_boolean(n, ok);
            return Ok(());
        }
        let p = self.out.address(self.out.heaps.stack, self.tmp, 0);
        self.out.store64(a, p);
        let w = self.out.const_int64(want as i64);
        let r = self.call_helper("ov_f_guardcode", &[self.vm, self.tmp, w])?.unwrap();
        let ok = self.out.not_zero32(r);
        self.set_boolean(n, ok);
        Ok(())
    }

    fn guard_matches_call_cache(&mut self, a: ValueId, want: u64, site: u64) -> ValueId {
        let cache = self.out.const_int_ptr(site as usize);
        let cobj = self.load_cache64(cache, CC_OBJ);
        let same = self.out.equal(a, cobj);
        let is_obj = self.is_cell_with_tag(a, T_OBJ);
        let realm = self.load_vm32(VM_REALM);
        let crealm = self.load_cache32(cache, CC_REALM);
        let same_realm = self.out.equal(realm, crealm);
        let code = self.load_cache64(cache, CC_CODE);
        let same_code = self.out.equal_imm(code, want as i64);
        let c1 = self.out.bit_and(same, is_obj);
        let c2 = self.out.bit_and(same_realm, same_code);
        self.out.bit_and(c1, c2)
    }

    pub(super) fn compile_check_guard(&mut self, _n: NodeId, node: &Node, want: u64, site: u64) -> LowerResult<()> {
        let a = self.low_js_value(node.kids[0])?;
        let ok = self.guard_matches_call_cache(a, want, site);
        let bad = self.out.is_zero32(ok);
        self.speculate(bad)
    }

    pub(super) fn compile_check_has_property(&mut self, n: NodeId, node: &Node, idx: u32) -> LowerResult<()> {
        let a = self.low_js_value(node.kids[0])?;
        let p = self.out.address(self.out.heaps.stack, self.tmp, 0);
        self.out.store64(a, p);
        let ic = self.out.const_int32(idx as i32);
        let r = self.call_helper("ov_f_guardprop", &[self.vm, self.ctx, ic, self.tmp])?.unwrap();
        let ok = self.out.not_zero32(r);
        self.set_boolean(n, ok);
        Ok(())
    }

    fn global_cache_valid(&mut self, cache: ValueId) -> (ValueId, ValueId) {
        let slot = self.load_cache64(cache, GC_SLOT);
        let nz = self.out.not_zero64(slot);
        let gp = self.out.address(self.out.heaps.vm, self.vm, VM_GLOBAL);
        let g = self.out.load64(gp);
        let g = self.mask_cell(g);
        let gen_heap = self.out.heaps.field(|f| f.gen);
        let gen_ptr = self.out.address(gen_heap, g, 0);
        let gg = self.out.load32(gen_ptr);
        let cg = self.load_cache32(cache, GC_GEN);
        let e1 = self.out.equal(gg, cg);
        let ep = self.load_vm32(VM_EPOCH);
        let cep = self.load_cache32(cache, GC_EPOCH);
        let e2 = self.out.equal(ep, cep);
        let rl = self.load_vm32(VM_REALM);
        let crl = self.load_cache32(cache, GC_REALM);
        let e3 = self.out.equal(rl, crl);
        let a1 = self.out.bit_and(e1, e2);
        let a2 = self.out.bit_and(a1, e3);
        (self.out.bit_and(a2, nz), slot)
    }

    fn load_global_slot(&mut self, slot: ValueId) -> ValueId {
        let p = self.out.address(self.out.heaps.properties, slot, 0);
        self.out.load64(p)
    }

    pub(super) fn compile_get_global_var(&mut self, n: NodeId, idx: u32, site: u64) -> LowerResult<()> {
        if crate::layout().is_none() || site == 0 {
            let v = self.by_id_slow_call(n, "ov_f_getglobal_cached", idx, site, None)?;
            self.set_js_value(n, v);
            return Ok(());
        }
        let cache = self.out.const_int_ptr(site as usize);
        let (ok, slot) = self.global_cache_valid(cache);
        let read = self.out.new_block();
        let hit = self.out.new_block();
        let slow_path = self.out.new_block();
        let continuation = self.out.new_block();
        let phi = self.out.detached_phi(Type::Int64);
        self.out.branch(ok, usually(read), rarely(slow_path));
        self.out.append_to(read);
        let w = self.load_global_slot(slot);
        let bad = self.is_unreadable_slot(w);
        self.out.branch(bad, rarely(slow_path), usually(hit));
        self.out.append_to(hit);
        self.out.upsilon(w, phi);
        self.out.jump(continuation);
        self.out.append_to(slow_path);
        let r = self.by_id_slow_call(n, "ov_f_getglobal_cached", idx, site, None)?;
        self.out.upsilon(r, phi);
        self.out.jump(continuation);
        self.out.append_to(continuation);
        self.out.insert(phi);
        self.set_js_value(n, phi);
        Ok(())
    }

    pub(super) fn compile_load_global_var(&mut self, n: NodeId, site: u64) -> LowerResult<()> {
        self.object_layout()?;
        let cache = self.out.const_int_ptr(site as usize);
        let (ok, slot) = self.global_cache_valid(cache);
        let bad = self.out.is_zero32(ok);
        self.speculate(bad)?;
        let w = self.load_global_slot(slot);
        let bad = self.is_unreadable_slot(w);
        self.speculate(bad)?;
        self.set_js_value(n, w);
        Ok(())
    }

    pub(super) fn compile_put_global_var(&mut self, n: NodeId, node: &Node, idx: u32) -> LowerResult<()> {
        self.put_window(&node.kids, 0)?;
        let ic = self.out.const_int32(idx as i32);
        self.status_call(n, "ov_f_setglobal", &[self.vm, self.ctx, ic, self.win, self.exc], Some((0, 1)))
    }

    pub(super) fn compile_get_by_id(&mut self, n: NodeId, node: &Node, idx: u32, site: u64) -> LowerResult<()> {
        let a = self.low_js_value(node.kids[0])?;
        self.store_window(&[a], 0);
        let Some(l) = crate::layout().filter(|_| site != 0) else {
            let v = self.by_id_slow_call(n, "ov_f_getprop_ic", idx, site, Some((0, 1)))?;
            self.set_js_value(n, v);
            return Ok(());
        };
        if self.graph.length_idx == Some(idx) {
            return self.compile_get_array_length_by_id(n, a, idx, site);
        }
        if !self.ic_patchpoints() {
            let v = self.by_id_slow_call(n, "ov_f_getprop_ic", idx, site, Some((0, 1)))?;
            self.set_js_value(n, v);
            return Ok(());
        }
        let poly = super::poly_ops::site_is_poly(site);
        let (syms, ids) = jit_syms(&["ov_f_getprop_ic"]);
        let ic = GetIc {
            l,
            idx,
            fb_idx: None,
            want_num: false,
            str_read: unsafe { *((site as usize + overture_engine::fast_ic::PC_KIND as usize) as *const u32) } == overture_engine::fast_ic::KIND_STR_PROTO,
            dst: 2,
            cache: 3,
            vm: 4,
            ctx: 5,
            exc: 6,
            shape: None,
            aw: 7,
            cache_hot: true,
            succ_exc: 1,
            succ_slow: 2,
            succ_poly: poly.then_some(1),
            sym_get: ids[0],
        };
        let cache = self.out.const_int_ptr(site as usize);
        use ValueRepKind::{ColdAny, SomeRegister};
        let inputs = [(self.win, ColdAny), (self.win, ColdAny), (cache, SomeRegister), (self.vm, ColdAny), (self.ctx, ColdAny), (self.exc, ColdAny), (a, SomeRegister)];
        let fast = self.out.new_block();
        let slow_path = self.out.new_block();
        let continuation = self.out.new_block();
        let phi = self.out.detached_phi(Type::Int64);
        if poly {
            let r = self.ic_patchpoint(true, &inputs, 3, &[usually(fast), unsure(slow_path)], &[], gen_get(ic, syms)).unwrap();
            self.out.append_to(fast);
            self.out.upsilon(r, phi);
            self.out.jump(continuation);
            self.out.append_to(slow_path);
            let helper = self.out.new_block();
            self.poly_get_probe(a, site, phi, continuation, helper)?;
            self.out.append_to(helper);
            let v = self.by_id_slow_call(n, "ov_f_getprop_ic", idx, site, Some((0, 1)))?;
            self.out.upsilon(v, phi);
            self.out.jump(continuation);
            self.out.append_to(continuation);
            self.out.insert(phi);
            self.set_js_value(n, phi);
            return Ok(());
        }
        let exception = self.out.new_block();
        let clobbers = [(1, BSet::from_air(&volatile_set()))];
        let r = self.ic_patchpoint(true, &inputs, 3, &[usually(fast), rarely(exception), rarely(slow_path)], &clobbers, gen_get(ic, syms)).unwrap();
        self.out.append_to(fast);
        self.out.upsilon(r, phi);
        self.out.jump(continuation);
        self.out.append_to(exception);
        self.fail_path(n, Some((0, 1)))?;
        self.out.append_to(slow_path);
        let v = self.load_window(0);
        self.out.upsilon(v, phi);
        self.out.jump(continuation);
        self.out.append_to(continuation);
        self.out.insert(phi);
        self.set_js_value(n, phi);
        Ok(())
    }

    fn compile_get_array_length_by_id(&mut self, n: NodeId, a: ValueId, idx: u32, site: u64) -> LowerResult<()> {
        let is_array = self.out.new_block();
        let not_dict = self.out.new_block();
        let fast = self.out.new_block();
        let slow_path = self.out.new_block();
        let continuation = self.out.new_block();
        let phi = self.out.detached_phi(Type::Int64);
        let is_obj = self.is_cell_with_tag(a, T_OBJ);
        self.out.branch(is_obj, usually(is_array), rarely(slow_path));
        self.out.append_to(is_array);
        let o = self.mask_cell(a);
        let af = self.load_field8(|f| f.array, o);
        self.out.branch(af, usually(not_dict), rarely(slow_path));
        self.out.append_to(not_dict);
        let dict = self.load_field64(|f| f.dict, o);
        let plain = self.out.is_zero64(dict);
        self.out.branch(plain, usually(fast), rarely(slow_path));
        self.out.append_to(fast);
        let vp = self.load_field64(|f| f.vals_ptr, o);
        let lp = self.out.address(self.out.heaps.properties, vp, 0);
        let len = self.out.load64(lp);
        self.out.upsilon(len, phi);
        self.out.jump(continuation);
        self.out.append_to(slow_path);
        let r = self.by_id_slow_call(n, "ov_f_getprop_ic", idx, site, Some((0, 1)))?;
        self.out.upsilon(r, phi);
        self.out.jump(continuation);
        self.out.append_to(continuation);
        self.out.insert(phi);
        self.set_js_value(n, phi);
        Ok(())
    }

    pub(super) fn compile_put_by_id(&mut self, n: NodeId, node: &Node, idx: u32, site: u64) -> LowerResult<()> {
        let a = self.low_js_value(node.kids[0])?;
        let v = self.low_js_value(node.kids[1])?;
        self.store_window(&[a, v], 0);
        let l = match crate::layout() {
            Some(l) if site != 0 && self.ic_patchpoints() => l,
            _ => {
                let r = self.by_id_slow_call(n, "ov_f_setprop_ic", idx, site, Some((0, 2)))?;
                self.set_js_value(n, r);
                return Ok(());
            }
        };
        let word = plain_spec(self.graph.ty(node.kids[1].node()));
        let (syms, ids) = jit_syms(&["ov_f_setprop_ic", "ov_f_barrier"]);
        let ic = PutIc {
            l,
            idx,
            fb_idx: None,
            stmt: false,
            add: true,
            word: word.then_some(7),
            clone_base: false,
            a: 0,
            ab: 1,
            v: 2,
            cache: 3,
            vm: 4,
            ctx: 5,
            exc: 6,
            shape: None,
            cache_hot: true,
            succ_added: Some(1),
            succ_exc: 2,
            succ_slow: 3,
            succ_poly: None,
            sym_set: ids[0],
            sym_barrier: ids[1],
        };
        let cache = self.out.const_int_ptr(site as usize);
        let value_slot = self.window(1);
        use ValueRepKind::{ColdAny, SomeRegister};
        let mut inputs = vec![
            (self.win, SomeRegister),
            (self.win, SomeRegister),
            (value_slot, if word { ColdAny } else { SomeRegister }),
            (cache, SomeRegister),
            (self.vm, ColdAny),
            (self.ctx, ColdAny),
            (self.exc, ColdAny),
        ];
        if word {
            inputs.push((v, SomeRegister));
        }
        let fast = self.out.new_block();
        let added = self.out.new_block();
        let exception = self.out.new_block();
        let slow_path = self.out.new_block();
        let continuation = self.out.new_block();
        let clobbers = [(2, BSet::from_air(&volatile_set()))];
        self.ic_patchpoint(false, &inputs, 3, &[usually(fast), unsure(added), rarely(exception), rarely(slow_path)], &clobbers, gen_put(ic, syms));
        let phi = self.out.detached_phi(Type::Int64);
        for b in [fast, added] {
            self.out.append_to(b);
            self.out.upsilon(v, phi);
            self.out.jump(continuation);
        }
        self.out.append_to(exception);
        self.fail_path(n, Some((0, 2)))?;
        self.out.append_to(slow_path);
        let r = self.load_window(0);
        self.out.upsilon(r, phi);
        self.out.jump(continuation);
        self.out.append_to(continuation);
        self.out.insert(phi);
        self.set_js_value(n, phi);
        Ok(())
    }

    pub(super) fn compile_put_by_id_direct(&mut self, n: NodeId, node: &Node, idx: u32, site: u64) -> LowerResult<()> {
        self.put_window(&node.kids, 0)?;
        self.by_id_slow_call(n, "ov_f_initprop_ic", idx, site, Some((1, 1)))?;
        Ok(())
    }

    pub(super) fn compile_in_by_id(&mut self, n: NodeId, node: &Node, idx: u32, site: u64) -> LowerResult<()> {
        self.put_window(&node.kids, 0)?;
        let v = self.by_id_slow_call(n, "ov_f_hasprop_ic", idx, site, Some((0, 1)))?;
        self.set_js_value(n, v);
        Ok(())
    }

    pub(super) fn compile_in_by_val(&mut self, n: NodeId, node: &Node, site: u64) -> LowerResult<()> {
        self.put_window(&node.kids, 0)?;
        let cache = self.out.const_int_ptr(site as usize);
        self.status_call(n, "ov_f_in_ic", &[self.vm, self.win, self.exc, cache], Some((0, 2)))?;
        let v = self.load_window(0);
        self.set_js_value(n, v);
        Ok(())
    }

    pub(super) fn compile_instance_of(&mut self, n: NodeId, node: &Node) -> LowerResult<()> {
        self.put_window(&node.kids, 0)?;
        self.status_call(n, "ov_f_instanceof", &[self.vm, self.win, self.exc], Some((0, 2)))?;
        let v = self.load_window(0);
        self.set_js_value(n, v);
        Ok(())
    }

    pub(super) fn compile_check_structure(&mut self, n: NodeId, node: &Node, shape: u64, named: bool) -> LowerResult<()> {
        self.object_layout()?;
        let a = self.low_js_value(node.kids[0])?;
        if !matches!(self.graph.kind(node.kids[0].node()), Kind::LoadElemObj) {
            let is_obj = self.is_cell_with_tag(a, T_OBJ);
            let not_obj = self.out.is_zero32(is_obj);
            self.speculate(not_obj)?;
        }
        let o = self.mask_cell(a);
        let raw = self.load_field64(|f| f.shape, o);
        let wrong = if shape == 1 { self.out.above_or_equal_imm(raw, 2) } else { self.out.not_equal_imm(raw, shape as i64) };
        let flag = if named { self.load_field8(|f| f.named, o) } else { self.load_field8(|f| f.plain, o) };
        let off = self.out.is_zero32(flag);
        let bad = self.out.bit_or(wrong, off);
        self.speculate(bad)?;
        self.set_js_value(n, a);
        Ok(())
    }

    fn property_storage(&mut self, e: Edge) -> LowerResult<(ValueId, ValueId)> {
        let a = self.low_js_value(e)?;
        let o = self.mask_cell(a);
        let vp = self.load_field64(|f| f.vals_ptr, o);
        Ok((o, vp))
    }

    pub(super) fn compile_get_by_offset(&mut self, n: NodeId, node: &Node, idx: u32, holder: u64, hshape: u64, num: bool) -> LowerResult<()> {
        let l = self.object_layout()?;
        let storage = if holder == 0 {
            self.property_storage(node.kids[0])?.1
        } else {
            let a = self.low_js_value(node.kids[0])?;
            let o = self.mask_cell(a);
            let prw = self.load_field64(|f| f.proto, o);
            let wrong_holder = self.out.not_equal_imm(prw, holder as i64);
            self.speculate(wrong_holder)?;
            let pr = self.mask_cell(prw);
            let hs = self.load_field64(|f| f.shape, pr);
            let wrong_shape = self.out.not_equal_imm(hs, hshape as i64);
            self.speculate(wrong_shape)?;
            self.load_field64(|f| f.vals_ptr, pr)
        };
        let p = self.out.address(self.out.heaps.properties, storage, (idx * l.prop_size) as i32);
        let w = self.out.load64(p);
        let not_number = self.is_not_number(w);
        if num {
            self.speculate(not_number)?;
        } else {
            let unreadable = self.is_unreadable_slot(w);
            let bad = self.out.bit_and(not_number, unreadable);
            self.speculate(bad)?;
        }
        self.set_js_value(n, w);
        Ok(())
    }

    pub(super) fn compile_put_by_offset(&mut self, _n: NodeId, node: &Node, idx: u32, boxed: bool, old_num: bool) -> LowerResult<()> {
        let l = self.object_layout()?;
        let (o, storage) = self.property_storage(node.kids[0])?;
        let off = (idx * l.prop_size) as i32;
        let p = self.out.address(self.out.heaps.properties, storage, off);
        if !old_num {
            let old = self.out.load64(p);
            let accessor = self.is_cell_with_tag(old, T_ACC);
            self.speculate(accessor)?;
        }
        let value = node.kids[1];
        let unboxed = if boxed { None } else { self.valid(&self.double_values, value.node()) };
        let v = match unboxed {
            Some(d) => d,
            None => self.low_js_value(value)?,
        };
        if boxed {
            self.emit_store_barrier(o)?;
        }
        self.out.store(v, p);
        Ok(())
    }

    pub(super) fn compile_get_closure_var_by_scope(&mut self, n: NodeId, hops: u32, slot: u32) -> LowerResult<()> {
        let (h, s) = (self.out.const_int32(hops as i32), self.out.const_int32(slot as i32));
        if crate::layout().is_none() {
            self.status_call(n, "ov_f_getouter", &[self.vm, self.ctx, h, s, self.win, self.exc], None)?;
            let v = self.load_window(0);
            self.set_js_value(n, v);
            return Ok(());
        }
        let ic = self.out.heaps.inline_caches;
        let p = self.out.address(ic, self.ctx, 8);
        let ep = self.out.load64(p);
        let p = self.out.address(ic, ep, 0);
        let mut scope = self.out.load64(p);
        for _ in 0..hops {
            let o = self.mask_cell(scope);
            scope = self.load_field64(|f| f.env_parent, o);
        }
        let o = self.mask_cell(scope);
        let vars = self.load_field64(|f| f.env_vars_ptr, o);
        let p = self.out.address(self.out.heaps.properties, vars, slot as i32 * 8);
        let w = self.out.load64(p);
        let empty = self.out.equal_imm(w, EMPTY_BITS as i64);
        let accessor = self.is_cell_with_tag(w, T_ACC);
        let bad = self.out.bit_or(empty, accessor);
        let phi = self.out.detached_phi(Type::Int64);
        let fast = self.out.new_block();
        let slow_path = self.out.new_block();
        let continuation = self.out.new_block();
        self.out.branch(bad, rarely(slow_path), usually(fast));
        self.out.append_to(fast);
        self.out.upsilon(w, phi);
        self.out.jump(continuation);
        self.out.append_to(slow_path);
        self.status_call(n, "ov_f_getouter", &[self.vm, self.ctx, h, s, self.win, self.exc], None)?;
        let v = self.load_window(0);
        self.out.upsilon(v, phi);
        self.out.jump(continuation);
        self.out.append_to(continuation);
        self.out.insert(phi);
        self.set_js_value(n, phi);
        Ok(())
    }

    pub(super) fn compile_put_closure_var_by_scope(&mut self, n: NodeId, node: &Node, hops: u32, slot: u32) -> LowerResult<()> {
        self.put_window(&node.kids, 0)?;
        let (h, s) = (self.out.const_int32(hops as i32), self.out.const_int32(slot as i32));
        self.status_call(n, "ov_f_setouter", &[self.vm, self.ctx, h, s, self.win, self.exc], Some((0, 1)))
    }

    pub(super) fn compile_get_scope(&mut self, n: NodeId, node: &Node, site: u64) -> LowerResult<()> {
        let fn_box = crate::layout().map_or(0, |l| l.fn_box);
        let cell = if fn_box == 0 || node.kids.is_empty() {
            let cache = self.out.const_int_ptr(site as usize);
            self.load_cache64(cache, CC_ENV)
        } else {
            let c = self.low_js_value(node.kids[0])?;
            let o = self.mask_cell(c);
            let p = self.out.address(self.out.heaps.object, o, fn_box as i32);
            let tagged = self.out.load64(p);
            let k = self.out.bit_and_imm(tagged, -2);
            self.out.add_imm(k, FK_ENV as i64)
        };
        self.set_js_value(n, cell);
        Ok(())
    }

    fn skip_scope(&mut self, cell: Edge, hops: u32, slot: u32) -> LowerResult<(ValueId, ValueId)> {
        self.object_layout()?;
        let ep = self.low_js_value(cell)?;
        let p = self.out.address(self.out.heaps.inline_caches, ep, 0);
        let mut scope = self.out.load64(p);
        for _ in 0..hops {
            let o = self.mask_cell(scope);
            scope = self.load_field64(|f| f.env_parent, o);
        }
        let o = self.mask_cell(scope);
        let vars = self.load_field64(|f| f.env_vars_ptr, o);
        Ok((o, self.out.add_imm(vars, slot as i64 * 8)))
    }

    pub(super) fn compile_get_closure_var_slot(&mut self, n: NodeId, node: &Node, hops: u32, slot: u32) -> LowerResult<()> {
        let (_, address) = self.skip_scope(node.kids[0], hops, slot)?;
        self.set_js_value(n, address);
        Ok(())
    }

    pub(super) fn compile_get_closure_var(&mut self, n: NodeId, node: &Node, num: bool) -> LowerResult<()> {
        let address = self.low_js_value(node.kids[0])?;
        let p = self.out.address(self.out.heaps.properties, address, 0);
        let w = self.out.load64(p);
        let not_number = self.is_not_number(w);
        if num {
            self.speculate(not_number)?;
        } else {
            let unreadable = self.is_unreadable_slot(w);
            let bad = self.out.bit_and(not_number, unreadable);
            self.speculate(bad)?;
        }
        self.set_js_value(n, w);
        Ok(())
    }

    pub(super) fn compile_put_closure_var(&mut self, _n: NodeId, node: &Node, hops: u32, slot: u32, old_num: bool) -> LowerResult<()> {
        let address = self.low_js_value(node.kids[1])?;
        let v = self.low_js_value(node.kids[2])?;
        let p = self.out.address(self.out.heaps.properties, address, 0);
        if !old_num {
            let old = self.out.load64(p);
            let empty = self.out.equal_imm(old, EMPTY_BITS as i64);
            let accessor = self.is_cell_with_tag(old, T_ACC);
            let bad = self.out.bit_or(empty, accessor);
            self.speculate(bad)?;
        }
        let ty = self.graph.ty(node.kids[2].node());
        let primitive = SpecType(SpecType::NUMBER.0 | SpecType::BOOL.0 | SpecType::UNDEFINED.0 | SpecType::NULL.0);
        if !ty.within(primitive) {
            let (scope, _) = self.skip_scope(node.kids[0], hops, slot)?;
            self.emit_store_barrier(scope)?;
        }
        self.out.store64(v, p);
        Ok(())
    }
}
