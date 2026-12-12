use crate::ssa::ir::*;
use overture_air::fx::HashSet;

fn dominates(idom: &[Option<BlockId>], a: BlockId, mut b: BlockId) -> bool {
    loop {
        if a == b {
            return true;
        }
        match idom[b.idx()] {
            Some(p) if p != b => b = p,
            _ => return false,
        }
    }
}

use super::gvn::{effect, killed, Effect};

fn hoistable(kind: &Kind, effects: &[Effect]) -> bool {
    match kind {
        Kind::CheckShape { .. } | Kind::GetLength | Kind::CheckNum | Kind::CheckInt | Kind::LoadGlobal { .. } | Kind::CheckCallee(_) | Kind::GetByOffset { .. } | Kind::CheckGuard(..) | Kind::EnvCell(_) | Kind::EnvSlot(..) => {
            !effects.iter().any(|e| killed(e, kind))
        }
        Kind::Tni(_) if kind.pure() || kind.tni_reads_only() => !effects.iter().any(|e| killed(e, kind)),
        _ => false,
    }
}

pub fn run(g: &mut Graph) {
    g.compute_preds();
    let (order, idom) = g.idom();
    let mut num = vec![usize::MAX; g.blocks.len()];
    for (i, b) in order.iter().enumerate() {
        num[b.idx()] = i;
    }
    let headers: Vec<BlockId> = order.iter().rev().copied().filter(|h| g.blocks[h.idx()].preds.iter().any(|p| num[p.idx()] != usize::MAX && num[p.idx()] >= num[h.idx()])).collect();
    for h in headers {
        let preds = g.blocks[h.idx()].preds.clone();
        let latches: Vec<BlockId> = preds.iter().copied().filter(|p| num[p.idx()] >= num[h.idx()]).collect();
        let entries: Vec<BlockId> = preds.iter().copied().filter(|p| num[p.idx()] < num[h.idx()]).collect();
        if entries.len() != 1 {
            continue;
        }
        let pre = entries[0];
        let Term::Jump(t) = &g.blocks[pre.idx()].term else { continue };
        if t.block != h {
            continue;
        }
        let jargs = t.args.clone();
        let Some(&hs) = g.entry_states.get(&h) else { continue };
        let hparams = g.blocks[h.idx()].params.clone();
        let mut body: HashSet<BlockId> = HashSet::default();
        body.insert(h);
        let mut work = latches.clone();
        while let Some(b) = work.pop() {
            if body.insert(b) {
                for &p in &g.blocks[b.idx()].preds {
                    if num[p.idx()] != usize::MAX {
                        work.push(p);
                    }
                }
            }
        }
        let mut effects = Vec::new();
        let mut ok = true;
        for &b in &body {
            for &n in &g.blocks[b.idx()].insts {
                let k = &g.nodes[n.idx()].kind;
                if matches!(k, Kind::Tick) {
                    continue;
                }
                match effect(k) {
                    Effect::None => {}
                    Effect::All => ok = false,
                    e => effects.push(e),
                }
            }
        }
        let mut fs: Option<FsId> = None;
        let blocks: Vec<BlockId> = order.iter().copied().filter(|b| body.contains(b) && latches.iter().all(|l| dominates(&idom, *b, *l))).collect();
        for b in blocks {
            let insts = g.blocks[b.idx()].insts.clone();
            for n in insts {
                let node = &g.nodes[n.idx()];
                if node.dead || !hoistable(&node.kind, &effects) || (!ok && !matches!(node.kind, Kind::CheckNum | Kind::CheckInt)) {
                    continue;
                }
                if node.kids.iter().any(|e| body.contains(&g.nodes[e.node().idx()].block)) {
                    continue;
                }
                if matches!(node.kind, Kind::EnvCell(_))
                    && !g.blocks[pre.idx()].insts.iter().any(|&m| {
                        let o = &g.nodes[m.idx()];
                        !o.dead && matches!(o.kind, Kind::CheckGuard(..)) && o.kids == node.kids
                    })
                {
                    continue;
                }
                let same = g.blocks[pre.idx()].insts.iter().copied().find(|&m| {
                    let o = &g.nodes[m.idx()];
                    !o.dead && o.kind == node.kind && o.kids == node.kids
                });
                g.blocks[b.idx()].insts.retain(|&m| m != n);
                if let Some(m) = same {
                    let mut map: Vec<NodeId> = (0..g.nodes.len()).map(|i| NodeId(i as u32)).collect();
                    map[n.idx()] = m;
                    g.nodes[n.idx()].dead = true;
                    g.replace_uses(&map);
                    continue;
                }
                let f = match fs {
                    Some(f) => f,
                    None => {
                        let s = g.states[hs.0 as usize].clone();
                        let slots = s.slots.iter().map(|e| match hparams.iter().position(|p| *p == e.node()) {
                            Some(i) => jargs[i],
                            None => *e,
                        }).collect();
                        let f = g.add_state(s.pc, s.nlocals as usize, slots);
                        fs = Some(f);
                        f
                    }
                };
                g.nodes[n.idx()].block = pre;
                g.nodes[n.idx()].fs = Some(f);
                g.blocks[pre.idx()].insts.push(n);
            }
        }
    }
}
