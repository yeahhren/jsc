// Ported from JavaScriptCore b3/air/AirDominators.h and WTF wtf/Dominators.h, BSD-2-Clause, Copyright Apple Inc.

use crate::basic_block::BlockId;
use crate::cfg::{append_nodes_in_order, BitVector, BlockMap, BlockSet, ExtendedBlockWorklist, GraphOrder, GraphVisitOrder, CFG};
use crate::code::Code;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DominatorTreeChildOrder {
    IdomKids,
    ReversePostOrder,
}

#[derive(Clone, Default)]
struct LengauerTarjanBlockData {
    parent: Option<BlockId>,
    semi_number: u32,
    ancestor: Option<BlockId>,
    label: Option<BlockId>,
    bucket: Vec<BlockId>,
    dom: Option<BlockId>,
}

struct LengauerTarjan<'a> {
    graph: &'a CFG<'a>,
    data: BlockMap<LengauerTarjanBlockData>,
    block_by_pre_number: Vec<BlockId>,
}

impl<'a> LengauerTarjan<'a> {
    fn new(graph: &'a CFG<'a>) -> Self {
        let mut data: BlockMap<LengauerTarjanBlockData> = graph.new_map();
        let mut block_index = graph.num_nodes();
        while block_index > 0 {
            block_index -= 1;
            let Some(block) = graph.node(block_index) else { continue };
            data[block].semi_number = u32::MAX;
            data[block].label = Some(block);
        }
        LengauerTarjan { graph, data, block_by_pre_number: Vec::new() }
    }

    fn compute(&mut self) {
        self.compute_depth_first_pre_numbering();
        self.compute_semi_dominators_and_implicit_immediate_dominators();
        self.compute_explicit_immediate_dominators();
    }

    fn immediate_dominator(&self, block: BlockId) -> Option<BlockId> {
        self.data[block].dom
    }

    fn compute_depth_first_pre_numbering(&mut self) {
        let mut worklist: ExtendedBlockWorklist<usize> = ExtendedBlockWorklist::new();
        worklist.push(self.graph.root(), 0);
        while let Some(item) = worklist.pop() {
            let block = item.node;
            let successor_index = item.data;
            if successor_index == 0 {
                self.data[block].semi_number = self.block_by_pre_number.len() as u32;
                self.block_by_pre_number.push(block);
            }
            let num_successors = self.graph.num_successors(block);
            if successor_index < num_successors {
                let next_successor_index = successor_index + 1;
                if next_successor_index < num_successors {
                    worklist.force_push(block, next_successor_index);
                }
                let successor_block = self.graph.successor(block, successor_index);
                if worklist.push(successor_block, 0) {
                    self.data[successor_block].parent = Some(block);
                }
            }
        }
    }

    fn compute_semi_dominators_and_implicit_immediate_dominators(&mut self) {
        let mut current_pre_number = self.block_by_pre_number.len();
        while current_pre_number > 1 {
            current_pre_number -= 1;
            let block = self.block_by_pre_number[current_pre_number];
            for &predecessor_block in self.graph.predecessors(block) {
                let intermediate_block = self.eval(predecessor_block);
                let semi = self.data[intermediate_block].semi_number;
                self.data[block].semi_number = semi.min(self.data[block].semi_number);
            }
            let bucket_pre_number = self.data[block].semi_number as usize;
            debug_assert!(bucket_pre_number <= current_pre_number);
            let bucket_block = self.block_by_pre_number[bucket_pre_number];
            self.data[bucket_block].bucket.push(block);
            let parent = self.data[block].parent.expect("parent");
            self.link(parent, block);

            let bucket = std::mem::take(&mut self.data[parent].bucket);
            for &semi_dominee in &bucket {
                let possible_dominator = self.eval(semi_dominee);
                debug_assert!(self.block_by_pre_number[self.data[semi_dominee].semi_number as usize] == parent);
                if self.data[possible_dominator].semi_number < self.data[semi_dominee].semi_number {
                    self.data[semi_dominee].dom = Some(possible_dominator);
                } else {
                    self.data[semi_dominee].dom = Some(parent);
                }
            }
        }
    }

    fn compute_explicit_immediate_dominators(&mut self) {
        for current_pre_number in 1..self.block_by_pre_number.len() {
            let block = self.block_by_pre_number[current_pre_number];
            let semi_block = self.block_by_pre_number[self.data[block].semi_number as usize];
            if self.data[block].dom != Some(semi_block) {
                let dom = self.data[block].dom.expect("dom");
                self.data[block].dom = self.data[dom].dom;
            }
        }
    }

    fn link(&mut self, from: BlockId, to: BlockId) {
        self.data[to].ancestor = Some(from);
    }

    fn eval(&mut self, block: BlockId) -> BlockId {
        if self.data[block].ancestor.is_none() {
            return block;
        }
        self.compress(block);
        self.data[block].label.expect("label")
    }

    fn compress(&mut self, initial_block: BlockId) {
        let ancestor = self.data[initial_block].ancestor.expect("ancestor");
        if self.data[ancestor].ancestor.is_none() {
            return;
        }
        let mut stack: Vec<BlockId> = Vec::with_capacity(16);
        let mut block = Some(initial_block);
        while let Some(b) = block {
            stack.push(b);
            block = self.data[b].ancestor;
        }
        debug_assert!(stack.len() >= 2);
        let mut i = stack.len() - 2;
        while i > 0 {
            i -= 1;
            let block = stack[i];
            let ancestor_of_block = self.data[block].ancestor.expect("ancestor");
            let label_of_ancestor_of_block = self.data[ancestor_of_block].label.expect("label");
            let label_of_block = self.data[block].label.expect("label");
            if self.data[label_of_ancestor_of_block].semi_number < self.data[label_of_block].semi_number {
                self.data[block].label = Some(label_of_ancestor_of_block);
            }
            self.data[block].ancestor = self.data[ancestor_of_block].ancestor;
        }
    }
}

pub struct NaiveDominators {
    root: BlockId,
    results: Vec<BitVector>,
    index_of: BlockMap<u32>,
}

impl NaiveDominators {
    pub fn new(code: &Code) -> NaiveDominators {
        let graph = code.cfg();
        let num_blocks = graph.num_nodes() as usize;
        let root = graph.root();
        let mut index_of: BlockMap<u32> = graph.new_map();
        let mut results = vec![BitVector::new(num_blocks); num_blocks];
        let mut scratch = BitVector::new(num_blocks);
        for i in 0..num_blocks {
            if let Some(b) = graph.node(i as u32) {
                index_of[b] = i as u32;
            }
        }
        let root_index = graph.index(root) as usize;
        results[root_index].clear_all();
        results[root_index].quick_set(root_index);
        scratch.clear_all();
        for i in (0..num_blocks).rev() {
            if graph.node(i as u32).is_none() {
                continue;
            }
            scratch.quick_set(i);
        }
        for i in (0..num_blocks).rev() {
            match graph.node(i as u32) {
                Some(b) if b != root => results[i] = scratch.clone(),
                _ => {}
            }
        }
        let iterate_for_block = |results: &mut Vec<BitVector>, scratch: &mut BitVector, i: usize| -> bool {
            let Some(block) = graph.node(i as u32) else { return false };
            if block == root {
                return false;
            }
            scratch.set_all();
            for &pred in graph.predecessors(block) {
                let pred_index = graph.index(pred) as usize;
                scratch.filter(&results[pred_index]);
            }
            scratch.quick_set(i);
            if results[i] == *scratch {
                return false;
            }
            results[i] = scratch.clone();
            true
        };
        loop {
            let mut changed = false;
            for i in 0..num_blocks {
                changed |= iterate_for_block(&mut results, &mut scratch, i);
            }
            if !changed {
                break;
            }
            changed = false;
            for i in (0..num_blocks).rev() {
                changed |= iterate_for_block(&mut results, &mut scratch, i);
            }
            if !changed {
                break;
            }
        }
        NaiveDominators { root, results, index_of }
    }

    pub fn dominates(&self, from: BlockId, to: BlockId) -> bool {
        self.results[self.index_of[to] as usize].get(self.index_of[from] as usize)
    }

    pub fn root(&self) -> BlockId {
        self.root
    }
}

#[derive(Clone, Debug)]
struct BlockData {
    idom_parent: Option<BlockId>,
    idom_kids: Vec<BlockId>,
    pre_number: u32,
    post_number: u32,
}

impl Default for BlockData {
    fn default() -> Self {
        BlockData { idom_parent: None, idom_kids: Vec::new(), pre_number: u32::MAX, post_number: u32::MAX }
    }
}

pub struct Dominators {
    root: BlockId,
    data: BlockMap<BlockData>,
    successors: BlockMap<Vec<BlockId>>,
    reverse_post_order_number: BlockMap<u32>,
    nodes: Vec<Option<BlockId>>,
}

impl Dominators {
    pub fn new(code: &Code) -> Dominators {
        Self::with_self_check(code, false)
    }

    pub fn with_self_check(code: &Code, self_check: bool) -> Dominators {
        let graph = code.cfg();
        let mut lengauer_tarjan = LengauerTarjan::new(&graph);
        lengauer_tarjan.compute();

        let mut data: BlockMap<BlockData> = graph.new_map();
        let mut successors: BlockMap<Vec<BlockId>> = graph.new_map();
        let mut nodes = Vec::with_capacity(graph.num_nodes() as usize);
        for block_index in 0..graph.num_nodes() {
            let node = graph.node(block_index);
            nodes.push(node);
            if let Some(b) = node {
                successors[b] = graph.successors(b).collect();
            }
        }

        let mut block_index = graph.num_nodes();
        while block_index > 0 {
            block_index -= 1;
            let Some(block) = graph.node(block_index) else { continue };
            let idom_block = lengauer_tarjan.immediate_dominator(block);
            data[block].idom_parent = idom_block;
            if let Some(idom_block) = idom_block {
                data[idom_block].idom_kids.push(block);
            }
        }

        let mut next_pre_number = 0u32;
        let mut next_post_number = 0u32;
        let mut worklist: Vec<(BlockId, GraphVisitOrder)> = vec![(graph.root(), GraphVisitOrder::Pre)];
        while let Some((node, order)) = worklist.pop() {
            match order {
                GraphVisitOrder::Pre => {
                    data[node].pre_number = next_pre_number;
                    next_pre_number += 1;
                    worklist.push((node, GraphVisitOrder::Post));
                    for &kid in &data[node].idom_kids {
                        worklist.push((kid, GraphVisitOrder::Pre));
                    }
                }
                GraphVisitOrder::Post => {
                    data[node].post_number = next_post_number;
                    next_post_number += 1;
                }
            }
        }

        let mut post_order = Vec::new();
        append_nodes_in_order(&graph, GraphOrder::PostOrder, &mut post_order);
        let mut reverse_post_order_number: BlockMap<u32> = BlockMap::with_value(code.block_storage_size(), u32::MAX);
        for (i, &b) in post_order.iter().rev().enumerate() {
            reverse_post_order_number[b] = i as u32;
        }

        let result = Dominators { root: graph.root(), data, successors, reverse_post_order_number, nodes };

        if self_check {
            let naive_dominators = NaiveDominators::new(code);
            let mut errors: Vec<String> = Vec::new();
            for &from in result.nodes.iter().flatten() {
                for &to in result.nodes.iter().flatten() {
                    if result.dominates(from, to) != naive_dominators.dominates(from, to) {
                        errors.push(format!(
                            "Lengauer-Tarjan's dominates({:?}, {:?}) is {} but naive is {}",
                            from,
                            to,
                            result.dominates(from, to),
                            naive_dominators.dominates(from, to)
                        ));
                    }
                }
            }
            if !errors.is_empty() {
                panic!("Dominators self check failed:\n{}\nGraph:\n{:?}\nLengauer-Tarjan Dominators:\n{}", errors.join("\n"), code, result);
            }
        }
        result
    }

    pub fn root(&self) -> BlockId {
        self.root
    }

    fn knows(&self, block: BlockId) -> bool {
        (block.0 as usize) < self.data.size()
    }

    pub fn strictly_dominates(&self, from: BlockId, to: BlockId) -> bool {
        let to_data = &self.data[to];
        let from_data = &self.data[from];
        to_data.pre_number > from_data.pre_number && to_data.post_number < from_data.post_number
    }

    pub fn dominates(&self, from: BlockId, to: BlockId) -> bool {
        from == to || self.strictly_dominates(from, to)
    }

    pub fn idom(&self, block: BlockId) -> Option<BlockId> {
        if !self.knows(block) {
            return None;
        }
        self.data[block].idom_parent
    }

    pub fn immediate_dominator_of(&self, block: BlockId) -> Option<BlockId> {
        self.idom(block)
    }

    pub fn idom_kids(&self, block: BlockId) -> &[BlockId] {
        &self.data[block].idom_kids
    }

    pub fn dominator_tree_children(&self, block: BlockId) -> &[BlockId] {
        self.idom_kids(block)
    }

    pub fn for_all_strict_dominators_of(&self, to: BlockId, mut functor: impl FnMut(BlockId)) {
        let mut block = self.data[to].idom_parent;
        while let Some(b) = block {
            functor(b);
            block = self.data[b].idom_parent;
        }
    }

    pub fn for_all_dominators_of(&self, to: BlockId, mut functor: impl FnMut(BlockId)) {
        let mut block = Some(to);
        while let Some(b) = block {
            functor(b);
            block = self.data[b].idom_parent;
        }
    }

    pub fn for_all_blocks_strictly_dominated_by(&self, from: BlockId, mut functor: impl FnMut(BlockId)) {
        let mut worklist: Vec<BlockId> = Vec::with_capacity(16);
        worklist.extend_from_slice(&self.data[from].idom_kids);
        while let Some(block) = worklist.pop() {
            functor(block);
            worklist.extend_from_slice(&self.data[block].idom_kids);
        }
    }

    pub fn for_all_blocks_dominated_by(&self, from: BlockId, mut functor: impl FnMut(BlockId)) {
        let mut worklist: Vec<BlockId> = Vec::with_capacity(16);
        worklist.push(from);
        while let Some(block) = worklist.pop() {
            functor(block);
            worklist.extend_from_slice(&self.data[block].idom_kids);
        }
    }

    pub fn strict_dominators_of(&self, to: BlockId) -> BlockSet {
        let mut result = BlockSet::new();
        self.for_all_strict_dominators_of(to, |node| {
            result.add(node);
        });
        result
    }

    pub fn dominators_of(&self, to: BlockId) -> BlockSet {
        let mut result = BlockSet::new();
        self.for_all_dominators_of(to, |node| {
            result.add(node);
        });
        result
    }

    pub fn blocks_strictly_dominated_by(&self, from: BlockId) -> BlockSet {
        let mut result = BlockSet::new();
        self.for_all_blocks_strictly_dominated_by(from, |node| {
            result.add(node);
        });
        result
    }

    pub fn blocks_dominated_by(&self, from: BlockId) -> BlockSet {
        let mut result = BlockSet::new();
        self.for_all_blocks_dominated_by(from, |node| {
            result.add(node);
        });
        result
    }

    pub fn for_all_blocks_in_dominance_frontier_of(&self, from: BlockId, mut functor: impl FnMut(BlockId)) {
        let mut set = BlockSet::new();
        self.for_all_blocks_in_dominance_frontier_of_impl(from, |block| {
            if set.add(block) {
                functor(block);
            }
        });
    }

    pub fn dominance_frontier_of(&self, from: BlockId) -> BlockSet {
        let mut result = BlockSet::new();
        self.for_all_blocks_in_dominance_frontier_of_impl(from, |node| {
            result.add(node);
        });
        result
    }

    pub fn for_all_blocks_in_iterated_dominance_frontier_of(&self, from: &[BlockId], mut functor: impl FnMut(BlockId)) {
        self.for_all_blocks_in_pruned_iterated_dominance_frontier_of(from, |block| {
            functor(block);
            true
        });
    }

    pub fn for_all_blocks_in_pruned_iterated_dominance_frontier_of(&self, from: &[BlockId], mut functor: impl FnMut(BlockId) -> bool) {
        let mut set = BlockSet::new();
        self.for_all_blocks_in_iterated_dominance_frontier_of_impl(from, |block| {
            if !set.add(block) {
                return false;
            }
            functor(block)
        });
    }

    pub fn iterated_dominance_frontier_of(&self, from: &[BlockId]) -> BlockSet {
        let mut result = BlockSet::new();
        self.for_all_blocks_in_iterated_dominance_frontier_of_impl(from, |node| result.add(node));
        result
    }

    fn for_all_blocks_in_dominance_frontier_of_impl(&self, from: BlockId, mut functor: impl FnMut(BlockId)) {
        self.for_all_blocks_dominated_by(from, |block| {
            for &to in &self.successors[block] {
                if !self.strictly_dominates(from, to) {
                    functor(to);
                }
            }
        });
    }

    fn for_all_blocks_in_iterated_dominance_frontier_of_impl(&self, from: &[BlockId], mut functor: impl FnMut(BlockId) -> bool) {
        let mut worklist: Vec<BlockId> = from.to_vec();
        while let Some(block) = worklist.pop() {
            self.for_all_blocks_in_dominance_frontier_of_impl(block, |other_block| {
                if functor(other_block) {
                    worklist.push(other_block);
                }
            });
        }
    }

    pub fn for_all_blocks_in_dominator_tree_pre_order(
        &self,
        child_order: DominatorTreeChildOrder,
        mut pre: impl FnMut(BlockId),
        mut post: impl FnMut(BlockId),
    ) {
        let mut worklist: Vec<(BlockId, GraphVisitOrder)> = vec![(self.root, GraphVisitOrder::Pre)];
        let mut kids: Vec<BlockId> = Vec::new();
        while let Some((node, order)) = worklist.pop() {
            match order {
                GraphVisitOrder::Pre => {
                    pre(node);
                    worklist.push((node, GraphVisitOrder::Post));
                    kids.clear();
                    kids.extend_from_slice(&self.data[node].idom_kids);
                    if child_order == DominatorTreeChildOrder::ReversePostOrder {
                        kids.sort_by_key(|&k| self.reverse_post_order_number[k]);
                    }
                    for &kid in kids.iter().rev() {
                        worklist.push((kid, GraphVisitOrder::Pre));
                    }
                }
                GraphVisitOrder::Post => post(node),
            }
        }
    }

    pub fn for_all_blocks_in_dominator_tree_pre_order_default(&self, pre: impl FnMut(BlockId), post: impl FnMut(BlockId)) {
        self.for_all_blocks_in_dominator_tree_pre_order(DominatorTreeChildOrder::IdomKids, pre, post)
    }

    pub fn pre_number(&self, block: BlockId) -> u32 {
        self.data[block].pre_number
    }

    pub fn post_number(&self, block: BlockId) -> u32 {
        self.data[block].post_number
    }
}

impl std::fmt::Display for Dominators {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for &block in self.nodes.iter().flatten() {
            let data = &self.data[block];
            writeln!(
                f,
                "    Block #{}: idom = {:?}, idomKids = [{:?}], pre/post = {}/{}",
                block.0, data.idom_parent, data.idom_kids, data.pre_number, data.post_number
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::basic_block::FrequentedBlock;

    fn edge(code: &mut Code, from: BlockId, to: BlockId) {
        code.block_mut(from).successors.push(FrequentedBlock::new(to));
    }

    #[test]
    fn diamond_and_loop() {
        let mut code = Code::new(2);
        let a = code.add_block(1.0);
        let b = code.add_block(1.0);
        let c = code.add_block(1.0);
        let d = code.add_block(1.0);
        let e = code.add_block(1.0);
        edge(&mut code, a, b);
        edge(&mut code, a, c);
        edge(&mut code, b, d);
        edge(&mut code, c, d);
        edge(&mut code, d, e);
        edge(&mut code, e, d);
        code.reset_reachability();
        let dominators = Dominators::with_self_check(&code, true);
        assert_eq!(dominators.idom(a), None);
        assert_eq!(dominators.idom(b), Some(a));
        assert_eq!(dominators.idom(c), Some(a));
        assert_eq!(dominators.idom(d), Some(a));
        assert_eq!(dominators.idom(e), Some(d));
        assert!(dominators.strictly_dominates(a, e));
        assert!(!dominators.dominates(b, d));
        let frontier: Vec<BlockId> = dominators.dominance_frontier_of(b).iter().collect();
        assert_eq!(frontier, vec![d]);
        let frontier: Vec<BlockId> = dominators.dominance_frontier_of(e).iter().collect();
        assert_eq!(frontier, vec![d]);
    }
}
