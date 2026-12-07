use crate::value::View;
use crate::bytecode::{FuncCode, Op};
use crate::convert::strict_equals;
use crate::interp::Frame;
use crate::value::Value;

const BACKEDGE_BUDGET: u32 = 64;

macro_rules! num_binary {
    ($f:expr, $pc:expr, |$a:ident, $b:ident| $body:expr) => {{
        let n = $f.stack.len();
        if let (View::Num($a), View::Num($b)) = ((&$f.stack[n - 2]).view(), (&$f.stack[n - 1]).view()) {
            let ($a, $b) = (*$a, *$b);
            let r = $body;
            $f.stack.pop();
            $f.stack[n - 2] = r;
        } else {
            break;
        }
    }};
}

pub fn run_fast(f: &mut Frame, code: &FuncCode) {
    let mut budget = BACKEDGE_BUDGET;
    let mut pc = f.pc;
    loop {
        match &code.ops[pc] {
            Op::Undefined => f.stack.push(Value::Undefined),
            Op::Null => f.stack.push(Value::Null),
            Op::True => f.stack.push(Value::Bool(true)),
            Op::False => f.stack.push(Value::Bool(false)),
            Op::Num(n) => f.stack.push(Value::Num(*n)),
            Op::Pop => {
                f.stack.pop();
            }
            Op::Dup => {
                let v = f.stack[f.stack.len() - 1].clone();
                f.stack.push(v);
            }
            Op::Jump(t) => {
                let t = *t as usize;
                if t <= pc {
                    budget -= 1;
                    if budget == 0 {
                        pc = t;
                        break;
                    }
                }
                pc = t;
                continue;
            }
            Op::JumpIfFalse(t) => {
                let v = f.stack.pop().expect("operand stack underflow");
                if !v.to_boolean() {
                    let t = *t as usize;
                    if t <= pc {
                        budget -= 1;
                        if budget == 0 {
                            pc = t;
                            break;
                        }
                    }
                    pc = t;
                    continue;
                }
            }
            Op::JumpIfTrue(t) => {
                let v = f.stack.pop().expect("operand stack underflow");
                if v.to_boolean() {
                    let t = *t as usize;
                    if t <= pc {
                        budget -= 1;
                        if budget == 0 {
                            pc = t;
                            break;
                        }
                    }
                    pc = t;
                    continue;
                }
            }
            Op::GetVar(h, s) => {
                let v = f.env.as_ref().expect("scope chain").read_at(*h as usize, *s as usize);
                if v.is_empty() {
                    break;
                }
                f.stack.push(v);
            }
            Op::SetVar(h, s) => {
                let v = f.stack.pop().expect("operand stack underflow");
                let env = f.env.as_ref().expect("scope chain");
                if !env.write_at(*h as usize, *s as usize, v.clone()) {
                    f.stack.push(v);
                    break;
                }
            }
            Op::InitVar(h, s) => {
                let v = f.stack.pop().expect("operand stack underflow");
                f.env.as_ref().expect("scope chain").ancestor(*h as usize).set(*s as usize, v);
            }
            Op::ToNumeric => {
                if !f.stack.last().is_some_and(|v| v.is_num()) {
                    break;
                }
            }
            Op::Add => num_binary!(f, pc, |a, b| Value::Num(a + b)),
            Op::Sub => num_binary!(f, pc, |a, b| Value::Num(a - b)),
            Op::Mul => num_binary!(f, pc, |a, b| Value::Num(a * b)),
            Op::Div => num_binary!(f, pc, |a, b| Value::Num(a / b)),
            Op::Lt => num_binary!(f, pc, |a, b| Value::Bool(a < b)),
            Op::Gt => num_binary!(f, pc, |a, b| Value::Bool(a > b)),
            Op::Le => num_binary!(f, pc, |a, b| Value::Bool(a <= b)),
            Op::Ge => num_binary!(f, pc, |a, b| Value::Bool(a >= b)),
            Op::StrictEq => {
                let n = f.stack.len();
                let r = strict_equals(&f.stack[n - 2], &f.stack[n - 1]);
                f.stack.pop();
                f.stack[n - 2] = Value::Bool(r);
            }
            Op::StrictNe => {
                let n = f.stack.len();
                let r = strict_equals(&f.stack[n - 2], &f.stack[n - 1]);
                f.stack.pop();
                f.stack[n - 2] = Value::Bool(!r);
            }
            Op::Inc | Op::Dec => {
                let delta = if matches!(code.ops[pc], Op::Inc) { 1.0 } else { -1.0 };
                let n = f.stack.len();
                if let View::Num(x) = (&f.stack[n - 1]).view() {
                    f.stack[n - 1] = Value::Num(*x + delta);
                } else {
                    break;
                }
            }
            _ => break,
        }
        pc += 1;
    }
    f.pc = pc;
}
