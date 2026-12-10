use crate::ssa::ir::*;
use std::collections::HashMap;

#[derive(Clone)]
struct Bits(Vec<u64>);

impl Bits {
    fn new(n: usize) -> Bits {
        Bits(vec![0; n.div_ceil(64)])
    }
    fn get(&self, i: usize) -> bool {
        self.0[i / 64] & (1 << (i % 64)) != 0
    }
    fn set(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }
    fn clear(&mut self, i: usize) {
        self.0[i / 64] &= !(1 << (i % 64));
    }
    fn union(&mut self, o: &Bits) -> bool {
        let mut ch = false;
        for (a, b) in self.0.iter_mut().zip(o.0.iter()) {
            let n = *a | *b;
            if n != *a {
                *a = n;
                ch = true;
            }
        }
        ch
    }
}

struct Rc<'a> {
    g: &'a Graph,
    idx: Vec<Option<usize>>,
    ids: Vec<NodeId>,
}

impl<'a> Rc<'a> {
    fn tracked(&self, n: NodeId) -> Option<usize> {
        self.idx[n.idx()]
    }

    fn owned(&self, n: NodeId) -> bool {
        self.g.owned(n)
    }

    fn state_nodes(&self, f: FsId) -> Vec<NodeId> {
        self.g.states[f.0 as usize].slots.iter().map(|e| e.node()).filter(|n| *n != self.g.exc).collect()
    }

    fn term_uses(&self, b: BlockId) -> Vec<NodeId> {
        let blk = self.g.block(b);
        let mut v: Vec<NodeId> = blk.term.uses().iter().map(|e| e.node()).collect();
        if let Some(f) = blk.term.fs() {
            v.extend(self.state_nodes(f));
        }
        v
    }

    fn block_live_in(&self, b: BlockId, out: &Bits) -> Bits {
        let mut live = out.clone();
        for n in self.term_uses(b) {
            if let Some(i) = self.tracked(n) {
                live.set(i);
            }
        }
        for &n in self.g.block(b).insts.iter().rev() {
            self.step_back(n, &mut live);
        }
        for &p in &self.g.block(b).params {
            if let Some(i) = self.tracked(p) {
                live.clear(i);
            }
        }
        live
    }

    fn step_back(&self, n: NodeId, live: &mut Bits) {
        let node = self.g.node(n);
        if let Some(f) = node.cfs {
            for m in self.state_nodes(f) {
                if let Some(i) = self.tracked(m) {
                    live.set(i);
                }
            }
        }
        if let Some(i) = self.tracked(n) {
            live.clear(i);
        }
        for (k, e) in node.kids.iter().enumerate() {
            if node.kind.own(k) == Own::Structural {
                continue;
            }
            if let Some(i) = self.tracked(e.node()) {
                live.set(i);
            }
        }
        if let Some(f) = node.fs {
            for m in self.state_nodes(f) {
                if let Some(i) = self.tracked(m) {
                    live.set(i);
                }
            }
        }
    }

    fn live_after_term(&self, b: BlockId, live_in: &[Bits]) -> Bits {
        let mut out = Bits::new(self.ids.len());
        for s in self.g.succs(b) {
            out.union(&live_in[s.idx()]);
        }
        out
    }

    fn held(&self, live: &Bits) -> Vec<NodeId> {
        let mut v = Vec::new();
        for (i, &n) in self.ids.iter().enumerate() {
            if live.get(i) && self.owned(n) {
                v.push(n);
            }
        }
        v
    }
}

fn add(g: &mut Graph, b: BlockId, kind: Kind, x: NodeId, pc: u32) -> NodeId {
    g.make_node(b, kind, vec![Edge::of(x)], pc)
}

pub fn run(g: &mut Graph) {
    g.compute_preds();
    let mut idx = vec![None; g.nodes.len()];
    let mut ids = Vec::new();
    for b in g.live_blocks() {
        let blk = g.block(b);
        for &n in blk.params.iter().chain(blk.insts.iter()) {
            if g.may_rc(n) && idx[n.idx()].is_none() {
                idx[n.idx()] = Some(ids.len());
                ids.push(n);
            }
        }
    }
    let nb = g.blocks.len();
    let order = g.rpo();
    let (live_in, live_out) = {
        let rc = Rc { g, idx: idx.clone(), ids: ids.clone() };
        let mut live_in = vec![Bits::new(ids.len()); nb];
        let mut changed = true;
        while changed {
            changed = false;
            for &b in order.iter().rev() {
                let out = rc.live_after_term(b, &live_in);
                let li = rc.block_live_in(b, &out);
                if live_in[b.idx()].union(&li) {
                    changed = true;
                }
            }
        }
        let live_out: Vec<Bits> = (0..nb).map(|b| rc.live_after_term(BlockId(b as u32), &live_in)).collect();
        (live_in, live_out)
    };
    let mut edge_jobs: Vec<(BlockId, usize, Vec<(NodeId, i32)>)> = Vec::new();
    let mut new_insts: HashMap<BlockId, Vec<NodeId>> = HashMap::new();
    let mut fails: Vec<(NodeId, Vec<NodeId>)> = Vec::new();
    let mut bfails: Vec<(BlockId, Vec<NodeId>)> = Vec::new();
    let mut plan_nodes: Vec<(BlockId, Kind, NodeId, u32, usize, bool)> = Vec::new();
    {
        let rc = Rc { g, idx: idx.clone(), ids: ids.clone() };
        for &b in &order {
            let blk = g.block(b);
            let mut live = live_out[b.idx()].clone();
            let tu = rc.term_uses(b);
            match &blk.term {
                Term::Jump(_) | Term::Branch { .. } => {
                    let mut before = live.clone();
                    for n in &tu {
                        if let Some(i) = rc.tracked(*n) {
                            before.set(i);
                        }
                    }
                    for (ti, t) in blk.term.targets().iter().enumerate() {
                        let mut need: HashMap<NodeId, i32> = HashMap::new();
                        for a in &t.args {
                            if rc.tracked(a.node()).is_some() {
                                *need.entry(a.node()).or_default() += 1;
                            }
                        }
                        let li = &live_in[t.block.idx()];
                        let mut deltas = Vec::new();
                        for (i, &x) in ids.iter().enumerate() {
                            let c = need.get(&x).copied().unwrap_or(0);
                            let d = if rc.owned(x) {
                                if !before.get(i) {
                                    continue;
                                }
                                c + li.get(i) as i32 - 1
                            } else {
                                c
                            };
                            if d != 0 {
                                deltas.push((x, d));
                            }
                        }
                        if !deltas.is_empty() {
                            edge_jobs.push((b, ti, deltas));
                        }
                    }
                    live = before;
                }
                Term::Return(e) => {
                    let x = e.node();
                    live = Bits::new(ids.len());
                    if let Some(i) = rc.tracked(x) {
                        live.set(i);
                        if !rc.owned(x) {
                            plan_nodes.push((b, Kind::Retain, x, 0, usize::MAX, false));
                        }
                    }
                }
                Term::Throw { v, cfs } => {
                    let x = v.node();
                    let mut after = Bits::new(ids.len());
                    if let Some(f) = cfs {
                        for m in rc.state_nodes(*f) {
                            if let Some(i) = rc.tracked(m) {
                                after.set(i);
                            }
                        }
                    }
                    bfails.push((b, rc.held(&after)));
                    live = after.clone();
                    if let Some(i) = rc.tracked(x) {
                        let r = if rc.owned(x) { after.get(i) as i32 } else { 1 };
                        for _ in 0..r {
                            plan_nodes.push((b, Kind::Retain, x, 0, usize::MAX, false));
                        }
                        live.set(i);
                    }
                }
                Term::Exit(_) => {
                    live = Bits::new(ids.len());
                    for n in &tu {
                        if let Some(i) = rc.tracked(*n) {
                            live.set(i);
                        }
                    }
                    bfails.push((b, rc.held(&live)));
                }
                Term::None => {}
            }
            let insts = blk.insts.clone();
            let mut out_list: Vec<NodeId> = Vec::new();
            let mut pending: Vec<(Kind, NodeId, bool)> = Vec::new();
            for (pos, &n) in insts.iter().enumerate().rev() {
                let node = g.node(n);
                let mut after = live.clone();
                if let Some(f) = node.cfs {
                    for m in rc.state_nodes(f) {
                        if let Some(i) = rc.tracked(m) {
                            after.set(i);
                        }
                    }
                }
                let mut uses: HashMap<NodeId, (i32, i32)> = HashMap::new();
                let mut borrow_kids = Vec::new();
                for (k, e) in node.kids.iter().enumerate() {
                    let o = node.kind.own(k);
                    if o == Own::Structural || rc.tracked(e.node()).is_none() {
                        continue;
                    }
                    let ent = uses.entry(e.node()).or_default();
                    if o == Own::Consume {
                        ent.0 += 1;
                    } else {
                        ent.1 += 1;
                        borrow_kids.push(e.node());
                    }
                }
                if let Some(f) = node.fs {
                    for m in rc.state_nodes(f) {
                        if rc.tracked(m).is_some() {
                            uses.entry(m).or_default().1 += 1;
                        }
                    }
                }
                let mut pre: Vec<NodeId> = Vec::new();
                let mut post: Vec<NodeId> = Vec::new();
                let mut keys: Vec<NodeId> = uses.keys().copied().collect();
                keys.sort();
                for x in keys {
                    let (c, _) = uses[&x];
                    let i = rc.tracked(x).unwrap();
                    if rc.owned(x) {
                        let r = c + after.get(i) as i32 - 1;
                        if r < 0 {
                            post.push(x);
                        }
                        for _ in 0..r.max(0) {
                            pre.push(x);
                        }
                    } else {
                        for _ in 0..c {
                            pre.push(x);
                        }
                    }
                }
                if let Some(i) = rc.tracked(n) {
                    if rc.owned(n) && !after.get(i) {
                        post.push(n);
                    }
                }
                let mut before = after.clone();
                if let Some(i) = rc.tracked(n) {
                    before.clear(i);
                }
                for x in uses.keys() {
                    before.set(rc.tracked(*x).unwrap());
                }
                if node.kind.may_throw() {
                    let mut h = after.clone();
                    if let Some(i) = rc.tracked(n) {
                        h.clear(i);
                    }
                    for x in &borrow_kids {
                        h.set(rc.tracked(*x).unwrap());
                    }
                    fails.push((n, rc.held(&h)));
                } else if node.kind.exits() {
                    fails.push((n, rc.held(&before)));
                }
                for x in post.into_iter().rev() {
                    pending.push((Kind::Release, x, true));
                }
                pending.push((Kind::Param, n, false));
                for x in pre.into_iter().rev() {
                    pending.push((Kind::Retain, x, true));
                }
                let _ = pos;
                live = before;
            }
            for (kind, x, synth) in pending.into_iter().rev() {
                if synth {
                    let pc = g.node(x).pc;
                    plan_nodes.push((b, kind, x, pc, out_list.len(), true));
                    out_list.push(NodeId(u32::MAX));
                } else {
                    out_list.push(x);
                }
            }
            for &p in &blk.params {
                if let Some(i) = rc.tracked(p) {
                    if rc.owned(p) && !live.get(i) {
                        plan_nodes.push((b, Kind::Release, p, blk.pc.unwrap_or(0), usize::MAX - 1, true));
                    }
                }
            }
            new_insts.insert(b, out_list);
        }
    }
    let _ = live_in;
    let mut by_block: HashMap<BlockId, Vec<(Kind, NodeId, u32, usize)>> = HashMap::new();
    for (b, k, x, pc, pos, _) in plan_nodes {
        by_block.entry(b).or_default().push((k, x, pc, pos));
    }
    for (b, list) in new_insts.iter_mut() {
        let items = by_block.remove(b).unwrap_or_default();
        let mut head = Vec::new();
        let mut tail = Vec::new();
        for (k, x, pc, pos) in items {
            let id = add(g, *b, k, x, pc);
            if pos == usize::MAX {
                tail.push(id);
            } else if pos == usize::MAX - 1 {
                head.push(id);
            } else {
                list[pos] = id;
            }
        }
        let mut full = head;
        full.extend(list.iter().copied());
        full.extend(tail);
        g.blocks[b.idx()].insts = full;
    }
    for (n, h) in fails {
        g.nodes[n.idx()].fail = h;
    }
    for (b, h) in bfails {
        g.blocks[b.idx()].fail = h;
    }
    for (b, ti, deltas) in edge_jobs {
        let multi = g.succs(b).len() > 1;
        let target_block = g.blocks[b.idx()].term.targets()[ti].block;
        let host = if multi {
            let nbk = g.add_block(None);
            g.blocks[nbk.idx()].cold = false;
            let args = std::mem::take(&mut g.blocks[b.idx()].term.targets_mut()[ti].args);
            g.blocks[nbk.idx()].term = Term::Jump(Target { block: target_block, args });
            g.blocks[b.idx()].term.targets_mut()[ti].block = nbk;
            nbk
        } else {
            b
        };
        for (x, d) in deltas {
            let k = if d > 0 { Kind::Retain } else { Kind::Release };
            for _ in 0..d.abs() {
                let id = add(g, host, k.clone(), x, 0);
                g.blocks[host.idx()].insts.push(id);
            }
        }
    }
    g.compute_preds();
}
