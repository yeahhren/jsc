use crate::bytecode::Op;

fn reaches_return(ops: &[Op], from: usize) -> bool {
    let mut at = from;
    for _ in 0..ops.len() {
        match ops.get(at) {
            Some(Op::Return) => return true,
            Some(Op::Jump(t)) => at = *t as usize,
            Some(Op::PopScope | Op::Nop | Op::Pop | Op::StashRet | Op::UnstashRet) => at += 1,
            _ => return false,
        }
    }
    false
}

pub fn mark_tail_calls(ops: &mut [Op]) {
    for i in 0..ops.len() {
        let tail = match ops[i] {
            Op::Call(n) => Op::TailCall(n),
            Op::DirectEval(n, flags) => Op::TailDirectEval(n, flags),
            _ => continue,
        };
        if reaches_return(ops, i + 1) {
            ops[i] = tail;
        }
    }
}
