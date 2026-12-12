// Ported from JavaScriptCore b3/air/AirNaturalLoops.h and WTF wtf/NaturalLoops.h, BSD-2-Clause, Copyright Apple Inc.

use crate::basic_block::BlockId;
use crate::cfg::{BitVector, BlockMap};
use crate::code::Code;
use crate::dominators::Dominators;

const INNER_MOST_LOOP_INDICES: usize = 2;
type InnerMostLoopIndices = [u32; INNER_MOST_LOOP_INDICES];

#[derive(Clone, Debug)]
pub struct NaturalLoop {
    header: BlockId,
    body: Vec<BlockId>,
    outer_loop_index: u32,
    index: u32,
}

impl NaturalLoop {
    fn new(header: BlockId, index: u32) -> NaturalLoop {
        NaturalLoop { header, body: Vec::with_capacity(4), outer_loop_index: u32::MAX, index }
    }

    pub fn header(&self) -> BlockId {
        self.header
    }

    pub fn size(&self) -> usize {
        self.body.len()
    }

    pub fn at(&self, i: usize) -> BlockId {
        self.body[i]
    }

    pub fn blocks(&self) -> &[BlockId] {
        &self.body
    }

    pub fn contains(&self, block: BlockId) -> bool {
        for i in 0..self.size() {
            if self.at(i) == block {
                return true;
            }
        }
        debug_assert!(block != self.header());
        false
    }

    pub fn index(&self) -> u32 {
        self.index
    }

    pub fn is_outer_most_loop(&self) -> bool {
        self.outer_loop_index == u32::MAX
    }

    fn add_block(&mut self, block: BlockId) {
        debug_assert!(!self.body.contains(&block));
        self.body.push(block);
    }
}

impl std::ops::Index<usize> for NaturalLoop {
    type Output = BlockId;
    fn index(&self, i: usize) -> &BlockId {
        &self.body[i]
    }
}

impl PartialEq for NaturalLoop {
    fn eq(&self, other: &NaturalLoop) -> bool {
        self.index == other.index
    }
}

impl std::fmt::Display for NaturalLoop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[Loop header = #{}, outer = ", self.header.0)?;
        if self.outer_loop_index == u32::MAX {
            write!(f, "none")?;
        } else {
            write!(f, "{}", self.outer_loop_index)?;
        }
        write!(f, ":")?;
        for b in &self.body {
            write!(f, " #{}", b.0)?;
        }
        write!(f, "]")
    }
}

fn insert_into_bounded_vector(vector: &mut InnerMostLoopIndices, size: usize, element: u32, index: usize) {
    let mut i = size;
    while i > index + 1 {
        i -= 1;
        vector[i] = vector[i - 1];
    }
    vector[index] = element;
}

pub struct NaturalLoops {
    loops: Vec<NaturalLoop>,
    inner_most_loop_indices: BlockMap<InnerMostLoopIndices>,
}

impl NaturalLoops {
    pub fn new(code: &Code, dominators: &Dominators) -> NaturalLoops {
        Self::with_self_check(code, dominators, false)
    }

    pub fn with_self_check(code: &Code, dominators: &Dominators, self_check: bool) -> NaturalLoops {
        let graph = code.cfg();
        let mut loops: Vec<NaturalLoop> = Vec::with_capacity(4);
        let mut inner_most_loop_indices: BlockMap<InnerMostLoopIndices> = graph.new_map();

        let mut block_index = graph.num_nodes();
        while block_index > 0 {
            block_index -= 1;
            let Some(header) = graph.node(block_index) else { continue };
            let predecessors = graph.predecessors(header);
            let mut i = predecessors.len();
            while i > 0 {
                i -= 1;
                let footer = predecessors[i];
                if !dominators.dominates(header, footer) {
                    continue;
                }
                let mut found = false;
                let mut j = loops.len();
                while j > 0 {
                    j -= 1;
                    if loops[j].header() == header {
                        loops[j].add_block(footer);
                        found = true;
                        break;
                    }
                }
                if found {
                    continue;
                }
                let mut natural_loop = NaturalLoop::new(header, loops.len() as u32);
                natural_loop.add_block(footer);
                loops.push(natural_loop);
            }
        }

        let mut seen_blocks = BitVector::new(graph.num_nodes() as usize);
        let mut worklist: Vec<BlockId> = Vec::with_capacity(4);
        let mut i = loops.len();
        while i > 0 {
            i -= 1;
            let natural_loop = &mut loops[i];
            seen_blocks.clear_all();
            debug_assert!(worklist.is_empty());
            let mut j = natural_loop.size();
            while j > 0 {
                j -= 1;
                seen_blocks.quick_set(graph.index(natural_loop[j]) as usize);
                worklist.push(natural_loop[j]);
            }
            while let Some(block) = worklist.pop() {
                if block == natural_loop.header() {
                    continue;
                }
                let predecessors = graph.predecessors(block);
                let mut j = predecessors.len();
                while j > 0 {
                    j -= 1;
                    let predecessor = predecessors[j];
                    if seen_blocks.quick_set(graph.index(predecessor) as usize) {
                        continue;
                    }
                    natural_loop.add_block(predecessor);
                    worklist.push(predecessor);
                }
            }
        }

        let mut block_index = graph.num_nodes();
        while block_index > 0 {
            block_index -= 1;
            let Some(block) = graph.node(block_index) else { continue };
            for i in (0..INNER_MOST_LOOP_INDICES).rev() {
                inner_most_loop_indices[block][i] = u32::MAX;
            }
        }

        let mut loop_index = loops.len();
        while loop_index > 0 {
            loop_index -= 1;
            let natural_loop = &loops[loop_index];
            let mut block_index_in_loop = natural_loop.size();
            while block_index_in_loop > 0 {
                block_index_in_loop -= 1;
                let block = natural_loop[block_index_in_loop];
                for i in 0..INNER_MOST_LOOP_INDICES {
                    let this_index = inner_most_loop_indices[block][i];
                    if this_index == u32::MAX || natural_loop.size() < loops[this_index as usize].size() {
                        insert_into_bounded_vector(&mut inner_most_loop_indices[block], INNER_MOST_LOOP_INDICES, loop_index as u32, i);
                        break;
                    }
                }
            }
        }

        let mut i = loops.len();
        while i > 0 {
            i -= 1;
            let header = loops[i].header();
            assert_eq!(inner_most_loop_indices[header][0], i as u32);
            loops[i].outer_loop_index = inner_most_loop_indices[header][1];
        }

        let result = NaturalLoops { loops, inner_most_loop_indices };

        if self_check {
            let mut block_index = graph.num_nodes();
            while block_index > 0 {
                block_index -= 1;
                let Some(block) = graph.node(block_index) else { continue };
                let mut simple_loops_of: Vec<u32> = Vec::new();
                let mut i = result.loops.len();
                while i > 0 {
                    i -= 1;
                    if result.loops[i].contains(block) {
                        simple_loops_of.push(i as u32);
                    }
                }
                let mut fancy_loops_of: Vec<u32> = result.loops_of(block).iter().map(|l| l.index()).collect();
                simple_loops_of.sort();
                fancy_loops_of.sort();
                assert_eq!(simple_loops_of, fancy_loops_of);
            }
        }

        result
    }

    pub fn num_loops(&self) -> usize {
        self.loops.len()
    }

    pub fn loop_at(&self, i: usize) -> &NaturalLoop {
        &self.loops[i]
    }

    pub fn get_loop(&self, i: usize) -> &NaturalLoop {
        &self.loops[i]
    }

    pub fn loops(&self) -> &[NaturalLoop] {
        &self.loops
    }

    pub fn header_of(&self, block: BlockId) -> Option<&NaturalLoop> {
        let natural_loop = self.inner_most_loop_of(block)?;
        if natural_loop.header() == block {
            return Some(natural_loop);
        }
        if cfg!(debug_assertions) {
            let mut l = Some(natural_loop);
            while let Some(lp) = l {
                debug_assert!(lp.header() != block);
                l = self.inner_most_outer_loop(lp);
            }
        }
        None
    }

    pub fn inner_most_loop_of(&self, block: BlockId) -> Option<&NaturalLoop> {
        let indices = self.inner_most_loop_indices.get(block)?;
        let index = indices[0];
        if index == u32::MAX {
            return None;
        }
        Some(&self.loops[index as usize])
    }

    pub fn inner_most_outer_loop(&self, natural_loop: &NaturalLoop) -> Option<&NaturalLoop> {
        if natural_loop.outer_loop_index == u32::MAX {
            return None;
        }
        Some(&self.loops[natural_loop.outer_loop_index as usize])
    }

    pub fn belongs_to(&self, block: BlockId, candidate_loop: &NaturalLoop) -> bool {
        if candidate_loop.size() < 4 {
            return candidate_loop.contains(block);
        }
        let mut l = self.inner_most_loop_of(block);
        while let Some(lp) = l {
            if lp.index() == candidate_loop.index() {
                return true;
            }
            l = self.inner_most_outer_loop(lp);
        }
        false
    }

    pub fn loop_depth(&self, block: BlockId) -> u32 {
        let mut depth = 0;
        let mut l = self.inner_most_loop_of(block);
        while let Some(lp) = l {
            depth += 1;
            l = self.inner_most_outer_loop(lp);
        }
        depth
    }

    pub fn loops_of(&self, block: BlockId) -> Vec<&NaturalLoop> {
        let mut result = Vec::new();
        let mut l = self.inner_most_loop_of(block);
        while let Some(lp) = l {
            result.push(lp);
            l = self.inner_most_outer_loop(lp);
        }
        result
    }
}

impl std::fmt::Display for NaturalLoops {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "NaturalLoops:{{")?;
        for (i, l) in self.loops.iter().enumerate() {
            if i > 0 {
                write!(f, ", ")?;
            }
            write!(f, "{l}")?;
        }
        write!(f, "}}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::basic_block::FrequentedBlock;

    #[test]
    fn nested_loops() {
        let mut code = Code::new(2);
        let blocks: Vec<BlockId> = (0..5).map(|_| code.add_block(1.0)).collect();
        let edges = [(0, 1), (1, 2), (2, 3), (3, 2), (3, 1), (1, 4)];
        for (from, to) in edges {
            code.block_mut(blocks[from]).successors.push(FrequentedBlock::new(blocks[to]));
        }
        code.reset_reachability();
        let dominators = Dominators::new(&code);
        let loops = NaturalLoops::with_self_check(&code, &dominators, true);
        assert_eq!(loops.num_loops(), 2);
        assert_eq!(loops.loop_depth(blocks[2]), 2);
        assert_eq!(loops.loop_depth(blocks[1]), 1);
        assert_eq!(loops.loop_depth(blocks[4]), 0);
        assert_eq!(loops.header_of(blocks[2]).map(|l| l.header()), Some(blocks[2]));
        assert!(loops.header_of(blocks[3]).is_none());
    }
}
