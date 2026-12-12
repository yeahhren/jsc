use crate::plan::{consumer, resolve, Plan, FN_SID};
use overture_engine::bytecode::{FuncCode, Op};
use overture_air::fx::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Use {
    Init,
    Store,
    Len,
    Elem(usize),
    ElemAt,
    Spread(usize),
    SpreadSkip,
    Apply(usize),
    VecSkip,
}

#[derive(Default, Debug)]
pub struct ArgElim {
    pub local: usize,
    pub from: u32,
    pub rest: bool,
    pub at: HashMap<usize, Use>,
}

impl ArgElim {
    pub fn get(&self, pc: usize) -> Option<Use> {
        self.at.get(&pc).copied()
    }
}

fn is_len(code: &FuncCode, op: &Op) -> bool {
    matches!(op, Op::GetProp(i) if code.strs[*i as usize].units().iter().copied().eq("length".encode_utf16()))
}

fn local_of(code: &FuncCode, plan: &Plan, pc: usize, h: u32, s: u32) -> Option<usize> {
    let _ = code;
    resolve(&plan.scopes[pc], h).ok().map(|sid| plan.base[&sid] + s as usize)
}

pub fn analyze(code: &FuncCode, plan: &Plan) -> Option<ArgElim> {
    if !overture_base::options().opt_arg_elim || plan.env_mode || crate::plan::resumable(code) {
        return None;
    }
    let live = |pc: usize| plan.depth[pc] >= 0;
    let mut cand: Option<(usize, u32, bool, Vec<usize>)> = None;
    if let Some(s) = code.args_slot {
        let inits: Vec<usize> = (0..code.ops.len()).filter(|pc| live(*pc) && matches!(code.ops[*pc], Op::CreateArguments)).collect();
        if inits.len() == 1 {
            cand = Some((plan.base[&FN_SID] + s as usize, 0, false, inits));
        }
    }
    if cand.is_none() {
        let rests: Vec<usize> = (0..code.ops.len()).filter(|pc| live(*pc) && matches!(code.ops[*pc], Op::GetRestArgs(_))).collect();
        if rests.len() == 1 {
            let pc = rests[0];
            let Op::GetRestArgs(k) = code.ops[pc] else { return None };
            let Some(Op::InitVar(h, s)) = code.ops.get(pc + 1) else { return None };
            let l = local_of(code, plan, pc + 1, *h, *s)?;
            cand = Some((l, k, true, vec![pc, pc + 1]));
        }
    }
    let (l, from, rest, inits) = cand?;
    if plan.snap.get(l).copied().unwrap_or(false) {
        return None;
    }
    let mut at: HashMap<usize, Use> = HashMap::default();
    at.insert(inits[0], Use::Init);
    if rest {
        at.insert(inits[1], Use::Store);
    }
    let ops = &code.ops;
    if ops.iter().any(|o| {
        matches!(
            o,
            Op::DirectEval(..) | Op::TailDirectEval(..) | Op::DirectEvalSpread(_) | Op::CheckEvalVar(_) | Op::CheckEvalFunc(_) | Op::DeclareEvalVar(_) | Op::DeclareEvalFunc(_) | Op::DeclareEvalHoist(_) | Op::SetEvalVar(_)
        )
    }) {
        return None;
    }
    for (pc, op) in ops.iter().enumerate() {
        if !live(pc) || at.contains_key(&pc) {
            continue;
        }
        match op {
            Op::GetVar(h, s) if local_of(code, plan, pc, *h, *s) == Some(l) => {
                if matches!(ops.get(pc + 1), Some(o) if is_len(code, o)) && !plan.leaders[pc + 1] {
                    at.insert(pc, Use::Elem(pc + 1));
                    at.insert(pc + 1, Use::Len);
                    continue;
                }
                let spread = pc >= 1
                    && matches!(ops[pc - 1], Op::NewArray)
                    && matches!(ops.get(pc + 1), Some(Op::ArraySpread))
                    && matches!(ops.get(pc + 2), Some(Op::CallSpread))
                    && !plan.leaders[pc]
                    && !plan.leaders[pc + 1]
                    && !plan.leaders[pc + 2];
                if spread {
                    at.insert(pc - 1, Use::SpreadSkip);
                    at.insert(pc, Use::SpreadSkip);
                    at.insert(pc + 1, Use::SpreadSkip);
                    at.insert(pc + 2, Use::Spread(pc));
                    continue;
                }
                match consumer(code, pc) {
                    Some((q, 0)) if matches!(ops[q], Op::GetElem) && (pc + 1..=q).all(|x| !plan.leaders[x]) => {
                        if at.contains_key(&q) {
                            return None;
                        }
                        at.insert(pc, Use::Elem(q));
                        at.insert(q, Use::ElemAt);
                    }
                    Some((q, _)) if matches!(ops[q], Op::VecLoop(..)) => {
                        at.insert(pc, Use::Elem(q));
                        at.insert(q, Use::VecSkip);
                    }
                    Some((q, 3)) if q == pc + 1 && matches!(ops[q], Op::Call(2)) && !rest && !plan.leaders[q] => {
                        at.insert(pc, Use::Apply(q));
                        at.insert(q, Use::Apply(pc));
                    }
                    _ => return None,
                }
            }
            Op::GetVar(..) => {}
            Op::SetVar(h, s) | Op::InitVar(h, s) if local_of(code, plan, pc, *h, *s) == Some(l) => return None,
            Op::CreateArguments | Op::GetRestArgs(_) => return None,
            _ => {}
        }
    }
    Some(ArgElim { local: l, from, rest, at })
}
