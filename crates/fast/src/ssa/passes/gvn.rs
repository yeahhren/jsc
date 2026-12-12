use crate::ssa::ir::*;
use overture_air::fx::HashMap;

#[derive(Copy, Clone, PartialEq)]
enum Class {
    Pure,
    Heap,
    Other,
}

fn class(k: &Kind) -> Class {
    match k {
        Kind::Const(_)
        | Kind::Arg(_)
        | Kind::NumBinop(_)
        | Kind::NumCmp(_)
        | Kind::Not
        | Kind::Truthy
        | Kind::IsNullish
        | Kind::IsUndef
        | Kind::TypeofIs(..)
        | Kind::CheckNum
        | Kind::CheckInt
        | Kind::CheckCallee(_)
        | Kind::EnvCell(_) => Class::Pure,
        Kind::Tni(_) if k.pure() => Class::Pure,
        Kind::Tni(_) if k.tni_reads_only() => Class::Heap,
        Kind::CheckShape { .. }
        | Kind::GetByOffset { .. }
        | Kind::GetLength
        | Kind::LoadElem
        | Kind::LoadElemObj
        | Kind::LoadGlobal { .. }
        | Kind::EnvSlot(..)
        | Kind::CheckGuard(..)
        | Kind::GetEnvVar(..) => Class::Heap,
        _ => Class::Other,
    }
}

pub enum Effect {
    None,
    Slot(u32),
    Elems,
    Env(u32),
    All,
}

pub fn effect(k: &Kind) -> Effect {
    match k {
        Kind::PutByOffset { idx, .. } => Effect::Slot(*idx),
        Kind::PushNum => Effect::Elems,
        Kind::SetEnvVar(_, s, _) => Effect::Env(*s),
        Kind::NewObject(_) | Kind::NewArray | Kind::Closure(_) => Effect::None,
        _ if k.writes_heap() || k.may_throw() => Effect::All,
        _ => Effect::None,
    }
}

pub fn killed(e: &Effect, k: &Kind) -> bool {
    match e {
        Effect::None => false,
        Effect::All => true,
        Effect::Slot(i) => matches!(k, Kind::GetByOffset { idx, .. } if idx == i) || k.tni_reads_only(),
        Effect::Env(s) => matches!(k, Kind::GetEnvVar(_, t, _) if t == s),
        Effect::Elems => matches!(k, Kind::GetLength | Kind::LoadElem | Kind::LoadElemObj | Kind::GetByOffset { idx: 0, .. }) || k.tni_reads_only(),
    }
}

type Key = (Kind, Vec<NodeId>, bool);

fn resolve(map: &[NodeId], mut n: NodeId) -> NodeId {
    while map[n.idx()] != n {
        n = map[n.idx()];
    }
    n
}

pub fn run(g: &mut Graph) {
    g.compute_preds();
    let (order, idom) = g.idom();
    let mut kids: Vec<Vec<BlockId>> = vec![Vec::new(); g.blocks.len()];
    for &b in &order {
        if b == g.entry {
            continue;
        }
        if let Some(d) = idom[b.idx()] {
            kids[d.idx()].push(b);
        }
    }
    let mut map: Vec<NodeId> = (0..g.nodes.len()).map(|i| NodeId(i as u32)).collect();
    let mut any = false;
    let mut work: Vec<(BlockId, HashMap<Key, NodeId>, HashMap<Key, NodeId>)> = vec![(g.entry, HashMap::default(), HashMap::default())];
    while let Some((b, mut pure, mut heap)) = work.pop() {
        let preds = &g.blocks[b.idx()].preds;
        if b == g.entry || preds.len() != 1 || Some(preds[0]) != idom[b.idx()] {
            heap.clear();
        }
        let mut keep = Vec::new();
        for n in g.blocks[b.idx()].insts.clone() {
            let node = &g.nodes[n.idx()];
            if node.dead {
                continue;
            }
            let c = class(&node.kind);
            if c != Class::Other {
                let key: Key = (node.kind.clone(), node.kids.iter().map(|e| resolve(&map, e.node())).collect(), node.fs.is_some());
                let tab = if c == Class::Pure { &mut pure } else { &mut heap };
                if let Some(&m) = tab.get(&key) {
                    map[n.idx()] = m;
                    g.nodes[n.idx()].dead = true;
                    any = true;
                    continue;
                }
                tab.insert(key, n);
            }
            let e = effect(&g.nodes[n.idx()].kind);
            match e {
                Effect::None => {}
                Effect::All => heap.clear(),
                _ => heap.retain(|key, _| !killed(&e, &key.0)),
            }
            if let Kind::SetEnvVar(h, s, _) = g.nodes[n.idx()].kind {
                let ks = &g.nodes[n.idx()].kids;
                let (a, v) = (resolve(&map, ks[1].node()), resolve(&map, ks[2].node()));
                heap.insert((Kind::GetEnvVar(h, s, false), vec![a], true), v);
                if g.nodes[v.idx()].ty.within(SpecType::NUMBER) {
                    heap.insert((Kind::GetEnvVar(h, s, true), vec![a], true), v);
                }
            }
            keep.push(n);
        }
        g.blocks[b.idx()].insts = keep;
        for &c in kids[b.idx()].iter().rev() {
            work.push((c, pure.clone(), heap.clone()));
        }
    }
    if any {
        g.replace_uses(&map);
    }
    dce(g);
}

fn removable(k: &Kind) -> bool {
    !matches!(k, Kind::Const(_) | Kind::Arg(_)) && (k.pure() || class(k) != Class::Other) && !(k.exits() && k.repr() == Repr::None)
}

pub fn dce(g: &mut Graph) {
    loop {
        let mut used = vec![false; g.nodes.len()];
        used[g.undef.idx()] = true;
        used[g.exc.idx()] = true;
        let mark_state = |used: &mut Vec<bool>, f: FsId| {
            for e in &g.states[f.0 as usize].slots {
                used[e.node().idx()] = true;
            }
        };
        for &f in g.entry_states.values() {
            mark_state(&mut used, f);
        }
        for b in g.live_blocks() {
            let blk = &g.blocks[b.idx()];
            for &n in &blk.insts {
                let node = &g.nodes[n.idx()];
                for e in &node.kids {
                    used[e.node().idx()] = true;
                }
                if let Some(f) = node.fs {
                    mark_state(&mut used, f);
                }
                if let Some(f) = node.cfs {
                    mark_state(&mut used, f);
                }
            }
            for e in blk.term.uses() {
                used[e.node().idx()] = true;
            }
            if let Some(f) = blk.term.fs() {
                mark_state(&mut used, f);
            }
            for &n in &blk.fail {
                used[n.idx()] = true;
            }
        }
        let mut removed = false;
        for b in g.live_blocks() {
            let insts = g.blocks[b.idx()].insts.clone();
            let mut keep = Vec::with_capacity(insts.len());
            for n in insts {
                if !used[n.idx()] && removable(&g.nodes[n.idx()].kind) {
                    g.nodes[n.idx()].dead = true;
                    removed = true;
                } else {
                    keep.push(n);
                }
            }
            g.blocks[b.idx()].insts = keep;
        }
        if !removed {
            break;
        }
    }
}
