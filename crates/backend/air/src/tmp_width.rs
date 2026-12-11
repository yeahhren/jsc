// Ported from JavaScriptCore b3/air/AirTmpWidth.h, AirTmpWidthInlines.h and AirTmpWidth.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::arg::{is_any_def, is_any_use, is_zdef, Arg, Role};
use crate::code::Code;
use crate::inst::Inst;
use crate::opcode::Opcode;
use crate::reg::RegisterSet;
use crate::tmp::Tmp;
use crate::width::{conservative_width, conservative_width_without_vectors, for_each_bank, pointer_width, Bank, Width, FP, GP, NUM_BANKS};

pub fn minimum_width(bank: Bank) -> Width {
    if bank == GP {
        Width::W8
    } else {
        Width::W32
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Widths {
    pub use_: Width,
    pub def: Width,
}

impl Widths {
    fn for_bank(bank: Bank) -> Widths {
        Widths { use_: minimum_width(bank), def: minimum_width(bank) }
    }
}

impl std::fmt::Display for Widths {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "{{use = {:?}, def = {:?}}}", self.use_, self.def)
    }
}

#[derive(Clone, Copy)]
struct Copy {
    source: Tmp,
    destination: Tmp,
}

#[derive(Clone, Debug, Default)]
pub struct TmpWidth {
    width_gp: Vec<Widths>,
    width_fp: Vec<Widths>,
}

impl TmpWidth {
    pub fn new(code: &Code) -> TmpWidth {
        let mut result = TmpWidth::default();
        result.recompute(code);
        result
    }

    pub fn recompute(&mut self, code: &Code) {
        let mut analyzer = Analyzer { widths: self, moves: [Vec::new(), Vec::new()], conservative_widths: [Width::W64; NUM_BANKS] };
        analyzer.prepare(code);
        for b in code.blocks() {
            for inst in &code.block(b).insts {
                if analyzer.visit_inst(inst) {
                    continue;
                }
                inst.for_each_tmp_ref(|tmp, role, bank, width| analyzer.visit_tmp(tmp, role, bank, width));
            }
        }
        analyzer.finish();
    }

    pub fn width(&self, tmp: Tmp) -> Width {
        let w = self.widths(tmp);
        w.use_.min(w.def)
    }

    pub fn required_width(&self, tmp: Tmp) -> Width {
        let w = self.widths(tmp);
        w.use_.max(w.def)
    }

    pub fn def_width(&self, tmp: Tmp) -> Width {
        self.widths(tmp).def
    }

    pub fn use_width(&self, tmp: Tmp) -> Width {
        self.widths(tmp).use_
    }

    pub fn set_widths(&mut self, tmp: Tmp, use_width: Width, def_width: Width) {
        self.ensure_size(tmp);
        self.add_widths(tmp, Widths { use_: use_width, def: def_width });
    }

    pub fn is_copy_of_whole_general_register(source: &Arg, destination: &Arg, width: Width) -> bool {
        source.is_tmp() && destination.is_tmp() && source.is_gp() && destination.is_gp() && width == pointer_width()
    }

    fn widths_vector(&mut self, bank: Bank) -> &mut Vec<Widths> {
        if bank == GP {
            &mut self.width_gp
        } else {
            &mut self.width_fp
        }
    }

    fn widths(&self, tmp: Tmp) -> Widths {
        let index = tmp.absolute_index() as usize;
        if tmp.is_gp() {
            self.width_gp[index]
        } else {
            self.width_fp[index]
        }
    }

    fn widths_mut(&mut self, tmp: Tmp) -> &mut Widths {
        let index = tmp.absolute_index() as usize;
        if tmp.is_gp() {
            &mut self.width_gp[index]
        } else {
            &mut self.width_fp[index]
        }
    }

    fn add_widths(&mut self, tmp: Tmp, widths: Widths) {
        *self.widths_mut(tmp) = widths;
    }

    fn ensure_size(&mut self, tmp: Tmp) {
        let index = tmp.absolute_index() as usize;
        let vector = self.widths_vector(tmp.bank());
        if index >= vector.len() {
            vector.resize(index + 1, Widths::default());
        }
    }

    fn fixpoint_moves(&mut self, moves: &[Copy]) {
        let mut changed = true;
        let mut goes_down = false;
        while changed {
            changed = false;
            goes_down = !goes_down;
            for step in 0..moves.len() {
                let mv = moves[if goes_down { step } else { moves.len() - 1 - step }];
                let src_widths = self.widths(mv.source);
                let dst_widths = self.widths(mv.destination);
                if dst_widths.def < src_widths.def {
                    self.widths_mut(mv.destination).def = src_widths.def;
                    changed = true;
                }
                let dst_widths = self.widths(mv.destination);
                if src_widths.use_ < dst_widths.use_ {
                    self.widths_mut(mv.source).use_ = dst_widths.use_;
                    changed = true;
                }
            }
        }
    }
}

struct Analyzer<'a> {
    widths: &'a mut TmpWidth,
    moves: [Vec<Copy>; NUM_BANKS],
    conservative_widths: [Width; NUM_BANKS],
}

impl Analyzer<'_> {
    fn prepare(&mut self, code: &Code) {
        self.conservative_widths[GP as usize] = if code.uses_simd() { conservative_width(GP) } else { conservative_width_without_vectors(GP) };
        self.conservative_widths[FP as usize] = if code.uses_simd() { conservative_width(FP) } else { conservative_width_without_vectors(FP) };
        for_each_bank(|bank| {
            let size = Tmp::absolute_index_for_tmp_index(bank, code.num_tmps(bank)) as usize;
            let vector = self.widths.widths_vector(bank);
            vector.clear();
            vector.resize(size, Widths::for_bank(bank));
        });
        RegisterSet::all_registers().for_each(|reg| {
            self.assume_the_worst(Tmp::from(reg));
        });
    }

    fn visit_inst(&mut self, inst: &Inst) -> bool {
        if inst.kind.opcode == Opcode::Shuffle {
            self.visit_shuffle(inst);
            return true;
        }
        if inst.kind.opcode != Opcode::Move || !inst.args[1].is_tmp() {
            return false;
        }
        if inst.args[0].is_tmp() {
            self.moves[inst.args[1].bank() as usize].push(Copy { source: inst.args[0].tmp(), destination: inst.args[1].tmp() });
            return true;
        }
        if inst.args[0].is_imm() && inst.args[0].value() >= 0 {
            let value = inst.args[0].value();
            let mut max_width = Width::W64;
            if value <= i8::MAX as i64 {
                max_width = Width::W8;
            } else if value <= i16::MAX as i64 {
                max_width = Width::W16;
            } else if value <= i32::MAX as i64 {
                max_width = Width::W32;
            }
            let tmp_widths = self.widths.widths_mut(inst.args[1].tmp());
            tmp_widths.def = tmp_widths.def.max(max_width);
            return true;
        }
        false
    }

    fn visit_tmp(&mut self, tmp: Tmp, role: Role, bank: Bank, width: Width) {
        let conservative = self.conservative_widths[bank as usize];
        let tmp_widths = self.widths.widths_mut(tmp);
        if is_any_use(role) {
            tmp_widths.use_ = tmp_widths.use_.max(width);
        }
        if is_zdef(role) {
            tmp_widths.def = tmp_widths.def.max(width);
        } else if is_any_def(role) {
            tmp_widths.def = conservative;
        }
    }

    fn finish(&mut self) {
        for_each_bank(|bank| {
            let moves = std::mem::take(&mut self.moves[bank as usize]);
            self.widths.fixpoint_moves(&moves);
        });
    }

    fn visit_shuffle(&mut self, inst: &Inst) {
        let mut i = 0;
        while i + 2 < inst.args.len() {
            let mut source = inst.args[i];
            let mut destination = inst.args[i + 1];
            let width = inst.args[i + 2].width();
            let bank = if source.is_gp() && destination.is_gp() { GP } else { FP };
            source.for_each_tmp(Role::Use, bank, width, |tmp, role, bank, width| self.visit_tmp(*tmp, role, bank, width));
            if TmpWidth::is_copy_of_whole_general_register(&source, &destination, width) {
                self.moves[GP as usize].push(Copy { source: source.tmp(), destination: destination.tmp() });
            } else {
                destination.for_each_tmp(Role::Def, bank, width, |tmp, role, bank, width| self.visit_tmp(*tmp, role, bank, width));
            }
            i += 3;
        }
    }

    fn assume_the_worst(&mut self, tmp: Tmp) {
        let conservative = self.conservative_widths[tmp.bank() as usize];
        self.widths.add_widths(tmp, Widths { use_: conservative, def: conservative });
    }
}
