use crate::mir::*;
use overture_fast::fxmap::HashSet;

pub struct OptConfig {
    pub inline: bool,
    pub inline_threshold: usize,
    pub rc_opts: bool,
}

impl Default for OptConfig {
    fn default() -> Self {
        OptConfig { inline: true, inline_threshold: 60, rc_opts: true }
    }
}

pub fn optimize_module(m: &mut Module, cfg: &OptConfig) {
    for f in m.funcs.iter_mut() {
        remove_unreachable(f);
        if cfg.rc_opts {
            borrow_params(f);
        }
    }
    if cfg.inline {
        for _round in 0..3 {
            let snapshot: Vec<Option<Func>> = m
                .funcs
                .iter()
                .enumerate()
                .map(|(i, f)| if inlinable(f, i as Fid, cfg.inline_threshold) { Some(f.clone()) } else { None })
                .collect();
            let mut changed = false;
            let main = m.main;
            for (i, f) in m.funcs.iter_mut().enumerate() {
                let _ = main;
                changed |= inline_calls(f, i as Fid, &snapshot);
            }
            if !changed {
                break;
            }
        }
    }
    for f in m.funcs.iter_mut() {
        remove_unreachable(f);
        if cfg.rc_opts {
            copy_prop(f);
            for _ in 0..3 {
                rc_elide(f);
            }
        }
        dce(f);
        simplify_cfg(f);
    }
}

fn reachable(f: &Func) -> Vec<bool> {
    let mut seen = vec![false; f.blocks.len()];
    let mut stack = vec![0usize];
    while let Some(b) = stack.pop() {
        if seen[b] {
            continue;
        }
        seen[b] = true;
        for s in f.blocks[b].term.succs() {
            stack.push(s as usize);
        }
    }
    seen
}

pub fn remove_unreachable(f: &mut Func) {
    let seen = reachable(f);
    for (i, b) in f.blocks.iter_mut().enumerate() {
        if !seen[i] {
            b.insts.clear();
            b.term = Term::Unreachable;
        }
    }
}

fn simplify_cfg(f: &mut Func) {
    loop {
        let n = f.blocks.len();
        let mut preds = vec![0u32; n];
        for b in &f.blocks {
            for s in b.term.succs() {
                preds[s as usize] += 1;
            }
        }
        preds[0] += 1;
        let mut merged = false;
        for a in 0..n {
            if let Term::Jump(b) = f.blocks[a].term.clone() {
                let b = b as usize;
                if b != a && preds[b] == 1 && b != 0 {
                    let mut tail =
                        std::mem::replace(&mut f.blocks[b], Block { insts: vec![], term: Term::Unreachable });
                    f.blocks[a].insts.append(&mut tail.insts);
                    f.blocks[a].term = tail.term;
                    merged = true;
                    break;
                }
            }
        }
        if !merged {
            break;
        }
    }
}

fn borrow_params(f: &mut Func) {
    let mut defined: HashSet<V> = HashSet::default();
    for b in &f.blocks {
        for i in &b.insts {
            if let Some(d) = i.def() {
                defined.insert(d);
            }
        }
    }
    let rc_params: Vec<V> = f.params.iter().copied().filter(|p| f.vtys[*p as usize] == MTy::Rc).collect();
    for p in rc_params {
        if defined.contains(&p) {
            continue;
        }

        if let Some(pos) = f.blocks[0].insts.iter().position(|i| matches!(i, Inst::Retain(v, _) if *v == p)) {
            f.blocks[0].insts.remove(pos);
        } else {
            continue;
        }
        for b in f.blocks.iter_mut() {
            b.insts.retain(|i| !matches!(i, Inst::Release(v, _) if *v == p));
        }
    }
}

fn is_inert(i: &Inst) -> bool {
    use Inst::*;
    match i {
        F64(..) | Int(..) | Bool(..) | Null(_) | Str(..) | FuncAddr(..) | Mov(..) | Un(..) | Cmp(..) | ArrLen(..)
        | Load(..) | GlobalLoad(..) | ArrGet(..) | NullCheck(..) => true,
        Bin(..) => true,
        CallRt(_, name, _) => matches!(
            *name,
            "rt_str_len"
                | "rt_str_eq"
                | "rt_str_cmp"
                | "rt_str_char_code_at"
                | "rt_str_includes"
                | "rt_str_index_of"
                | "rt_str_starts_with"
                | "rt_str_ends_with"
                | "rt_sin"
                | "rt_cos"
                | "rt_tan"
                | "rt_exp"
                | "rt_log"
                | "rt_pow"
                | "rt_fmod"
                | "rt_round"
                | "rt_atan2"
                | "rt_print_num"
                | "rt_print_bool"
                | "rt_print_sep"
                | "rt_print_nl"
                | "rt_print_str"
                | "rt_print_str_quoted"
                | "rt_print_null"
                | "rt_print_array"
        ),
        _ => false,
    }
}

fn consumes(i: &Inst, x: V) -> bool {
    match i {
        Inst::Store(_, _, v) => *v == x,
        Inst::ArrPush(_, v) => *v == x,
        Inst::ArrSet(_, _, v) => *v == x,
        _ => false,
    }
}

fn rc_elide(f: &mut Func) {
    for bi in 0..f.blocks.len() {
        let mut idx = 0;
        while idx < f.blocks[bi].insts.len() {
            let x = match &f.blocks[bi].insts[idx] {
                Inst::Retain(x, _) => *x,
                _ => {
                    idx += 1;
                    continue;
                }
            };
            let is_var = f.is_var[x as usize];
            let mut matched = None;
            let mut consumed = false;
            let insts = &f.blocks[bi].insts;
            for j in idx + 1..insts.len() {
                let i = &insts[j];
                match i {
                    Inst::Release(y, _) if *y == x => {
                        matched = Some(j);
                        break;
                    }
                    Inst::Retain(y, _) if *y == x => break,
                    _ => {}
                }
                if i.def() == Some(x) {
                    break;
                }
                if consumes(i, x) {
                    if consumed {
                        break;
                    }
                    consumed = true;
                    continue;
                }
                if consumed {
                    if !is_inert(i) {
                        break;
                    }
                } else if !is_var && !is_inert(i) {
                    break;
                }
            }
            match matched {
                Some(j) => {
                    f.blocks[bi].insts.remove(j);
                    f.blocks[bi].insts.remove(idx);
                }
                None => idx += 1,
            }
        }
    }
}

fn copy_prop(f: &mut Func) {
    let n = f.vtys.len();
    let mut defs = vec![0u32; n];
    for p in &f.params {
        defs[*p as usize] += 1;
    }
    for b in &f.blocks {
        for i in &b.insts {
            if let Some(d) = i.def() {
                defs[d as usize] += 1;
            }
        }
    }
    let mut repl: Vec<V> = (0..n as V).collect();
    for b in &f.blocks {
        for i in &b.insts {
            if let Inst::Mov(d, s) = i {
                if defs[*d as usize] == 1
                    && defs[*s as usize] == 1
                    && f.vtys[*d as usize] == f.vtys[*s as usize]
                    && d != s
                {
                    repl[*d as usize] = *s;
                }
            }
        }
    }

    for v in 0..n {
        let mut r = repl[v];
        let mut guard = 0;
        while repl[r as usize] != r && guard < 64 {
            r = repl[r as usize];
            guard += 1;
        }
        repl[v] = r;
    }
    if repl.iter().enumerate().all(|(i, r)| i as V == *r) {
        return;
    }
    for v in 0..n {
        if repl[v] != v as V && f.is_var[v] {
            let r = repl[v] as usize;
            f.is_var[r] = true;
        }
    }
    for b in f.blocks.iter_mut() {
        for i in b.insts.iter_mut() {
            i.uses_mut(|u| *u = repl[*u as usize]);
        }
        match &mut b.term {
            Term::Br(c, ..) => *c = repl[*c as usize],
            Term::Ret(Some(v)) => *v = repl[*v as usize],
            _ => {}
        }
    }

    for b in f.blocks.iter_mut() {
        b.insts.retain(|i| match i {
            Inst::Mov(d, _) => repl[*d as usize] == *d,
            _ => true,
        });
    }
}

fn dce(f: &mut Func) {
    loop {
        let mut used = vec![0u32; f.vtys.len()];
        for b in &f.blocks {
            for i in &b.insts {
                i.uses(|v| used[v as usize] += 1);
            }
            b.term.uses(|v| used[v as usize] += 1);
        }
        let mut changed = false;
        for b in f.blocks.iter_mut() {
            let before = b.insts.len();
            b.insts.retain(|i| {
                if let Inst::Mov(d, s) = i {
                    if d == s {
                        return false;
                    }
                }
                match i.def() {
                    Some(d) if i.is_pure() && used[d as usize] == 0 => false,
                    _ => true,
                }
            });
            changed |= b.insts.len() != before;
        }
        if !changed {
            break;
        }
    }
}

fn call_targets(f: &Func) -> Vec<Fid> {
    let mut v = vec![];
    for b in &f.blocks {
        for i in &b.insts {
            if let Inst::Call(_, t, _) = i {
                v.push(*t);
            }
        }
    }
    v
}

fn inlinable(f: &Func, id: Fid, threshold: usize) -> bool {
    if f.name == "__main" {
        return false;
    }
    let size: usize = f.blocks.iter().map(|b| b.insts.len() + 1).sum();
    if size > threshold || f.blocks.len() > 12 {
        return false;
    }

    !call_targets(f).contains(&id)
}

fn inline_calls(caller: &mut Func, caller_id: Fid, snap: &[Option<Func>]) -> bool {
    let mut changed = false;
    let mut budget = 400usize;
    let mut bi = 0;
    while bi < caller.blocks.len() {
        let mut ii = 0;
        while ii < caller.blocks[bi].insts.len() {
            let Inst::Call(dst, callee_id, args) = caller.blocks[bi].insts[ii].clone() else {
                ii += 1;
                continue;
            };
            let Some(callee) = snap.get(callee_id as usize).and_then(|c| c.as_ref()) else {
                ii += 1;
                continue;
            };
            if callee_id == caller_id {
                ii += 1;
                continue;
            }
            let csize: usize = callee.blocks.iter().map(|b| b.insts.len() + 1).sum();
            if csize > budget {
                ii += 1;
                continue;
            }
            budget -= csize;
            do_inline(caller, bi, ii, dst, &args, callee);
            changed = true;

            break;
        }
        bi += 1;
    }
    changed
}

fn do_inline(caller: &mut Func, bi: usize, ii: usize, dst: Option<V>, args: &[V], callee: &Func) {
    let tail_insts: Vec<Inst> = caller.blocks[bi].insts.split_off(ii + 1);
    caller.blocks[bi].insts.pop();
    let tail_term = std::mem::replace(&mut caller.blocks[bi].term, Term::Unreachable);
    let cont = caller.new_block();
    caller.blocks[cont as usize] = Block { insts: tail_insts, term: tail_term };

    let vmap: Vec<V> = callee
        .vtys
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let nv = caller.new_v(*t);
            caller.is_var[nv as usize] = callee.is_var[i];
            nv
        })
        .collect();

    let base = caller.blocks.len() as Bb;
    for _ in 0..callee.blocks.len() {
        caller.new_block();
    }
    for (k, b) in callee.blocks.iter().enumerate() {
        let mut insts = Vec::with_capacity(b.insts.len());
        for i in &b.insts {
            let mut ni = i.clone();
            if let Some(d) = ni.def_mut() {
                *d = vmap[*d as usize];
            }
            ni.uses_mut(|u| *u = vmap[*u as usize]);
            insts.push(ni);
        }
        let term = match &b.term {
            Term::Jump(t) => Term::Jump(base + t),
            Term::Br(c, a, b2) => Term::Br(vmap[*c as usize], base + a, base + b2),
            Term::Ret(v) => {
                if let (Some(d), Some(v)) = (dst, v) {
                    insts.push(Inst::Mov(d, vmap[*v as usize]));
                }
                Term::Jump(cont)
            }
            Term::Unreachable => Term::Unreachable,
        };
        caller.blocks[(base as usize) + k] = Block { insts, term };
    }

    for (p, a) in callee.params.iter().zip(args.iter()) {
        caller.blocks[bi].insts.push(Inst::Mov(vmap[*p as usize], *a));
    }
    caller.blocks[bi].term = Term::Jump(base);
}
