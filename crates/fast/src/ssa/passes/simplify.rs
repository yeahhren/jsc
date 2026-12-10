use crate::ssa::ir::*;

pub fn prune_params(g: &mut Graph) {
    loop {
        g.compute_preds();
        let mut map: Vec<NodeId> = (0..g.nodes.len()).map(|i| NodeId(i as u32)).collect();
        let mut doomed = vec![false; g.nodes.len()];
        let mut removals: Vec<(BlockId, usize)> = Vec::new();
        for b in g.live_blocks() {
            if b == g.entry {
                continue;
            }
            let params = g.blocks[b.idx()].params.clone();
            let preds = g.blocks[b.idx()].preds.clone();
            for (i, &p) in params.iter().enumerate() {
                let mut only: Option<NodeId> = None;
                let mut ok = true;
                for &pb in &preds {
                    for t in g.blocks[pb.idx()].term.targets() {
                        if t.block != b {
                            continue;
                        }
                        let a = t.args[i].node();
                        if a == p {
                            continue;
                        }
                        match only {
                            None => only = Some(a),
                            Some(o) if o == a => {}
                            _ => ok = false,
                        }
                    }
                }
                if !ok {
                    continue;
                }
                let Some(v) = only else { continue };
                if doomed[v.idx()] {
                    continue;
                }
                doomed[p.idx()] = true;
                map[p.idx()] = v;
                removals.push((b, i));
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
