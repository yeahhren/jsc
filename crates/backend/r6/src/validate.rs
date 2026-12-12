// Ported from JavaScriptCore b3/B3Validate.cpp, B3Validate.h, BSD-2-Clause, Copyright Apple Inc.

use crate::dominators::Dominators;
use crate::opcode::*;
use crate::procedure::Procedure;
use crate::types::{pointer_type, Type};
use crate::value::{BlockId, ValueData, ValueId, WasmBoundsType};
use crate::value_rep::ValueRepKind;

pub struct Validater<'a> {
    proc: &'a Procedure,
    owner: Vec<Option<BlockId>>,
    index_in_block: Vec<usize>,
}

macro_rules! check {
    ($cond:expr, $($arg:tt)*) => {
        if !$cond {
            return Err(format!($($arg)*));
        }
    };
}

impl<'a> Validater<'a> {
    fn at(&self, v: ValueId) -> String {
        format!("At {}", self.proc.dump_value(v))
    }

    fn run(&mut self) -> Result<(), String> {
        let proc = self.proc;
        for &b in proc.block_order() {
            let block = proc.block(b);
            check!(block.size() >= 1, "Block #{} is empty", b.0);
            for (i, &v) in block.values.iter().enumerate() {
                check!(proc.value_exists(v), "At #{}, index {}: deleted value", b.0, i);
                check!(self.owner[v.index()].is_none(), "{}: value appears twice", self.at(v));
                self.owner[v.index()] = Some(b);
                self.index_in_block[v.index()] = i;
                check!(proc.value(v).effects().terminal == (i + 1 == block.size()), "{}: terminal placement", self.at(v));
            }
        }
        for id in proc.value_ids() {
            check!(self.owner[id.index()].is_some(), "{}: value not in any block", self.at(id));
        }
        let dominators = Dominators::compute(proc);
        for id in proc.value_ids() {
            let value = proc.value(id);
            for &child in value.children.iter() {
                check!(proc.value_exists(child), "{}: child @{} deleted", self.at(id), child.0);
                let (co, vo) = (self.owner[child.index()].unwrap(), self.owner[id.index()].unwrap());
                if co == vo {
                    check!(self.index_in_block[id.index()] > self.index_in_block[child.index()], "{}: child @{} used before def", self.at(id), child.0);
                } else if dominators.is_reachable(vo) {
                    check!(dominators.dominates(co, vo), "{}: child @{} does not dominate", self.at(id), child.0);
                }
                check!(proc.ty(child) != Type::Void, "{}: void child @{}", self.at(id), child.0);
                if proc.value(child).effects().terminal {
                    check!(Self::first_successor_edge_dominates(proc, &dominators, co, vo), "TerminalResult: {}: child @{}", self.at(id), child.0);
                }
            }
        }
        for &b in proc.block_order() {
            for s in proc.block(b).successor_blocks() {
                check!(proc.block_exists(s) && proc.block_order().contains(&s), "At #{}: successor #{} not in procedure", b.0, s.0);
                check!(proc.block(s).contains_predecessor(b), "At #{}: missing predecessor #{}", s.0, b.0);
            }
            let preds = &proc.block(b).predecessors;
            for (i, p) in preds.iter().enumerate() {
                check!(!preds[..i].contains(p), "At #{}: duplicate predecessor", b.0);
                if proc.block_exists(*p) && proc.block_order().contains(p) {
                    check!(proc.block(*p).successor_blocks().any(|s| s == b), "At #{}: predecessor #{} does not jump here", b.0, p.0);
                }
            }
        }
        for id in proc.value_ids() {
            self.validate_value(id)?;
        }
        Ok(())
    }

    fn validate_value(&self, id: ValueId) -> Result<(), String> {
        let proc = self.proc;
        let v = proc.value(id);
        let n = v.num_children();
        let ty = v.ty();
        let c = |i: usize| proc.ty(v.child(i));
        let at = || self.at(id);
        let owner = self.owner[id.index()].unwrap();
        let num_succ = proc.block(owner).num_successors();
        match v.opcode() {
            Nop | Fence => {
                check!(n == 0 && ty == Type::Void, "{}", at());
            }
            Identity | Opaque => {
                check!(n == 1 && ty == c(0) && ty != Type::Void, "{}", at());
            }
            Const32 => check!(n == 0 && ty == Type::Int32, "{}", at()),
            Const64 => check!(n == 0 && ty == Type::Int64, "{}", at()),
            ConstDouble => check!(n == 0 && ty == Type::Double, "{}", at()),
            ConstFloat => check!(n == 0 && ty == Type::Float, "{}", at()),
            Const128 => check!(n == 0 && ty == Type::V128, "{}", at()),
            BottomTuple => check!(n == 0 && ty.is_tuple(), "{}", at()),
            Set => check!(n == 1 && c(0) == proc.variable(v.variable()).ty, "{}", at()),
            Get => check!(n == 0 && ty == proc.variable(v.variable()).ty, "{}", at()),
            SlotBase | FramePointer | Relocatable => check!(n == 0 && ty == pointer_type(), "{}", at()),
            ArgumentReg => {
                check!(n == 0, "{}", at());
                check!(ty == if v.argument_reg().is_gpr() { pointer_type() } else { Type::Double }, "{}", at());
            }
            Add | Sub | Mul | Div | UDiv | Mod | UMod | BitAnd | BitOr | BitXor => {
                check!(n == 2 && ty == c(0) && ty == c(1) && ty.is_numeric(), "{}", at());
                if matches!(v.opcode(), UDiv | UMod) {
                    check!(ty.is_int(), "{}", at());
                }
                if v.kind().is_chill() {
                    check!(ty.is_int(), "{}", at());
                }
            }
            MulHigh | UMulHigh => check!(n == 2 && ty == c(0) && ty == c(1) && ty.is_int(), "{}", at()),
            Neg | PurifyNaN => check!(n == 1 && ty == c(0) && ty.is_numeric(), "{}", at()),
            Shl | SShr | ZShr | RotR | RotL => check!(n == 2 && ty == c(0) && c(1) == Type::Int32 && ty.is_int(), "{}", at()),
            BitwiseCast => {
                check!(n == 1, "{}", at());
                let ok = matches!((ty, c(0)), (Type::Int64, Type::Double) | (Type::Double, Type::Int64) | (Type::Float, Type::Int32) | (Type::Int32, Type::Float));
                check!(ok, "{}", at());
            }
            SExt8 | SExt16 => check!(n == 1 && c(0) == Type::Int32 && ty == Type::Int32, "{}", at()),
            SExt8To64 | SExt16To64 => check!(n == 1 && c(0) == Type::Int32 && ty == Type::Int64, "{}", at()),
            SExt32 | ZExt32 => check!(n == 1 && c(0) == Type::Int32 && ty == Type::Int64, "{}", at()),
            Clz | PopCount => check!(n == 1 && c(0).is_int() && ty == c(0), "{}", at()),
            Trunc => {
                check!(n == 1, "{}", at());
                check!((ty == Type::Int32 && c(0) == Type::Int64) || (ty == Type::Float && c(0) == Type::Double), "{}", at());
            }
            Abs | Ceil | Floor | FTrunc | Sqrt => check!(n == 1 && c(0).is_float() && ty == c(0), "{}", at()),
            FMax | FMin => check!(n == 2 && ty == c(0) && ty == c(1) && ty.is_float(), "{}", at()),
            IToD => check!(n == 1 && c(0).is_int() && ty == Type::Double, "{}", at()),
            IToF => check!(n == 1 && c(0).is_int() && ty == Type::Float, "{}", at()),
            FloatToDouble => check!(n == 1 && c(0) == Type::Float && ty == Type::Double, "{}", at()),
            DoubleToFloat => check!(n == 1 && c(0) == Type::Double && ty == Type::Float, "{}", at()),
            Equal | NotEqual | LessThan | GreaterThan | LessEqual | GreaterEqual => {
                check!(n == 2 && c(0) == c(1) && ty == Type::Int32, "{}", at());
            }
            Above | Below | AboveEqual | BelowEqual => check!(n == 2 && c(0) == c(1) && c(0).is_int() && ty == Type::Int32, "{}", at()),
            EqualOrUnordered => check!(n == 2 && c(0) == c(1) && c(0).is_float() && ty == Type::Int32, "{}", at()),
            Select => check!(n == 3 && c(0).is_int() && ty == c(1) && ty == c(2), "{}", at()),
            Load8Z | Load8S | Load16Z | Load16S => {
                check!(!v.kind().is_chill() && n == 1 && c(0) == pointer_type() && ty == Type::Int32, "{}", at());
            }
            Load => check!(!v.kind().is_chill() && n == 1 && c(0) == pointer_type() && ty.is_numeric(), "{}", at()),
            Store8 | Store16 => check!(n == 2 && c(0) == Type::Int32 && c(1) == pointer_type() && ty == Type::Void, "{}", at()),
            Store => check!(n == 2 && c(1) == pointer_type() && ty == Type::Void, "{}", at()),
            AtomicWeakCAS | AtomicStrongCAS => {
                check!(n == 3 && c(0) == c(1) && c(0).is_int() && c(2) == pointer_type(), "{}", at());
                if v.opcode() == AtomicWeakCAS {
                    check!(ty == Type::Int32, "{}", at());
                } else {
                    check!(ty == c(0), "{}", at());
                }
            }
            AtomicXchgAdd | AtomicXchgAnd | AtomicXchgOr | AtomicXchgSub | AtomicXchgXor | AtomicXchg => {
                check!(n == 2 && ty == c(0) && ty.is_int() && c(1) == pointer_type(), "{}", at());
            }
            Depend => check!(n == 1 && ty == c(0) && ty.is_int(), "{}", at()),
            WasmAddress => check!(n == 1 && c(0) == pointer_type() && ty == pointer_type(), "{}", at()),
            MemoryMove | MemoryFill8 | MemoryFill16 | MemoryFill32 | MemoryFill64 | MemoryFill128 => {
                check!(n == 3 && ty == Type::Void, "{}", at());
            }
            CCall => {
                check!(n >= 1 && c(0) == pointer_type(), "{}", at());
                if ty.is_tuple() {
                    check!(proc.result_count(ty) == 2, "{}", at());
                }
            }
            Patchpoint => {
                let pp = v.stackmap().and_then(|s| s.patchpoint.as_ref());
                check!(pp.is_some(), "{}", at());
                let pp = pp.unwrap();
                if ty == Type::Void {
                    check!(pp.result_constraints.is_empty(), "{}", at());
                } else if ty.is_numeric() {
                    check!(pp.result_constraints.len() == 1, "{}", at());
                } else {
                    check!(pp.result_constraints.len() == proc.result_count(ty), "{}", at());
                }
                if pp.number_of_successor_clobbers() != 0 {
                    check!(pp.effects.terminal, "SuccessorClobbers: {}", at());
                    check!(pp.number_of_successor_clobbers() <= num_succ, "SuccessorClobbers: {}", at());
                    check!(ty == Type::Void || pp.late_clobbered_on_successor(0).is_empty(), "SuccessorClobbers: {}", at());
                }
                self.validate_stackmap(id, 0)?;
            }
            Extract => check!(n == 1 && c(0).is_tuple() && ty.is_numeric(), "{}", at()),
            CheckAdd | CheckSub | CheckMul => {
                check!(n >= 2 && c(0).is_int() && c(1).is_int() && ty == c(0), "{}", at());
                self.validate_stackmap(id, 2)?;
            }
            Check => {
                check!(n >= 1 && c(0).is_int(), "{}", at());
                check!(v.stackmap().map_or(false, |s| s.rep(0).kind() == ValueRepKind::WarmAny), "{}", at());
                self.validate_stackmap(id, 1)?;
            }
            WasmBoundsCheck => {
                check!(n == 1 && (c(0) == Type::Int32 || c(0) == Type::Int64), "{}", at());
                if let ValueData::WasmBoundsCheck { bounds: WasmBoundsType::Pinned(r), .. } = v.data {
                    check!(proc.pinned_registers().contains(r), "{}", at());
                }
            }
            Upsilon => {
                check!(n == 1 && c(0) != Type::Void, "{}", at());
                let phi = v.phi();
                check!(phi.is_some(), "{}", at());
                let phi = phi.unwrap();
                check!(proc.value_exists(phi) && proc.opcode(phi) == Phi, "{}", at());
                check!(c(0) == proc.ty(phi), "{}", at());
            }
            Phi => check!(n == 0 && ty != Type::Void, "{}", at()),
            Jump => check!(n == 0 && ty == Type::Void && num_succ == 1, "{}", at()),
            Oops => check!(n == 0 && ty == Type::Void && num_succ == 0, "{}", at()),
            Return => check!(n <= 1 && ty == Type::Void && num_succ == 0, "{}", at()),
            Branch => check!(n == 1 && c(0).is_int() && ty == Type::Void && num_succ == 2, "{}", at()),
            Switch => {
                check!(n == 1 && c(0).is_int() && ty == Type::Void, "{}", at());
                check!(num_succ == v.case_values().len() + 1, "{}", at());
                let mut cases = v.case_values().to_vec();
                cases.sort();
                cases.dedup();
                check!(cases.len() == v.case_values().len(), "{}: duplicate case", at());
            }
            EntrySwitch => check!(n == 0 && ty == Type::Void && num_succ as u32 == proc.num_entrypoints(), "{}", at()),
        }
        Ok(())
    }

    fn first_successor_edge_dominates(proc: &Procedure, dominators: &Dominators, block: BlockId, to: BlockId) -> bool {
        let b = proc.block(block);
        if b.num_successors() == 0 {
            return false;
        }
        let successor = b.successor_block(0);
        if (1..b.num_successors()).any(|i| b.successor_block(i) == successor) {
            return false;
        }
        if dominators.dominates(successor, block) {
            return false;
        }
        if proc.block(successor).predecessors.iter().any(|&p| p != block && !dominators.dominates(successor, p)) {
            return false;
        }
        dominators.dominates(successor, to)
    }

    fn validate_stackmap(&self, id: ValueId, first_constrained: usize) -> Result<(), String> {
        let v = self.proc.value(id);
        let stackmap = v.stackmap();
        check!(stackmap.is_some(), "{}: missing stackmap", self.at(id));
        let stackmap = stackmap.unwrap();
        check!(stackmap.reps.len() <= v.num_children(), "{}: too many reps", self.at(id));
        for i in 0..first_constrained.min(stackmap.reps.len()) {
            check!(stackmap.reps[i].kind() == ValueRepKind::WarmAny, "{}: fixed child is constrained", self.at(id));
        }
        for (i, rep) in stackmap.reps.iter().enumerate() {
            let child_ty = self.proc.ty(v.child(i));
            match rep.kind() {
                ValueRepKind::Register | ValueRepKind::LateRegister => {
                    check!(rep.get_reg().is_gpr() == !child_ty.is_float() || child_ty.is_vector(), "{}: register bank", self.at(id));
                }
                ValueRepKind::Stack | ValueRepKind::Constant => check!(false, "{}: bad input rep", self.at(id)),
                _ => {}
            }
        }
        Ok(())
    }
}

pub fn validate_result(proc: &Procedure) -> Result<(), String> {
    let mut validater = Validater { proc, owner: vec![None; proc.num_value_slots()], index_in_block: vec![0; proc.num_value_slots()] };
    validater.run()
}

pub fn validate(proc: &Procedure) {
    if let Err(message) = validate_result(proc) {
        panic!("B3 validation failed: {}\n{}", message, proc);
    }
}
