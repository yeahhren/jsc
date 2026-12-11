use super::inline::{copy_code, set_target};
use super::plan::{self, local_of, Plan};
use overture_engine::bytecode::{FuncCode, Op};
use overture_engine::string::JsStr;
use overture_engine::vecloop::{encode, Kernel, Stmt, Tok};
use overture_air::fx::HashMap;

const MAX_LOOPS: usize = 4;
const MAX_OPERANDS: usize = 40;

#[derive(Clone, Debug)]
enum E {
    Const(f64),
    Loc(usize),
    Len(usize),
    Bin(u8, Box<E>, Box<E>),
    Neg(Box<E>),
    Elem(usize, Box<E>),
    Cmp(bool, Box<E>, Box<E>),
    Rel(u8, Box<E>, Box<E>),
    Not(Box<E>),
    Mask(Box<E>, Box<E>),
}

struct Region {
    end: usize,
    cond: E,
    base: usize,
    ternary: Option<usize>,
    then_val: Option<E>,
}

fn is_bool(e: &E) -> bool {
    match e {
        E::Cmp(..) | E::Rel(..) | E::Not(_) => true,
        E::Bin(2, a, b) => is_bool(a) && is_bool(b),
        _ => false,
    }
}

enum Ev {
    Store(usize, E, E),
    Assign(usize, E),
}

#[derive(Clone, Copy, PartialEq)]
enum SOp {
    Loc(usize),
    Len(usize),
}

struct Cand {
    top: usize,
    pj: usize,
    i: usize,
    bound: E,
    arrays: Vec<usize>,
    scalars: Vec<SOp>,
    accs: Vec<usize>,
    kernel: Kernel,
}

fn is_pure_idx(e: &E, i: usize) -> Option<i16> {
    let c_of = |x: &E| match x {
        E::Const(c) if c.fract() == 0.0 && c.abs() <= 64.0 => Some(*c as i16),
        _ => None,
    };
    match e {
        E::Loc(l) if *l == i => Some(0),
        E::Bin(0, a, b) => match (&**a, &**b) {
            (E::Loc(l), c) if *l == i => c_of(c),
            (c, E::Loc(l)) if *l == i => c_of(c),
            _ => None,
        },
        E::Bin(1, a, b) => match (&**a, &**b) {
            (E::Loc(l), c) if *l == i => c_of(c).map(|v| -v),
            _ => None,
        },
        _ => None,
    }
}

fn mentions(e: &E, l: usize) -> bool {
    match e {
        E::Const(_) => false,
        E::Loc(x) | E::Len(x) => *x == l,
        E::Bin(_, a, b) | E::Cmp(_, a, b) | E::Rel(_, a, b) | E::Mask(a, b) => mentions(a, l) || mentions(b, l),
        E::Neg(a) | E::Not(a) => mentions(a, l),
        E::Elem(a, idx) => *a == l || mentions(idx, l),
    }
}

struct Ctx<'a> {
    i: usize,
    assigned: &'a HashMap<usize, usize>,
    accs: &'a [usize],
    arrays: Vec<usize>,
    scalars: Vec<SOp>,
}

impl Ctx<'_> {
    fn array(&mut self, l: usize) -> Option<u8> {
        if self.scalars.contains(&SOp::Loc(l)) || l == self.i || self.accs.contains(&l) || self.assigned.contains_key(&l) {
            return None;
        }
        let k = match self.arrays.iter().position(|x| *x == l) {
            Some(k) => k,
            None => {
                self.arrays.push(l);
                self.arrays.len() - 1
            }
        };
        u8::try_from(k).ok()
    }

    fn scalar(&mut self, s: SOp) -> Option<u8> {
        if let SOp::Loc(l) = s {
            if l == self.i || self.accs.contains(&l) || self.assigned.contains_key(&l) || self.arrays.contains(&l) {
                return None;
            }
        }
        let k = match self.scalars.iter().position(|x| *x == s) {
            Some(k) => k,
            None => {
                self.scalars.push(s);
                self.scalars.len() - 1
            }
        };
        u8::try_from(k).ok()
    }

    fn toks(&mut self, e: &E, out: &mut Vec<Tok>) -> Option<()> {
        match e {
            E::Const(c) => out.push(Tok::Const(*c)),
            E::Loc(l) if *l == self.i => out.push(Tok::Idx),
            E::Loc(l) => {
                let k = self.scalar(SOp::Loc(*l))?;
                out.push(Tok::Sc(k));
            }
            E::Len(a) => {
                if self.scalars.contains(&SOp::Loc(*a)) || self.assigned.contains_key(a) {
                    return None;
                }
                let k = self.scalar(SOp::Len(*a))?;
                out.push(Tok::Sc(k));
            }
            E::Elem(a, idx) => {
                let off = is_pure_idx(idx, self.i)?;
                let k = self.array(*a)?;
                out.push(Tok::Load(k, off));
            }
            E::Bin(op, a, b) => {
                self.toks(a, out)?;
                self.toks(b, out)?;
                out.push(match op {
                    0 => Tok::Add,
                    1 => Tok::Sub,
                    2 => Tok::Mul,
                    3 => Tok::Div,
                    _ => Tok::Mod,
                });
            }
            E::Neg(a) => {
                self.toks(a, out)?;
                out.push(Tok::Neg);
            }
            E::Cmp(le, a, b) => {
                self.toks(a, out)?;
                self.toks(b, out)?;
                out.push(if *le { Tok::Le } else { Tok::Lt });
            }
            E::Rel(op, a, b) => {
                self.toks(a, out)?;
                self.toks(b, out)?;
                out.push(match op {
                    2 => Tok::Gt,
                    3 => Tok::Ge,
                    4 => Tok::Eq,
                    _ => Tok::Ne,
                });
            }
            E::Not(a) => {
                self.toks(a, out)?;
                out.push(Tok::Not);
            }
            E::Mask(c, v) => {
                self.toks(c, out)?;
                self.toks(v, out)?;
                out.push(Tok::Mask);
            }
        }
        Some(())
    }
}

fn analyze(code: &FuncCode, p: &Plan, top: usize, pj: usize) -> Option<Cand> {
    let mut st: Vec<E> = Vec::new();
    let mut cur: HashMap<usize, E> = HashMap::default();
    let mut assigned: HashMap<usize, usize> = HashMap::default();
    let mut order: Vec<usize> = Vec::new();
    let mut events: Vec<Ev> = Vec::new();
    let mut test: Option<(bool, E, E)> = None;
    let mut jf = usize::MAX;
    let mut regions: Vec<Region> = Vec::new();
    let mut joins: Vec<usize> = Vec::new();
    for pc in top..pj {
        if p.depth[pc] < 0 {
            return None;
        }
        while let Some(r) = regions.last_mut() {
            if pc != r.end {
                break;
            }
            match r.ternary {
                Some(t2) if r.then_val.is_some() && r.end != t2 => {
                    if st.len() != r.base {
                        return None;
                    }
                    r.end = t2;
                    break;
                }
                Some(_) => {
                    if st.len() != r.base + 1 {
                        return None;
                    }
                    let v2 = st.pop()?;
                    let v1 = r.then_val.take()?;
                    let c = r.cond.clone();
                    let joined = E::Bin(0, Box::new(E::Mask(Box::new(c.clone()), Box::new(v1))), Box::new(E::Mask(Box::new(E::Not(Box::new(c))), Box::new(v2))));
                    regions.pop();
                    st.push(joined);
                }
                None => {
                    if st.len() != r.base {
                        return None;
                    }
                    regions.pop();
                }
            }
        }
        match &code.ops[pc] {
            Op::Nop | Op::PushScope(_) | Op::PopScope | Op::CopyScope => {}
            Op::Num(c) => st.push(E::Const(*c)),
            Op::GetVar(h, s) => {
                let l = local_of(p, pc, *h, *s)?;
                st.push(cur.get(&l).cloned().unwrap_or(E::Loc(l)));
            }
            Op::SetVar(h, s) | Op::InitVar(h, s) => {
                let l = local_of(p, pc, *h, *s)?;
                let mut v = st.pop()?;
                if !regions.is_empty() {
                    if regions.iter().any(|r| r.ternary.is_some()) || cur.contains_key(&l) {
                        return None;
                    }
                    let rest = match v {
                        E::Bin(0, a, b) => match (*a, *b) {
                            (E::Loc(x), r) if x == l => r,
                            (r, E::Loc(x)) if x == l => r,
                            _ => return None,
                        },
                        _ => return None,
                    };
                    let mut c = regions[0].cond.clone();
                    for r in &regions[1..] {
                        c = E::Bin(2, Box::new(c), Box::new(r.cond.clone()));
                    }
                    v = E::Bin(0, Box::new(E::Loc(l)), Box::new(E::Mask(Box::new(c), Box::new(rest))));
                }
                *assigned.entry(l).or_insert(0) += 1;
                if !order.contains(&l) {
                    order.push(l);
                }
                cur.insert(l, v.clone());
                events.push(Ev::Assign(l, v));
            }
            Op::Pop => {
                st.pop()?;
            }
            Op::Dup => {
                let t = st.last()?.clone();
                st.push(t);
            }
            Op::Swap => {
                let n = st.len();
                if n < 2 {
                    return None;
                }
                st.swap(n - 1, n - 2);
            }
            Op::GetProp(s) => {
                let name = code.strs.get(*s as usize)?;
                if name.units() != "length".encode_utf16().collect::<Vec<u16>>().as_slice() {
                    return None;
                }
                match st.pop()? {
                    E::Loc(l) => st.push(E::Len(l)),
                    _ => return None,
                }
            }
            Op::GetElem => {
                let idx = st.pop()?;
                let arr = st.pop()?;
                let E::Loc(a) = arr else { return None };
                st.push(E::Elem(a, Box::new(idx)));
            }
            Op::SetElem => {
                if !regions.is_empty() {
                    return None;
                }
                let val = st.pop()?;
                let idx = st.pop()?;
                let arr = st.pop()?;
                let E::Loc(a) = arr else { return None };
                events.push(Ev::Store(a, idx, val.clone()));
                st.push(val);
            }
            Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Mod => {
                let b = st.pop()?;
                let a = st.pop()?;
                let k = match &code.ops[pc] {
                    Op::Add => 0,
                    Op::Sub => 1,
                    Op::Mul => 2,
                    Op::Div => 3,
                    _ => 4,
                };
                st.push(E::Bin(k, Box::new(a), Box::new(b)));
            }
            Op::Neg => {
                let a = st.pop()?;
                st.push(E::Neg(Box::new(a)));
            }
            Op::Plus | Op::ToNumeric => {
                if st.is_empty() {
                    return None;
                }
            }
            Op::Inc => {
                let a = st.pop()?;
                st.push(E::Bin(0, Box::new(a), Box::new(E::Const(1.0))));
            }
            Op::Dec => {
                let a = st.pop()?;
                st.push(E::Bin(1, Box::new(a), Box::new(E::Const(1.0))));
            }
            Op::Lt | Op::Le => {
                let b = st.pop()?;
                let a = st.pop()?;
                st.push(E::Cmp(matches!(code.ops[pc], Op::Le), Box::new(a), Box::new(b)));
            }
            Op::Gt | Op::Ge | Op::Eq | Op::StrictEq | Op::Ne | Op::StrictNe => {
                let b = st.pop()?;
                let a = st.pop()?;
                let k = match &code.ops[pc] {
                    Op::Gt => 2,
                    Op::Ge => 3,
                    Op::Eq | Op::StrictEq => 4,
                    _ => 5,
                };
                if k >= 4 && matches!(a, E::Elem(..)) && matches!(b, E::Elem(..)) {
                    return None;
                }
                st.push(E::Rel(k, Box::new(a), Box::new(b)));
            }
            Op::Not => {
                let a = st.pop()?;
                if !is_bool(&a) {
                    return None;
                }
                st.push(E::Not(Box::new(a)));
            }
            Op::JumpIfFalse(t) if *t as usize == pj + 1 => {
                if test.is_some() || !regions.is_empty() {
                    return None;
                }
                let E::Cmp(le, a, b) = st.pop()? else { return None };
                test = Some((le, *a, *b));
                jf = pc;
            }
            Op::JumpIfFalse(t) | Op::JumpIfTrue(t) => {
                let t = *t as usize;
                if t <= pc + 1 || t > pj || test.is_none() {
                    return None;
                }
                let c = st.pop()?;
                if !is_bool(&c) {
                    return None;
                }
                let cond = if matches!(code.ops[pc], Op::JumpIfTrue(_)) { E::Not(Box::new(c)) } else { c };
                let ternary = match code.ops[t - 1] {
                    Op::Jump(t2) if (t2 as usize) > t && (t2 as usize) <= pj => Some(t2 as usize),
                    _ => None,
                };
                joins.push(t);
                joins.push(pc + 1);
                if let Some(t2) = ternary {
                    joins.push(t2);
                }
                regions.push(Region { end: t, cond, base: st.len(), ternary, then_val: None });
            }
            Op::Jump(_) => {
                let Some(r) = regions.last_mut() else { return None };
                if r.ternary.is_none() || r.then_val.is_some() || pc + 1 != r.end || st.len() != r.base + 1 {
                    return None;
                }
                r.then_val = Some(st.pop()?);
            }
            _ => return None,
        }
    }
    if !st.is_empty() || !regions.is_empty() {
        return None;
    }
    let (le, lhs, bound) = test?;
    let E::Loc(i) = lhs else { return None };
    if (top + 1..=pj).any(|q| p.leaders[q] && q != jf + 1 && !joins.contains(&q)) {
        return None;
    }
    let inside = |l: usize| {
        let sid = p.locals[l].sid;
        sid >= top && sid <= pj && sid != plan::FN_SID
    };
    if inside(i) || assigned.get(&i) != Some(&1) {
        return None;
    }
    match cur.get(&i) {
        Some(E::Bin(0, a, b)) => match (&**a, &**b) {
            (E::Loc(l), E::Const(c)) | (E::Const(c), E::Loc(l)) if *l == i && *c == 1.0 => {}
            _ => return None,
        },
        _ => return None,
    }
    let mut accs: Vec<usize> = Vec::new();
    let mut reduces: HashMap<usize, E> = HashMap::default();
    for l in &order {
        if *l == i || inside(*l) {
            continue;
        }
        if assigned[l] != 1 {
            return None;
        }
        let e = cur[l].clone();
        let rest = match &e {
            E::Bin(0, a, b) => match (&**a, &**b) {
                (E::Loc(x), r) if x == l => r.clone(),
                (r, E::Loc(x)) if x == l => r.clone(),
                _ => return None,
            },
            _ => return None,
        };
        if mentions(&rest, *l) {
            return None;
        }
        accs.push(*l);
        reduces.insert(*l, rest);
    }
    match &bound {
        E::Loc(n) => {
            if *n == i || accs.contains(n) || assigned.contains_key(n) {
                return None;
            }
        }
        E::Len(_) | E::Const(_) => {}
        _ => return None,
    }
    let mut ctx = Ctx { i, assigned: &assigned, accs: &accs, arrays: Vec::new(), scalars: Vec::new() };
    let mut stmts: Vec<Stmt> = Vec::new();
    for ev in &events {
        match ev {
            Ev::Store(a, idx, val) => {
                if is_pure_idx(idx, i)? != 0 || accs.iter().any(|x| mentions(val, *x)) {
                    return None;
                }
                let mut toks = Vec::new();
                ctx.toks(val, &mut toks)?;
                let k = ctx.array(*a)?;
                stmts.push(Stmt { store: true, target: k, toks });
            }
            Ev::Assign(l, _) => {
                if let Some(rest) = reduces.get(l) {
                    let mut toks = Vec::new();
                    ctx.toks(rest, &mut toks)?;
                    let k = accs.iter().position(|x| x == l)? as u8;
                    stmts.push(Stmt { store: false, target: k, toks });
                }
            }
        }
    }
    if stmts.is_empty() {
        return None;
    }
    if let E::Len(a) = &bound {
        if ctx.scalars.contains(&SOp::Loc(*a)) {
            return None;
        }
    }
    let (arrays, scalars) = (ctx.arrays, ctx.scalars);
    if arrays.is_empty() {
        return None;
    }
    if 2 + arrays.len() + scalars.len() + accs.len() > MAX_OPERANDS {
        return None;
    }
    let kernel = Kernel { n_arr: arrays.len(), n_sc: scalars.len(), n_acc: accs.len(), le, mode: 0, stmts };
    Some(Cand { top, pj, i, bound, arrays, scalars, accs, kernel })
}

fn hops(p: &Plan, at: usize, l: usize) -> Option<(u32, u32)> {
    let sid = p.locals[l].sid;
    let sc = &p.scopes[at];
    let idx = sc.iter().rposition(|x| *x == sid)?;
    Some(((sc.len() - 1 - idx) as u32, p.locals[l].slot))
}

pub fn rewrite(code: &FuncCode) -> Option<FuncCode> {
    if !overture_base::options().opt_vectorize {
        return None;
    }
    let p = plan::build(code)?;
    if p.env_mode {
        return None;
    }
    let n = code.ops.len();
    let mut found: Vec<Cand> = Vec::new();
    for pj in 0..n {
        if found.len() >= MAX_LOOPS {
            break;
        }
        let Op::Jump(t) = code.ops[pj] else { continue };
        let top = t as usize;
        if top >= pj || p.depth[pj] < 0 || p.depth[top] < 0 {
            continue;
        }
        if found.last().is_some_and(|c: &Cand| c.pj >= top) {
            continue;
        }
        if let Some(c) = analyze(code, &p, top, pj) {
            found.push(c);
        }
    }
    if found.is_empty() {
        return None;
    }
    let mut strs: Vec<JsStr> = code.strs.clone();
    let len_s = strs.iter().position(|s| s.units() == "length".encode_utf16().collect::<Vec<u16>>().as_slice()).unwrap_or_else(|| {
        strs.push(JsStr::from("length"));
        strs.len() - 1
    }) as u32;

    let mut out: Vec<Op> = Vec::new();
    let mut newpc: Vec<usize> = vec![0; n + 1];
    let mut caller_jumps: Vec<usize> = Vec::new();
    let mut backedges: Vec<(usize, usize)> = Vec::new();
    let mut fi = 0;
    for pc in 0..n {
        newpc[pc] = out.len();
        if fi < found.len() && found[fi].top == pc {
            let c = &found[fi];
            let exit_pc = c.pj + 1;
            let vec_start = out.len();
            let mut ops: Vec<Op> = Vec::new();
            let (h, s) = hops(&p, pc, c.i)?;
            ops.push(Op::GetVar(h, s));
            match &c.bound {
                E::Loc(l) => {
                    let (h, s) = hops(&p, pc, *l)?;
                    ops.push(Op::GetVar(h, s));
                }
                E::Len(a) => {
                    let (h, s) = hops(&p, pc, *a)?;
                    ops.push(Op::GetVar(h, s));
                    ops.push(Op::GetProp(len_s));
                }
                E::Const(v) => ops.push(Op::Num(*v)),
                _ => return None,
            }
            for a in &c.arrays {
                let (h, s) = hops(&p, pc, *a)?;
                ops.push(Op::GetVar(h, s));
            }
            for sc in &c.scalars {
                match sc {
                    SOp::Loc(l) => {
                        let (h, s) = hops(&p, pc, *l)?;
                        ops.push(Op::GetVar(h, s));
                    }
                    SOp::Len(a) => {
                        let (h, s) = hops(&p, pc, *a)?;
                        ops.push(Op::GetVar(h, s));
                        ops.push(Op::GetProp(len_s));
                    }
                }
            }
            for a in &c.accs {
                let (h, s) = hops(&p, pc, *a)?;
                ops.push(Op::GetVar(h, s));
            }
            let m = 2 + c.arrays.len() + c.scalars.len() + c.accs.len();
            let r = 1 + c.accs.len();
            strs.push(JsStr::new(encode(&c.kernel)));
            let sidx = strs.len() - 1;
            if sidx >= 1 << 16 {
                return None;
            }
            let k = ((sidx as u32) << 16) | ((r as u32) << 8) | m as u32;
            let vl = out.len() + ops.len();
            ops.push(Op::VecLoop(k, 0));
            for a in c.accs.iter().rev() {
                let (h, s) = hops(&p, pc, *a)?;
                ops.push(Op::SetVar(h, s));
            }
            let (h, s) = hops(&p, pc, c.i)?;
            ops.push(Op::SetVar(h, s));
            let jx = out.len() + ops.len();
            ops.push(Op::Jump(exit_pc as u32));
            let scalar_top = out.len() + ops.len();
            out.extend(ops);
            out[vl] = Op::VecLoop(k, scalar_top as u32);
            caller_jumps.push(jx);
            backedges.push((c.pj, scalar_top));
            newpc[pc] = vec_start;
            fi += 1;
        }
        let op = code.ops[pc].clone();
        if plan::target_of(&op).is_some() {
            caller_jumps.push(out.len());
        }
        out.push(op);
    }
    newpc[n] = out.len();
    for i in caller_jumps {
        if let Some(t) = plan::target_of(&out[i]) {
            set_target(&mut out[i], newpc[t as usize] as u32);
        }
    }
    for (pj, scalar_top) in backedges {
        let idx = newpc[pj];
        if matches!(out[idx], Op::Jump(_)) {
            set_target(&mut out[idx], scalar_top as u32);
        }
    }
    let rewritten = copy_code(code, out, strs, code.layouts.clone(), code.fn_layout.clone(), &newpc);
    plan::build(&rewritten)?;
    Some(rewritten)
}
