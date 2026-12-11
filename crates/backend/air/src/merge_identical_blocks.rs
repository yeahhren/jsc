// Ported from JavaScriptCore b3/air/AirMergeIdenticalBlocks.cpp, BSD-2-Clause, Copyright Oven, Inc.

use crate::basic_block::BlockId;
use crate::code::Code;
use crate::frame_states::FrameStates;
use crate::opcode::Opcode;
use crate::optimize_block_order::{can_invert_branch, invert_branch};
use crate::fx::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
enum FallThroughBlocks {
    Skip,
    ReplaceByInvertingBranch,
}

struct IdenticalBlockMerger {
    frame_states: Option<FrameStates>,
    candidate_keys: Vec<u32>,
    candidates: HashMap<u32, Vec<BlockId>>,
    fall_through_predecessors: Vec<Option<BlockId>>,
    replacement_order: Vec<BlockId>,
    replacements: HashMap<BlockId, BlockId>,
    branches_to_invert: Vec<BlockId>,
}

impl IdenticalBlockMerger {
    fn new() -> Self {
        IdenticalBlockMerger {
            frame_states: None,
            candidate_keys: Vec::new(),
            candidates: HashMap::default(),
            fall_through_predecessors: Vec::new(),
            replacement_order: Vec::new(),
            replacements: HashMap::default(),
            branches_to_invert: Vec::new(),
        }
    }

    fn run(&mut self, code: &mut Code) -> bool {
        let mut changed = false;
        loop {
            self.collect_candidates(code);
            if !self.choose_replacements(code, FallThroughBlocks::Skip) && !self.choose_replacements(code, FallThroughBlocks::ReplaceByInvertingBranch) {
                return changed;
            }
            self.apply_replacements(code);
            changed = true;
        }
    }

    fn have_same_frame_state_at_head(&mut self, code: &Code, a: BlockId, b: BlockId) -> bool {
        if !code.policy().frame.emits_frame {
            return true;
        }
        if self.frame_states.is_none() {
            self.frame_states = Some(FrameStates::new(code));
        }
        let states = self.frame_states.as_ref().unwrap();
        states.at_head(code, a) == states.at_head(code, b)
    }

    fn are_identical(&mut self, code: &Code, a: BlockId, b: BlockId) -> bool {
        let (ba, bb) = (code.block(a), code.block(b));
        if ba.size() != bb.size()
            || ba.num_successors() != bb.num_successors()
            || (ba.num_successors() != 0 && ba.successor_block(0) != bb.successor_block(0))
        {
            return false;
        }
        for i in 0..ba.size() {
            if ba.at(i).kind != bb.at(i).kind || ba.at(i).args != bb.at(i).args {
                return false;
            }
        }
        self.have_same_frame_state_at_head(code, a, b)
    }

    fn collect_candidates(&mut self, code: &Code) {
        self.candidate_keys.clear();
        self.candidates.clear();
        self.fall_through_predecessors = vec![None; code.size()];
        let mut previous: Option<BlockId> = None;
        for block in code.blocks() {
            if let Some(previous) = previous {
                for successor in code.block(previous).successor_blocks() {
                    if successor == block {
                        self.fall_through_predecessors[code.block(block).index() as usize] = Some(previous);
                    }
                }
            }
            previous = Some(block);
            let b = code.block(block);
            if code.is_entrypoint(block) || b.num_successors() > 1 || (b.num_successors() != 0 && b.last().kind.opcode != Opcode::Jump) {
                continue;
            }
            let mut hash: u32 =
                (b.size() as u32).wrapping_add(if b.num_successors() != 0 { code.block(b.successor_block(0)).index().wrapping_mul(131) } else { 0 });
            let mut depends_on_origin = false;
            for inst in &b.insts {
                if inst.kind.opcode == Opcode::Patch || inst.kind.opcode == Opcode::WasmBoundsCheck || inst.kind.effects {
                    depends_on_origin = true;
                    break;
                }
                hash = hash.wrapping_mul(33).wrapping_add(inst.kind.opcode as u32);
                for arg in &inst.args {
                    hash = hash.wrapping_mul(33).wrapping_add(arg.js_hash());
                }
            }
            if !depends_on_origin && hash != u32::MAX && hash != u32::MAX - 1 {
                let entry = self.candidates.entry(hash).or_insert_with(|| {
                    self.candidate_keys.push(hash);
                    Vec::new()
                });
                entry.push(block);
            }
        }
    }

    fn choose_replacements(&mut self, code: &Code, mode: FallThroughBlocks) -> bool {
        self.replacement_order.clear();
        self.replacements.clear();
        self.branches_to_invert.clear();
        for key in self.candidate_keys.clone() {
            let mut blocks: Vec<Option<BlockId>> = self.candidates[&key].iter().map(|&b| Some(b)).collect();
            if blocks.len() < 2 {
                continue;
            }
            for i in 0..blocks.len() {
                let Some(first) = blocks[i] else {
                    continue;
                };
                let mut identical_blocks = vec![first];
                for k in i + 1..blocks.len() {
                    if let Some(other) = blocks[k] {
                        if self.are_identical(code, first, other) {
                            identical_blocks.push(other);
                            blocks[k] = None;
                        }
                    }
                }
                self.choose_replacements_among(code, &identical_blocks, mode);
            }
        }
        !self.replacements.is_empty()
    }

    fn add_replacement(&mut self, from: BlockId, to: BlockId) {
        if self.replacements.insert(from, to).is_none() {
            self.replacement_order.push(from);
        }
    }

    fn choose_replacements_among(&mut self, code: &Code, identical_blocks: &[BlockId], mode: FallThroughBlocks) {
        let mut canonical_block = identical_blocks[0];
        for &block in identical_blocks {
            let b = code.block(block);
            if b.num_successors() != 0 && Some(b.successor_block(0)) == code.find_next_block(block) {
                canonical_block = block;
            }
        }
        for &block in identical_blocks {
            if block == canonical_block {
                continue;
            }
            let Some(source) = self.fall_through_predecessors[code.block(block).index() as usize] else {
                if mode == FallThroughBlocks::Skip {
                    self.add_replacement(block, canonical_block);
                }
                continue;
            };
            let s = code.block(source);
            if mode == FallThroughBlocks::Skip || s.num_successors() != 2 || s.successor_block(1) != block || s.successor_block(0) == block {
                continue;
            }
            if Some(s.successor_block(0)) != code.find_next_block(block) || !can_invert_branch(s.last()) {
                continue;
            }
            self.add_replacement(block, canonical_block);
            self.branches_to_invert.push(source);
        }
    }

    fn apply_replacements(&mut self, code: &mut Code) {
        for block in code.blocks() {
            for successor in code.block_mut(block).successors.iter_mut() {
                if let Some(&replacement) = self.replacements.get(&successor.block) {
                    successor.block = replacement;
                }
            }
        }
        for &source in &self.branches_to_invert {
            invert_branch(code, source);
        }
        code.reset_reachability();
    }
}

pub fn merge_identical_blocks(code: &mut Code) -> bool {
    IdenticalBlockMerger::new().run(code)
}
