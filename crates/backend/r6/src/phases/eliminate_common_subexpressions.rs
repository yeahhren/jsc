// Ported from JavaScriptCore b3/B3EliminateCommonSubexpressions.cpp, BSD-2-Clause, Copyright Apple Inc.

use super::break_critical_edges;
use super::pure_cse::PureCSE;
use crate::dominators::Dominators;
use crate::effects::Mutability;
use crate::heap::{HeapRange, HeapSet};
use crate::insertion_set::InsertionSet;
use crate::opcode::*;
use crate::origin::Origin;
use crate::procedure::Procedure;
use crate::ssa_calculator::{SsaCalculator, SsaVariable};
use crate::types::Type;
use crate::value::{BlockId, ValueId};
use overture_air::fx::{HashMap, HashSet};
use std::sync::Arc;

type MemoryMatches = Vec<ValueId>;

fn is_memory_value(proc: &Procedure, value: ValueId) -> bool {
    proc.try_value(value).is_some_and(|v| is_memory_access(v.opcode()) && v.memory().is_some())
}

#[derive(Default, Clone)]
struct MemoryValueMap {
    map: HashMap<ValueId, Vec<ValueId>>,
}

impl MemoryValueMap {
    fn add(&mut self, proc: &Procedure, memory: ValueId) {
        let matches = self.map.entry(proc.value(memory).last_child()).or_default();
        if matches.contains(&memory) {
            return;
        }
        matches.push(memory);
    }
    fn remove_if(&mut self, proc: &Procedure, functor: impl Fn(&Procedure, ValueId) -> bool) {
        self.map.retain(|_, matches| {
            matches.retain(|&value| is_memory_value(proc, value) && !functor(proc, value));
            !matches.is_empty()
        });
    }
    fn find(&self, proc: &Procedure, ptr: ValueId, functor: &dyn Fn(&Procedure, ValueId) -> bool) -> Option<ValueId> {
        let matches = self.map.get(&ptr)?;
        matches.iter().copied().find(|&candidate| is_memory_value(proc, candidate) && functor(proc, candidate))
    }
}

#[derive(Default, Clone)]
struct RangeSet {
    ranges: Vec<HeapRange>,
}

impl RangeSet {
    fn add_range(&mut self, range: HeapRange) {
        if !range.is_set() {
            return;
        }
        if self.ranges.iter().any(|r| r.contains(&range)) {
            return;
        }
        self.ranges.retain(|r| !range.contains(r));
        self.ranges.push(range);
    }
    fn add(&mut self, set: &HeapSet) {
        for &range in set.ranges() {
            self.add_range(range);
        }
    }
    fn overlaps(&self, range: &HeapRange) -> bool {
        self.ranges.iter().any(|r| r.overlaps(range))
    }
}

#[derive(Default, Clone)]
struct ImpureBlockData {
    reads: RangeSet,
    writes: RangeSet,
    fence: bool,
    writes_pinned: bool,
    memory_stores_at_head: MemoryValueMap,
    memory_values_at_tail: MemoryValueMap,
    candidate_wasm_addresses_at_tail: HashMap<ValueId, ValueId>,
}

struct PendingResolution {
    placeholder: ValueId,
    use_block: BlockId,
    var: SsaVariable,
}

struct BlockWorklist {
    seen: HashSet<BlockId>,
    stack: Vec<BlockId>,
}

impl BlockWorklist {
    fn new() -> BlockWorklist {
        BlockWorklist { seen: HashSet::default(), stack: Vec::new() }
    }
    fn push_all(&mut self, blocks: impl IntoIterator<Item = BlockId>) {
        for block in blocks {
            if self.seen.insert(block) {
                self.stack.push(block);
            }
        }
    }
    fn pop(&mut self) -> Option<BlockId> {
        self.stack.pop()
    }
}

type Filter<'f> = &'f dyn Fn(&Procedure, ValueId) -> bool;
type Replace<'f> = &'f dyn Fn(&mut Procedure, ValueId, &mut Vec<ValueId>) -> Option<ValueId>;

struct Cse<'a> {
    proc: &'a mut Procedure,
    dominators: Arc<Dominators>,
    pure_cse: PureCSE,
    impure_block_data: Vec<ImpureBlockData>,
    data: ImpureBlockData,
    block: BlockId,
    index: usize,
    value: ValueId,
    sets: HashMap<ValueId, Vec<ValueId>>,
    matched: HashSet<ValueId>,
    blocks_with_sets: HashSet<BlockId>,
    insertion_set: InsertionSet,
    ssa: SsaCalculator,
    pending_resolutions: Vec<PendingResolution>,
    changed: bool,
}

fn clobber(proc: &Procedure, data: &mut ImpureBlockData, writes: &HeapSet) {
    data.writes.add(writes);
    data.memory_values_at_tail.remove_if(proc, |proc, memory| {
        let m = proc.value(memory).memory().unwrap();
        if m.reads_mutability == Mutability::Immutable {
            return false;
        }
        writes.overlaps_range(&m.range)
    });
}

impl<'a> Cse<'a> {
    fn block_data(&mut self, block: BlockId) -> &mut ImpureBlockData {
        if block.index() >= self.impure_block_data.len() {
            self.impure_block_data.resize(block.index() + 1, ImpureBlockData::default());
        }
        &mut self.impure_block_data[block.index()]
    }

    fn run(&mut self) -> bool {
        for block in self.proc.block_order().to_vec() {
            let mut data = ImpureBlockData::default();
            for value in self.proc.block(block).values.clone() {
                let effects = self.proc.effects_of(value);
                let memory = self.proc.value(value).memory().filter(|_| is_memory_access(self.proc.opcode(value))).cloned();
                if let Some(m) = &memory {
                    if is_store(self.proc.opcode(value)) && !data.reads.overlaps(&m.range) && !data.writes.overlaps(&m.range) && (!data.fence || !m.has_fence()) {
                        data.memory_stores_at_head.add(self.proc, value);
                    }
                }
                data.reads.add(&effects.reads);
                if effects.writes.is_set() {
                    clobber(self.proc, &mut data, &effects.writes);
                }
                data.fence |= effects.fence;
                if memory.is_some() {
                    data.memory_values_at_tail.add(self.proc, value);
                }
                if self.proc.opcode(value) == WasmAddress {
                    data.candidate_wasm_addresses_at_tail.insert(self.proc.child(value, 0), value);
                }
                if effects.writes_pinned {
                    data.writes_pinned = true;
                    data.candidate_wasm_addresses_at_tail.clear();
                }
            }
            *self.block_data(block) = data;
        }

        self.perform_cse(None);

        let loops = self.proc.natural_loops();
        if loops.num_loops() != 0 {
            let mut loop_blocks: HashSet<BlockId> = HashSet::default();
            for l in loops.loops() {
                loop_blocks.insert(l.header);
                for j in 0..l.size() {
                    loop_blocks.insert(l.at(j));
                }
            }
            self.perform_cse(Some(&loop_blocks));
        }

        self.finalize();
        self.changed
    }

    fn perform_cse(&mut self, filter: Option<&HashSet<BlockId>>) {
        let mut order = self.proc.blocks_in_post_order();
        order.reverse();
        for block in order {
            self.block = block;
            if let Some(filter) = filter {
                if !filter.contains(&block) {
                    continue;
                }
            }
            self.index = 0;
            while self.index < self.proc.block(block).size() {
                self.value = self.proc.block(block).at(self.index);
                self.process();
                self.index += 1;
            }
            self.insertion_set.execute(self.proc, block);
            let data = std::mem::take(&mut self.data);
            *self.block_data(block) = data;
        }
    }

    fn finalize(&mut self) {
        if self.pending_resolutions.is_empty() {
            debug_assert!(self.sets.is_empty());
            return;
        }
        let dominators = self.dominators.clone();
        let types: Vec<(Type, Origin)> =
            self.pending_resolutions.iter().map(|r| (self.proc.ty(r.placeholder), self.proc.value(r.placeholder).origin)).collect();
        self.ssa.compute_phis(self.proc, &dominators, |proc, var, _| {
            let (ty, origin) = types[var.index()];
            Some(proc.add_phi(ty, origin))
        });

        for block in self.proc.blocks_in_pre_order() {
            for phi_def in self.ssa.phis_for_block(block) {
                let phi = self.ssa.def(phi_def).value;
                self.insertion_set.insert_value(0, phi);
            }
            if self.blocks_with_sets.contains(&block) {
                for value_index in 0..self.proc.block(block).size() {
                    let value = self.proc.block(block).at(value_index);
                    if !self.matched.contains(&value) {
                        continue;
                    }
                    if let Some(extras) = self.sets.get(&value) {
                        for &extra in extras {
                            self.insertion_set.insert_value(value_index + 1, extra);
                        }
                    }
                }
            }
            if self.proc.block(block).size() != 0 {
                let upsilon_index = self.proc.block(block).size() - 1;
                let upsilon_origin = self.proc.value(self.proc.block(block).last()).origin;
                for successor in self.proc.successor_blocks(block) {
                    for phi_def in self.ssa.phis_for_block(successor) {
                        let def = *self.ssa.def(phi_def);
                        let reaching = self.ssa.reaching_def_at_tail(&dominators, block, def.variable);
                        let upsilon_child = match reaching {
                            Some(r) => self.proc.fold_identity(self.ssa.def(r).value),
                            None => {
                                let ty = self.proc.ty(self.pending_resolutions[def.variable.index()].placeholder);
                                self.insertion_set.insert_bottom(self.proc, upsilon_index, upsilon_origin, ty)
                            }
                        };
                        let upsilon = self.proc.add_upsilon(upsilon_origin, upsilon_child, Some(def.value));
                        self.insertion_set.insert_value(upsilon_index, upsilon);
                    }
                }
            }
            self.insertion_set.execute(self.proc, block);
        }

        for i in 0..self.pending_resolutions.len() {
            let (placeholder, use_block, var) = {
                let r = &self.pending_resolutions[i];
                (r.placeholder, r.use_block, r.var)
            };
            let mut reaching_value = None;
            for phi_def in self.ssa.phis_for_block(use_block) {
                if self.ssa.def(phi_def).variable == var {
                    reaching_value = Some(self.ssa.def(phi_def).value);
                    break;
                }
            }
            let reaching_value = match reaching_value {
                Some(v) => v,
                None => {
                    let def = self.ssa.reaching_def_at_head(&dominators, use_block, var).expect("reaching def");
                    self.ssa.def(def).value
                }
            };
            let folded = self.proc.fold_identity(reaching_value);
            self.proc.replace_with_identity(placeholder, folded);
        }
    }

    fn process(&mut self) {
        let value = self.value;
        self.proc.perform_substitution(value);
        let dominators = self.dominators.clone();
        if self.pure_cse.process(self.proc, value, &dominators) {
            self.changed = true;
            return;
        }

        if self.proc.opcode(value) == WasmAddress {
            self.process_wasm_address_value(value);
            return;
        }

        let effects = self.proc.effects_of(value);
        if effects.writes_pinned {
            self.data.writes_pinned = true;
            self.data.candidate_wasm_addresses_at_tail.clear();
        }

        let is_memory = is_memory_value(self.proc, value);
        if is_memory && self.process_memory_before_clobber(value) {
            return;
        }

        if effects.writes.is_set() {
            clobber(self.proc, &mut self.data, &effects.writes);
        }

        if is_memory {
            self.process_memory_after_clobber(value);
        }

        self.data.reads.add(&effects.reads);
    }

    fn process_memory_before_clobber(&mut self, memory: ValueId) -> bool {
        let value = self.proc.child(memory, 0);
        let ptr = self.proc.value(memory).last_child();
        let (range, offset) = {
            let m = self.proc.value(memory).memory().unwrap();
            (m.range, m.offset)
        };
        let (store_opcode, zext, sext) = match self.proc.opcode(memory) {
            Store8 => (Store8, Load8Z, Load8S),
            Store16 => (Store16, Load16Z, Load16S),
            Store => (Store, Load, Load),
            _ => return false,
        };
        let filter = move |proc: &Procedure, candidate: ValueId| -> bool {
            let c = proc.value(candidate);
            c.memory().unwrap().offset == offset
                && ((c.opcode() == store_opcode && proc.child(candidate, 0) == value) || ((c.opcode() == zext || c.opcode() == sext) && candidate == value))
        };
        self.handle_store_before_clobber(ptr, range, &filter)
    }

    fn process_memory_after_clobber(&mut self, memory: ValueId) {
        let ptr = self.proc.value(memory).last_child();
        let (range, offset, access_width) = {
            let m = self.proc.value(memory).memory().unwrap();
            (m.range, m.offset, m.access_width)
        };
        let ty = self.proc.ty(memory);
        let origin = self.proc.value(memory).origin;
        match self.proc.opcode(memory) {
            Load8Z | Load16Z => {
                let (load_opcode, store_opcode, mask) = if self.proc.opcode(memory) == Load8Z { (Load8Z, Store8, 0xff) } else { (Load16Z, Store16, 0xffff) };
                let filter = move |proc: &Procedure, candidate: ValueId| -> bool {
                    let c = proc.value(candidate);
                    c.memory().unwrap().offset == offset && (c.opcode() == load_opcode || c.opcode() == store_opcode)
                };
                let replace = move |proc: &mut Procedure, m: ValueId, fixups: &mut Vec<ValueId>| -> Option<ValueId> {
                    if proc.opcode(m) == store_opcode {
                        let mask = proc.add_const32(origin, mask);
                        fixups.push(mask);
                        let child = proc.child(m, 0);
                        let zext = proc.new_value(BitAnd, origin, &[child, mask]);
                        fixups.push(zext);
                        return Some(zext);
                    }
                    None
                };
                self.handle_memory_value(ptr, range, &filter, &replace);
            }
            Load8S | Load16S => {
                let (load_opcode, store_opcode, ext) = if self.proc.opcode(memory) == Load8S { (Load8S, Store8, SExt8) } else { (Load16S, Store16, SExt16) };
                let filter = move |proc: &Procedure, candidate: ValueId| -> bool {
                    let c = proc.value(candidate);
                    c.memory().unwrap().offset == offset && (c.opcode() == load_opcode || c.opcode() == store_opcode)
                };
                let replace = move |proc: &mut Procedure, m: ValueId, fixups: &mut Vec<ValueId>| -> Option<ValueId> {
                    if proc.opcode(m) == store_opcode {
                        let child = proc.child(m, 0);
                        let sext = proc.new_value(ext, origin, &[child]);
                        fixups.push(sext);
                        return Some(sext);
                    }
                    None
                };
                self.handle_memory_value(ptr, range, &filter, &replace);
            }
            Load => {
                let filter = move |proc: &Procedure, candidate: ValueId| -> bool {
                    let c = proc.value(candidate);
                    if c.memory().unwrap().offset != offset {
                        return false;
                    }
                    if c.opcode() == Load && (c.ty() == ty || (c.ty() == Type::Int64 && ty == Type::Int32)) {
                        return true;
                    }
                    if c.opcode() == Store {
                        let child_ty = proc.ty(proc.child(candidate, 0));
                        if child_ty == ty || (child_ty == Type::Int64 && ty == Type::Int32) {
                            return true;
                        }
                    }
                    false
                };
                let replace = move |proc: &mut Procedure, m: ValueId, fixups: &mut Vec<ValueId>| -> Option<ValueId> {
                    if proc.opcode(m) == Load {
                        if proc.ty(m) == ty {
                            return None;
                        }
                        if proc.ty(m) == Type::Int64 && ty == Type::Int32 {
                            let trunc = proc.new_value(Trunc, origin, &[m]);
                            fixups.push(trunc);
                            return Some(trunc);
                        }
                    }
                    if proc.opcode(m) == Store {
                        let child = proc.child(m, 0);
                        if proc.ty(child) == ty {
                            return None;
                        }
                        if proc.ty(child) == Type::Int64 && ty == Type::Int32 {
                            let trunc = proc.new_value(Trunc, origin, &[child]);
                            fixups.push(trunc);
                            return Some(trunc);
                        }
                    }
                    None
                };
                self.handle_memory_value(ptr, range, &filter, &replace);
            }
            Store8 | Store16 => {
                let store_opcode = self.proc.opcode(memory);
                let filter = move |proc: &Procedure, candidate: ValueId| -> bool {
                    let c = proc.value(candidate);
                    c.opcode() == store_opcode && c.memory().unwrap().offset == offset
                };
                self.handle_store_after_clobber(ptr, range, &filter);
            }
            Store => {
                let clobber_width = access_width;
                let filter = move |proc: &Procedure, candidate: ValueId| -> bool {
                    let c = proc.value(candidate);
                    let m = c.memory().unwrap();
                    c.opcode() == Store && m.offset == offset && (m.access_width == clobber_width || (m.access_width > clobber_width && !c.traps()))
                };
                self.handle_store_after_clobber(ptr, range, &filter);
            }
            _ => {}
        }
    }

    fn handle_store_before_clobber(&mut self, ptr: ValueId, range: HeapRange, filter: Filter<'_>) -> bool {
        let matches = self.find_memory_value(ptr, range, filter, Mutability::Mutable);
        if matches.is_empty() {
            return false;
        }
        self.proc.replace_with_nop(self.value);
        self.changed = true;
        true
    }

    fn handle_store_after_clobber(&mut self, ptr: ValueId, range: HeapRange, filter: Filter<'_>) {
        if !self.proc.value(self.value).traps() && self.find_store_after_clobber(ptr, range, filter) {
            self.proc.replace_with_nop(self.value);
            self.changed = true;
            return;
        }
        self.data.memory_values_at_tail.add(self.proc, self.value);
    }

    fn find_store_after_clobber(&mut self, ptr: ValueId, range: HeapRange, filter: Filter<'_>) -> bool {
        if self.proc.value(self.value).memory().unwrap().has_fence() {
            return false;
        }
        let block = self.block;
        for index in self.index + 1..self.proc.block(block).size() {
            let value = self.proc.block(block).at(index);
            if is_memory_value(self.proc, value) && self.proc.value(value).last_child() == ptr && filter(self.proc, value) {
                return true;
            }
            let effects = self.proc.effects_of(value);
            if effects.reads.overlaps_range(&range) || effects.writes.overlaps_range(&range) {
                return false;
            }
        }
        if self.proc.block(block).num_successors() == 0 {
            return false;
        }
        let mut worklist = BlockWorklist::new();
        worklist.push_all(self.proc.successor_blocks(block));
        let ptr_owner = self.proc.value(ptr).owner;
        while let Some(b) = worklist.pop() {
            if Some(b) == ptr_owner {
                return false;
            }
            let data = self.block_data(b).clone();
            let m = data.memory_stores_at_head.find(self.proc, ptr, filter);
            if m.is_some() && m != Some(self.value) {
                continue;
            }
            if data.writes.overlaps(&range) || data.reads.overlaps(&range) {
                return false;
            }
            if self.proc.block(b).num_successors() == 0 {
                return false;
            }
            worklist.push_all(self.proc.successor_blocks(b));
        }
        true
    }

    fn handle_memory_value(&mut self, ptr: ValueId, range: HeapRange, filter: Filter<'_>, replace: Replace<'_>) {
        let matches = self.find_memory_value(ptr, range, filter, Mutability::Mutable);
        if self.replace_memory_value(&matches, replace) {
            return;
        }
        self.data.memory_values_at_tail.add(self.proc, self.value);
    }

    fn replace_memory_value(&mut self, matches: &MemoryMatches, replace: Replace<'_>) -> bool {
        if matches.is_empty() {
            return false;
        }
        self.changed = true;
        if matches.len() == 1 {
            let dominating_match = matches[0];
            let owner = self.proc.value(dominating_match).owner.unwrap();
            assert!(self.dominators.dominates(owner, self.block));
            let mut extra_values = Vec::new();
            if let Some(value) = replace(self.proc, dominating_match, &mut extra_values) {
                for extra_value in extra_values {
                    self.insertion_set.insert_value(self.index, extra_value);
                }
                self.proc.replace_with_identity(self.value, value);
            } else if is_store(self.proc.opcode(dominating_match)) {
                let child = self.proc.child(dominating_match, 0);
                self.proc.replace_with_identity(self.value, child);
            } else {
                self.proc.replace_with_identity(self.value, dominating_match);
            }
            return true;
        }

        let var = self.ssa.new_variable();
        let (origin, ty) = (self.proc.value(self.value).origin, self.proc.ty(self.value));
        let placeholder = self.proc.add_bottom(origin, ty);
        self.insertion_set.insert_value(self.index, placeholder);
        self.proc.replace_with_identity(self.value, placeholder);
        for &m in matches {
            let owner = self.proc.value(m).owner.unwrap();
            self.blocks_with_sets.insert(owner);
            let mut extras = self.sets.remove(&m).unwrap_or_default();
            self.matched.insert(m);
            let value = match replace(self.proc, m, &mut extras) {
                Some(v) => v,
                None => {
                    if is_store(self.proc.opcode(m)) {
                        self.proc.child(m, 0)
                    } else {
                        m
                    }
                }
            };
            self.sets.insert(m, extras);
            self.ssa.new_def(var, owner, value);
        }
        self.pending_resolutions.push(PendingResolution { placeholder, use_block: self.block, var });
        debug_assert_eq!(var.index(), self.pending_resolutions.len() - 1);
        true
    }

    fn find_memory_value(&mut self, ptr: ValueId, range: HeapRange, filter: Filter<'_>, reads_mutability: Mutability) -> MemoryMatches {
        if self.proc.value(self.value).memory().unwrap().has_fence() {
            return Vec::new();
        }
        if let Some(m) = self.data.memory_values_at_tail.find(self.proc, ptr, filter) {
            return vec![m];
        }
        if reads_mutability != Mutability::Immutable && self.data.writes.overlaps(&range) {
            return Vec::new();
        }
        let mut worklist = BlockWorklist::new();
        worklist.push_all(self.proc.predecessors(self.block));
        let mut matches = Vec::new();
        while let Some(block) = worklist.pop() {
            let data = self.block_data(block).clone();
            let m = data.memory_values_at_tail.find(self.proc, ptr, filter);
            if let Some(m) = m {
                if m != self.value {
                    matches.push(m);
                    continue;
                }
            }
            if reads_mutability != Mutability::Immutable && data.writes.overlaps(&range) {
                return Vec::new();
            }
            if self.proc.block(block).num_predecessors() == 0 {
                return Vec::new();
            }
            worklist.push_all(self.proc.predecessors(block));
        }
        matches
    }

    fn process_wasm_address_value(&mut self, wasm_address: ValueId) {
        let ptr = self.proc.child(wasm_address, 0);
        if let Some(&replacement) = self.data.candidate_wasm_addresses_at_tail.get(&ptr) {
            self.proc.replace_with_identity(wasm_address, replacement);
            self.changed = true;
            return;
        }
        let finish = |this: &mut Self| {
            this.data.candidate_wasm_addresses_at_tail.insert(ptr, wasm_address);
        };
        if self.data.writes_pinned {
            finish(self);
            return;
        }
        let mut candidate_replacement = None;
        let mut dominator = None;
        for block in self.dominators.strict_dominators_of(self.block) {
            if candidate_replacement.is_some() {
                break;
            }
            if let Some(&replacement) = self.block_data(block).candidate_wasm_addresses_at_tail.get(&ptr) {
                candidate_replacement = Some(replacement);
                dominator = Some(block);
            }
        }
        let Some(mut replacement) = candidate_replacement.map(Some) else {
            finish(self);
            return;
        };
        let mut worklist = BlockWorklist::new();
        worklist.push_all(self.proc.predecessors(self.block));
        while let Some(block) = worklist.pop() {
            if Some(block) == dominator {
                continue;
            }
            if self.block_data(block).writes_pinned {
                replacement = None;
                break;
            }
            worklist.push_all(self.proc.predecessors(block));
        }
        if let Some(replacement) = replacement {
            self.proc.replace_with_identity(wasm_address, replacement);
            self.changed = true;
        }
        finish(self);
    }
}

pub fn eliminate_common_subexpressions(proc: &mut Procedure) -> bool {
    proc.set_last_phase_name("eliminateCommonSubexpressions");
    break_critical_edges(proc);
    proc.reset_value_owners();
    let dominators = proc.dominators();
    let ssa = SsaCalculator::new(proc);
    let root = proc.root();
    let mut cse = Cse {
        proc,
        dominators,
        pure_cse: PureCSE::new(),
        impure_block_data: Vec::new(),
        data: ImpureBlockData::default(),
        block: root,
        index: 0,
        value: ValueId(0),
        sets: HashMap::default(),
        matched: HashSet::default(),
        blocks_with_sets: HashSet::default(),
        insertion_set: InsertionSet::new(),
        ssa,
        pending_resolutions: Vec::new(),
        changed: false,
    };
    cse.run()
}
