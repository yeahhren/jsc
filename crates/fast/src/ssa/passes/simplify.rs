use crate::ssa::ir::*;
use std::collections::{HashMap, HashSet};

fn root(g: &Graph, mut n: NodeId) -> NodeId {
    while matches!(g.node(n).kind, Kind::CheckShape { .. } | Kind::CheckNum) {
        n = g.node(n).kids[0].node();
    }
    n
}

#[derive(Clone, Copy, PartialEq)]
enum L {
    Top,
    Val(NodeId),
    Bot,
}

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

fn solve(g: &Graph, params: &[(BlockId, usize, NodeId)], incoming: &[Vec<NodeId>], forced: &HashSet<NodeId>) -> Vec<L> {
    let pidx: HashMap<NodeId, usize> = params.iter().enumerate().map(|(k, p)| (p.2, k)).collect();
    let mut st: Vec<L> = params.iter().map(|p| if forced.contains(&p.2) { L::Bot } else { L::Top }).collect();
    for _ in 0..200 {
        let mut changed = false;
        for k in 0..params.len() {
            if st[k] == L::Bot {
                continue;
            }
            let p = params[k].2;
            let mut m = L::Top;
            for &a in &incoming[k] {
                if root(g, a) == p {
                    continue;
                }
                let x = match pidx.get(&a) {
                    Some(&j) => match st[j] {
                        L::Top => continue,
                        L::Val(v) => v,
                        L::Bot => a,
                    },
                    None => a,
                };
                if x == p {
                    continue;
                }
                m = match m {
                    L::Top => L::Val(x),
                    L::Val(y) if y == x => L::Val(y),
                    _ => L::Bot,
                };
            }
            if m != st[k] {
                st[k] = m;
                changed = true;
            }
        }
        if !changed {
            return st;
        }
    }
    vec![L::Bot; params.len()]
}

pub fn prune_params(g: &mut Graph) {
    loop {
        g.compute_preds();
        let (_, idom) = g.idom();
        let mut params: Vec<(BlockId, usize, NodeId)> = Vec::new();
        let mut incoming: Vec<Vec<NodeId>> = Vec::new();
        for b in g.live_blocks() {
            if b == g.entry {
                continue;
            }
            let ps = g.blocks[b.idx()].params.clone();
            let preds = g.blocks[b.idx()].preds.clone();
            for (i, &p) in ps.iter().enumerate() {
                let mut inc = Vec::new();
                for &pb in &preds {
                    for t in g.blocks[pb.idx()].term.targets() {
                        if t.block == b {
                            inc.push(t.args[i].node());
                        }
                    }
                }
                params.push((b, i, p));
                incoming.push(inc);
            }
        }
        let mut forced = HashSet::new();
        let st = loop {
            let st = solve(g, &params, &incoming, &forced);
            let mut bad = false;
            for (k, s) in st.iter().enumerate() {
                if let L::Val(v) = s {
                    if !dominates(&idom, g.nodes[v.idx()].block, params[k].0) {
                        forced.insert(params[k].2);
                        bad = true;
                    }
                }
            }
            if !bad {
                break st;
            }
        };
        let mut map: Vec<NodeId> = (0..g.nodes.len()).map(|i| NodeId(i as u32)).collect();
        let mut removals: Vec<(BlockId, usize)> = Vec::new();
        for (k, s) in st.iter().enumerate() {
            if let L::Val(v) = s {
                map[params[k].2.idx()] = *v;
                removals.push((params[k].0, params[k].1));
            }
        }
        if removals.is_empty() {
            break;
        }
        removals.sort_by(|a, b| b.1.cmp(&a.1));
        for &(b, i) in &removals {
            let p = g.blocks[b.idx()].params.remove(i);
            g.nodes[p.idx()].dead = true;
            let preds = g.blocks[b.idx()].preds.clone();
            let mut seen = Vec::new();
            for pb in preds {
                if seen.contains(&pb) {
                    continue;
                }
                seen.push(pb);
                for t in g.blocks[pb.idx()].term.targets_mut() {
                    if t.block == b {
                        t.args.remove(i);
                    }
                }
            }
        }
        g.replace_uses(&map);
    }
    g.compute_preds();
}
