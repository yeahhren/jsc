// Ported from JavaScriptCore b3/air/AirUseCounts.h and AirInstAnalyzer.h, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{is_any_def, is_warm_use, Arg, Role};
use crate::basic_block::BlockId;
use crate::cfg::{BitVector, BlockWorklist};
use crate::code::Code;
use crate::inst::Inst;
use crate::masm::V128;
use crate::opcode::Opcode;
use crate::tmp::Tmp;
use crate::width::{Bank, Width, FP, GP};

#[derive(Clone, Debug, Default)]
pub struct UseCounts {
    gp_num_warm_uses_and_defs: Vec<f32>,
    fp_num_warm_uses_and_defs: Vec<f32>,
    gp_const_defs: BitVector,
    fp_const_defs: BitVector,
    gp_constants: Vec<i64>,
    fp_constants: Vec<V128>,
    fp_constant_widths: Vec<Width>,
}

impl UseCounts {
    pub fn new(code: &Code) -> UseCounts {
        let mut use_counts = UseCounts::default();
        let mut analyzer = Analyzer::new(&mut use_counts);
        analyzer.prepare(code);
        for b in code.blocks() {
            analyzer.start_block(code, b);
            for inst in &code.block(b).insts {
                if analyzer.visit_inst(inst) {
                    continue;
                }
                inst.for_each_tmp_ref(|tmp, role, bank, _| analyzer.visit_tmp(tmp, role, bank));
            }
        }
        analyzer.finish();
        use_counts
    }

    pub fn is_const_def(&self, bank: Bank, absolute_index: u32) -> bool {
        match bank {
            GP => self.gp_const_defs.get(absolute_index as usize),
            FP => self.fp_const_defs.get(absolute_index as usize),
        }
    }

    pub fn gp_constant(&self, absolute_index: u32) -> i64 {
        self.gp_constants[absolute_index as usize]
    }

    pub fn fp_constant(&self, absolute_index: u32) -> V128 {
        self.fp_constants[absolute_index as usize]
    }

    pub fn num_warm_uses_and_defs(&self, bank: Bank, absolute_index: u32) -> f32 {
        match bank {
            GP => self.gp_num_warm_uses_and_defs[absolute_index as usize],
            FP => self.fp_num_warm_uses_and_defs[absolute_index as usize],
        }
    }

    pub fn constant_width(&self, absolute_index: u32) -> Width {
        self.fp_constant_widths[absolute_index as usize]
    }
}

impl std::fmt::Display for UseCounts {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut parts = Vec::new();
        for i in 0..self.gp_num_warm_uses_and_defs.len() {
            parts.push(format!(
                "{:?}=> {{numWarmUsesAndDefs={}, isConstDef={}}}",
                Tmp::tmp_for_absolute_index(GP, i as u32),
                self.gp_num_warm_uses_and_defs[i],
                self.gp_const_defs.quick_get(i)
            ));
        }
        for i in 0..self.fp_num_warm_uses_and_defs.len() {
            parts.push(format!(
                "{:?}=> {{numWarmUsesAndDefs={}, isConstDef={}}}",
                Tmp::tmp_for_absolute_index(FP, i as u32),
                self.fp_num_warm_uses_and_defs[i],
                self.fp_const_defs.quick_get(i)
            ));
        }
        write!(out, "{}", parts.join(", "))
    }
}

struct Analyzer<'a> {
    use_counts: &'a mut UseCounts,
    fast_blocks: BlockWorklist,
    gp_non_const_defs: BitVector,
    fp_non_const_defs: BitVector,
    frequency: f64,
    rare_block_penalty: f64,
}

impl<'a> Analyzer<'a> {
    fn new(use_counts: &'a mut UseCounts) -> Self {
        Analyzer {
            use_counts,
            fast_blocks: BlockWorklist::new(),
            gp_non_const_defs: BitVector::default(),
            fp_non_const_defs: BitVector::default(),
            frequency: 0.0,
            rare_block_penalty: 0.0,
        }
    }

    fn prepare(&mut self, code: &Code) {
        self.rare_block_penalty = code.policy().registers.rare_block_penalty;
        if let Some(first) = code.at(0) {
            self.fast_blocks.push(first);
        }
        while let Some(block) = self.fast_blocks.pop() {
            for successor in &code.block(block).successors {
                if !successor.is_rare() {
                    self.fast_blocks.push(successor.block);
                }
            }
        }

        let gp_array_size = Tmp::absolute_index_for_tmp_index(GP, code.num_tmps(GP)) as usize;
        self.use_counts.gp_num_warm_uses_and_defs = vec![0.0; gp_array_size];
        self.use_counts.gp_const_defs.ensure_size(gp_array_size);
        self.gp_non_const_defs.ensure_size(gp_array_size);
        self.use_counts.gp_constants = vec![0; gp_array_size];
        let fp_array_size = Tmp::absolute_index_for_tmp_index(FP, code.num_tmps(FP)) as usize;
        self.use_counts.fp_num_warm_uses_and_defs = vec![0.0; fp_array_size];
        self.use_counts.fp_const_defs.ensure_size(fp_array_size);
        self.fp_non_const_defs.ensure_size(fp_array_size);
        self.use_counts.fp_constants = vec![V128::default(); fp_array_size];
        self.use_counts.fp_constant_widths = vec![Width::W8; fp_array_size];
    }

    fn start_block(&mut self, code: &Code, block: BlockId) {
        self.frequency = code.block(block).frequency();
        if !self.fast_blocks.saw(block) {
            self.frequency *= self.rare_block_penalty;
        }
    }

    fn visit_inst(&mut self, inst: &Inst) -> bool {
        match inst.kind.opcode {
            Opcode::Move | Opcode::Move32 => {
                if inst.args[0].is_some_imm() && inst.args[1].is_tmp() {
                    let tmp = inst.args[1].tmp();
                    if tmp.bank() == GP {
                        let index = tmp.absolute_index() as usize;
                        if !self.use_counts.gp_const_defs.quick_get(index) {
                            self.use_counts.gp_const_defs.quick_set(index);
                            self.use_counts.gp_constants[index] = extract_gp_constant(inst.kind.opcode, &inst.args[0]);
                        } else {
                            self.gp_non_const_defs.quick_set(index);
                        }
                        self.use_counts.gp_num_warm_uses_and_defs[index] += self.frequency as f32;
                        return true;
                    }
                }
            }
            Opcode::MoveFloat | Opcode::MoveDouble | Opcode::MoveVector => {
                if inst.args[0].is_some_imm() && inst.args[1].is_tmp() {
                    let tmp = inst.args[1].tmp();
                    if tmp.bank() == FP {
                        let index = tmp.absolute_index() as usize;
                        if !self.use_counts.fp_const_defs.quick_get(index) {
                            self.use_counts.fp_const_defs.quick_set(index);
                            self.use_counts.fp_constants[index] = extract_fp_constant(&inst.args[0]);
                            self.use_counts.fp_constant_widths[index] = match inst.kind.opcode {
                                Opcode::MoveFloat => Width::W32,
                                Opcode::MoveDouble => Width::W64,
                                Opcode::MoveVector => Width::W128,
                                _ => unreachable!(),
                            };
                        } else {
                            self.fp_non_const_defs.quick_set(index);
                        }
                        self.use_counts.fp_num_warm_uses_and_defs[index] += self.frequency as f32;
                        return true;
                    }
                }
            }
            _ => {}
        }
        false
    }

    fn visit_tmp(&mut self, tmp: Tmp, role: Role, bank: Bank) {
        if !is_warm_use(role) && !is_any_def(role) {
            return;
        }
        let index = tmp.absolute_index() as usize;
        if bank == GP {
            self.use_counts.gp_num_warm_uses_and_defs[index] += self.frequency as f32;
            if is_any_def(role) {
                self.gp_non_const_defs.quick_set(index);
            }
        } else {
            self.use_counts.fp_num_warm_uses_and_defs[index] += self.frequency as f32;
            if is_any_def(role) {
                self.fp_non_const_defs.quick_set(index);
            }
        }
    }

    fn finish(&mut self) {
        self.use_counts.gp_const_defs.exclude(&self.gp_non_const_defs);
        self.use_counts.fp_const_defs.exclude(&self.fp_non_const_defs);
    }
}

fn extract_gp_constant(opcode: Opcode, arg: &Arg) -> i64 {
    if opcode == Opcode::Move32 {
        arg.value() as u64 as u32 as u64 as i64
    } else {
        arg.value()
    }
}

fn extract_fp_constant(arg: &Arg) -> V128 {
    if arg.is_fp_imm128() {
        return arg.as_v128();
    }
    let mut v = V128::default();
    v.u64x2[0] = arg.value() as u64;
    v
}
