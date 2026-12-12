use super::graph::{is_commutative, is_compare, EGraph, ENode, Op};
use crate::opcode::*;
use crate::types::Type;

pub const REUSE_PURE: u32 = 1;

pub fn const_cost(ty: Type, value: i64) -> u32 {
    if ty == Type::Int32 || value == value as i32 as i64 {
        0
    } else {
        4
    }
}

pub fn opcode_cost(op: Opcode, constant_amount: bool) -> u32 {
    match op {
        Add | Sub | BitAnd | BitOr | BitXor | Neg => 4,
        Shl | SShr | ZShr => {
            if constant_amount {
                4
            } else {
                6
            }
        }
        Mul => 12,
        Select => 8,
        ZExt32 => 2,
        Trunc => 1,
        SExt8 | SExt16 | SExt8To64 | SExt16To64 | SExt32 => 4,
        op if is_compare(op) => 4,
        _ => 16,
    }
}

pub fn op_cost(graph: &EGraph, node: &ENode) -> u32 {
    let Op::Pure(op) = node.op else {
        return 0;
    };
    let is_const = |i: usize| graph.konst(node.ch[i]).is_some();
    let operand_order = node.arity == 2 && (is_commutative(op) || is_compare(op)) && is_const(0) && !is_const(1);
    opcode_cost(op, node.arity == 2 && is_const(1)) + operand_order as u32
}
