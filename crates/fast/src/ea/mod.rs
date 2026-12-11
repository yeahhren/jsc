mod facts;
mod prog;
mod sim;

pub use prog::Prog;

use super::inline::{copy_code_inl, extend_layout, Expanded};
use super::plan::{self, target_of};
use overture_engine::bytecode::{InlRow, Op};
use overture_engine::object::ClosureKind;
use overture_engine::string::JsStr;
use sim::{retarget, Sim};
use std::collections::BTreeMap;
use overture_air::fx::HashSet;

fn intern(strs: &mut Vec<JsStr>, s: &JsStr) -> u32 {
    if let Some(i) = strs.iter().position(|x| x.units() == s.units()) {
        return i as u32;
    }
    strs.push(s.clone());
    (strs.len() - 1) as u32
}

fn boundary(p: &plan::Plan, mut s: usize) -> Option<usize> {
    loop {
        if p.depth[s] == 0 && p.scopes[s].len() == 1 {
            return Some(s);
        }
        if s == 0 {
            return None;
        }
        s -= 1;
    }
}

fn pick_start(prog: &Prog, idx: usize, min: usize) -> Option<usize> {
    let code = &prog.all[idx];
    let p = prog.plan(idx)?;
    let sites = prog.sites_of(idx);
    let mut first = None;
    for pc in min..code.ops.len() {
        if p.depth[pc] < 0 {
            continue;
        }
        let hit = match code.ops[pc] {
            Op::NewObject => true,
            _ => sites.get(&pc).is_some_and(|si| match si.kind {
                prog::SiteKind::New => prog.resolve_start(idx, si).is_some_and(|(c, _)| prog.inlinable(c.idx(), true)),
                prog::SiteKind::Global => prog.resolve_start(idx, si).is_some_and(|(c, _)| prog.inlinable(c.idx(), false)),
                prog::SiteKind::Method => false,
            }),
        };
        if hit {
            first = Some(pc);
            break;
        }
    }
    let mut s = boundary(&p, first?)?;
    loop {
        let mut moved = false;
        for j in s..code.ops.len() {
            if p.depth[j] < 0 {
                continue;
            }
            if let Some(t) = target_of(&code.ops[j]) {
                if (t as usize) < s && j >= s {
                    s = boundary(&p, t as usize)?;
                    moved = true;
                    break;
                }
            }
        }
        if !moved {
            break;
        }
    }
    if s < min {
        return None;
    }
    let has_loop = (s..code.ops.len()).any(|j| p.depth[j] >= 0 && target_of(&code.ops[j]).is_some_and(|t| (t as usize) <= j));
    if has_loop {
        Some(s)
    } else {
        None
    }
}

fn late_init(prog: &Prog, code: &overture_engine::bytecode::FuncCode, sim: &Sim, start: usize) -> Option<usize> {
    let mut names: Vec<JsStr> = sim.gfn.iter().map(|g| g.global.clone()).collect();
    for (g, _) in sim.f.names.iter() {
        if let Some(c) = sim.f.class.get(g) {
            names.push(prog.all[*c].name.clone());
        }
    }
    code.ops
        .iter()
        .enumerate()
        .skip(start)
        .filter_map(|(pc, o)| match o {
            Op::InitGlobalLex(s) if names.iter().any(|n| code.strs.get(*s as usize).is_some_and(|x| x.units() == n.units())) => Some(pc),
            _ => None,
        })
        .max()
}

pub fn run(prog: &Prog, idx: usize) -> Option<Expanded> {
    let code = prog.all[idx].clone();
    if !matches!(code.kind, ClosureKind::Normal | ClosureKind::Method | ClosureKind::Arrow) || !prog.definable[idx] {
        return None;
    }
    if code.ops.iter().any(|o| matches!(o, Op::Gosub(_) | Op::Ret | Op::StashRet | Op::UnstashRet | Op::ForInStart | Op::ForInNext(_))) {
        return None;
    }
    let p = prog.plan(idx)?;
    if p.env_mode {
        return None;
    }
    let dbg = overture_base::log::enabled(overture_base::log::Level::Debug, "ea");
    let mut min = 0;
    let (start, sim) = loop {
        let Some(start) = pick_start(prog, idx, min) else {
            if dbg {
                overture_base::log::debug("ea", format_args!("ea {}: no start", code.name.to_string()));
            }
            return None;
        };
        let mut sim = Sim::new(prog, idx, start);
        if !sim.solve() {
            if dbg {
                overture_base::log::debug("ea", format_args!("ea {}: solve failed start={start} bans={:?} virt={:?} unvirt={:?} allocs={}", code.name.to_string(), sim.f.bans, sim.f.virt, sim.f.unvirt, sim.allocs));
            }
            return None;
        }
        match late_init(prog, &code, &sim, start) {
            Some(q) => min = q + 1,
            None => break (start, sim),
        }
    };
    let mut strs = sim.strs.clone();
    let mut guards: Vec<Op> = Vec::new();
    let proto = JsStr::from("prototype");
    let mut seen_prop: HashSet<(Vec<u16>, Vec<u16>)> = HashSet::default();
    let mut prop_guards: Vec<(JsStr, JsStr)> = Vec::new();
    for (g, names) in sim.f.names.iter() {
        if let Some(c) = sim.f.class.get(g) {
            let cname = prog.all[*c].name.clone();
            for n in names {
                let js = sim.f.strs[n].clone();
                if seen_prop.insert((cname.units().to_vec(), n.clone())) {
                    prop_guards.push((cname.clone(), js));
                }
            }
        }
    }
    let mut pending: Vec<(Vec<Op>, bool)> = Vec::new();
    for g in &sim.gfn {
        let tidx = sim.targets.iter().position(|t| *t == g.target)? as u32;
        let gi = intern(&mut strs, &g.global);
        let mut ops = vec![Op::GetGlobal(gi)];
        if let Some(m) = &g.method {
            ops.push(Op::GetProp(intern(&mut strs, &proto)));
            ops.push(Op::GetProp(intern(&mut strs, m)));
        }
        ops.push(Op::GuardFn(tidx, 0));
        pending.push((ops, true));
    }
    for (c, f) in &prop_guards {
        let ci = intern(&mut strs, c);
        let fi = intern(&mut strs, f);
        pending.push((vec![Op::GetGlobal(ci), Op::GetProp(intern(&mut strs, &proto)), Op::GuardProp(fi, 0)], false));
    }
    let glen: usize = pending.iter().map(|(o, _)| o.len()).sum();
    let opt_base = start + glen;
    let orig_base = opt_base + sim.out.len();
    for (mut ops, _) in pending {
        if let Some(last) = ops.last_mut() {
            match last {
                Op::GuardFn(_, t) | Op::GuardProp(_, t) => *t = orig_base as u32,
                _ => {}
            }
        }
        guards.extend(ops);
    }
    let to_orig = |t: u32| -> u32 {
        if (t as usize) >= start {
            (orig_base + (t as usize - start)) as u32
        } else {
            t
        }
    };
    let remap_pre = |t: u32| -> u32 {
        if (t as usize) > start {
            to_orig(t)
        } else {
            t
        }
    };
    let mut ops: Vec<Op> = Vec::with_capacity(orig_base + code.ops.len() - start);
    for op in &code.ops[..start] {
        let mut o = op.clone();
        if let Some(t) = target_of(&o) {
            retarget(&mut o, remap_pre(t));
        }
        ops.push(o);
    }
    ops.extend(guards);
    for op in &sim.out {
        let mut o = op.clone();
        if let Some(t) = target_of(&o) {
            retarget(&mut o, (opt_base as u32) + t);
        }
        ops.push(o);
    }
    for op in &code.ops[start..] {
        let mut o = op.clone();
        if let Some(t) = target_of(&o) {
            retarget(&mut o, to_orig(t));
        }
        ops.push(o);
    }
    let fn_layout = extend_layout(&code.fn_layout, sim.next_slot as usize);
    let moved: Vec<usize> = (0..=code.ops.len()).map(|p| if p < start { p } else { orig_base + p - start }).collect();
    let mut rows: Vec<InlRow> = Vec::new();
    let mut extra: BTreeMap<u32, (u32, u32)> = BTreeMap::new();
    extra.insert(start as u32, code.pos_at(start));
    for (j, p) in sim.prov.iter().enumerate().take(sim.out.len()) {
        let npc = (opt_base + j) as u32;
        extra.insert(npc, code.pos_at(p.rpc as usize));
        if p.site != u32::MAX {
            let (line, col) = prog.all[p.idx as usize].pos_at(p.pc as usize);
            rows.push(InlRow { pc: npc, fi: p.idx, line, col, site: (opt_base + p.site as usize) as u32 });
        }
    }
    extra.insert(orig_base as u32, code.pos_at(start));
    let mut new = copy_code_inl(&code, ops, strs, sim.layouts.clone(), fn_layout, &moved, rows);
    for &(pc, line, col) in &new.positions {
        extra.insert(pc, (line, col));
    }
    let mut positions: Vec<(u32, u32, u32)> = Vec::with_capacity(extra.len());
    for (pc, (line, col)) in extra {
        if positions.last().is_some_and(|l: &(u32, u32, u32)| l.1 == line && l.2 == col) {
            continue;
        }
        positions.push((pc, line, col));
    }
    new.positions = positions;
    plan::build(&new)?;
    if dbg {
        overture_base::log::debug("ea", format_args!("ea {}: applied start={start} allocs={} guards={}", code.name.to_string(), sim.allocs, sim.gfn.len()));
    }
    Some(Expanded { code: new, targets: sim.targets.clone() })
}
