use super::graph::*;
use super::node::*;

struct Dom {
    idom: Vec<Option<BlockId>>,
    pos: Vec<(BlockId, i64)>,
}

impl Dom {
    fn dominates(&self, a: BlockId, b: BlockId) -> bool {
        let mut c = b;
        loop {
            if c == a {
                return true;
            }
            match self.idom[c.idx()] {
                Some(p) if p != c => c = p,
                _ => return false,
            }
        }
    }

    fn avail(&self, def: NodeId, at_block: BlockId, at_pos: i64) -> bool {
        let (db, dp) = self.pos[def.idx()];
        if dp == i64::MIN {
            return false;
        }
        if db == at_block {
            dp < at_pos
        } else {
            self.dominates(db, at_block)
        }
    }
}

fn phantom_avail(g: &Graph, d: &Dom, n: NodeId, b: BlockId, at: i64, depth: u32) -> bool {
    if depth > 64 {
        return false;
    }
    g.node(n).kids.iter().all(|e| {
        let m = e.node();
        if m == g.exc || g.node(m).dead {
            return false;
        }
        if g.node(m).kind.phantom() {
            return phantom_avail(g, d, m, b, at, depth + 1);
        }
        d.avail(m, b, at) && g.node(m).kind.repr() == Repr::Boxed
    })
}

pub fn verify(g: &Graph) -> Result<(), String> {
    let (_, idom) = g.idom();
    let mut pos = vec![(BlockId(0), i64::MIN); g.nodes.len()];
    for b in g.live_blocks() {
        let blk = g.block(b);
        if idom[b.idx()].is_none() {
            return Err(format!("b{} unreachable but live", b.0));
        }
        for &p in &blk.params {
            pos[p.idx()] = (b, -1);
        }
        for (i, &n) in blk.insts.iter().enumerate() {
            if g.node(n).dead {
                return Err(format!("dead v{} listed in b{}", n.0, b.0));
            }
            if g.node(n).block != b {
                return Err(format!("v{} block mismatch", n.0));
            }
            pos[n.idx()] = (b, i as i64);
        }
    }
    let d = Dom { idom, pos };
    let check_state = |f: FsId, b: BlockId, at: i64, what: &str| -> Result<(), String> {
        let s = &g.states[f.0 as usize];
        for e in &s.slots {
            let n = e.node();
            if n == g.exc {
                continue;
            }
            if g.node(n).kind.phantom() {
                if g.node(n).dead || !phantom_avail(g, &d, n, b, at, 0) {
                    return Err(format!("{what}: state fs{} phantom v{} not available", f.0, n.0));
                }
                continue;
            }
            if g.node(n).dead || !d.avail(n, b, at) {
                return Err(format!("{what}: state fs{} slot v{} not available", f.0, n.0));
            }
            if g.node(n).kind.repr() != Repr::Boxed {
                return Err(format!("{what}: state fs{} slot v{} not boxed", f.0, n.0));
            }
        }
        Ok(())
    };
    for b in g.live_blocks() {
        let blk = g.block(b);
        for (i, &n) in blk.insts.iter().enumerate() {
            let node = g.node(n);
            for (k, e) in node.kids.iter().enumerate() {
                let m = e.node();
                if !d.avail(m, b, i as i64) {
                    return Err(format!("v{} kid {k} v{} does not dominate", n.0, m.0));
                }
                let r = g.node(m).kind.repr();
                let want_any = matches!(node.kind, Kind::Proj(_)) || matches!(g.node(m).kind, Kind::EnvCell(_) | Kind::EnvSlot(..));
                if !want_any && r != Repr::Boxed {
                    return Err(format!("v{} kid {k} v{} has repr {:?}", n.0, m.0, r));
                }
            }
            if let Kind::Proj(_) = node.kind {
                if !matches!(g.node(node.kids[0].node()).kind, Kind::Generic { .. } | Kind::VecLoop(_) | Kind::HofElem | Kind::ForInNext) {
                    return Err(format!("v{} projects a non-generic node", n.0));
                }
            }
            if node.kind.exits() && node.fs.is_none() {
                return Err(format!("v{} exits without a frame state", n.0));
            }
            if let Some(f) = node.fs {
                check_state(f, b, i as i64, &format!("v{}", n.0))?;
            }
            if let Some(f) = node.cfs {
                check_state(f, b, i as i64 + 1, &format!("v{}", n.0))?;
            }
        }
        let end = blk.insts.len() as i64;
        match &blk.term {
            Term::None => return Err(format!("b{} has no terminator", b.0)),
            Term::Branch { cond, .. } => {
                if g.node(cond.node()).kind.repr() != Repr::Bool {
                    return Err(format!("b{} branch condition v{} is not a bool", b.0, cond.node().0));
                }
                if !d.avail(cond.node(), b, end) {
                    return Err(format!("b{} branch condition does not dominate", b.0));
                }
            }
            _ => {}
        }
        for t in blk.term.targets() {
            let tb = g.block(t.block);
            if tb.dead {
                return Err(format!("b{} jumps to dead b{}", b.0, t.block.0));
            }
            if tb.params.len() != t.args.len() {
                return Err(format!(
                    "b{} -> b{}: {} args for {} params",
                    b.0,
                    t.block.0,
                    t.args.len(),
                    tb.params.len()
                ));
            }
            for e in &t.args {
                if !d.avail(e.node(), b, end) || g.node(e.node()).kind.repr() != Repr::Boxed {
                    return Err(format!("b{} -> b{}: bad arg v{}", b.0, t.block.0, e.node().0));
                }
            }
            if !tb.preds.contains(&b) {
                return Err(format!("b{} missing pred b{}", t.block.0, b.0));
            }
        }
        if let Some(f) = blk.term.fs() {
            check_state(f, b, end, &format!("b{} term", b.0))?;
        }
        if let Term::Return(e) | Term::Throw { v: e, .. } = &blk.term {
            if !d.avail(e.node(), b, end) {
                return Err(format!("b{} returns unavailable v{}", b.0, e.node().0));
            }
        }
    }
    Ok(())
}
