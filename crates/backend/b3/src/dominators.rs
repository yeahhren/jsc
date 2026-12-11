// Ported from JavaScriptCore b3/B3Dominators.h, B3NaturalLoops.h, B3BackwardsDominators.h, B3BackwardsCFG.h and wtf/Dominators.h, wtf/NaturalLoops.h, wtf/BackwardsGraph.h, BSD-2-Clause, Copyright Apple Inc.

use crate::procedure::Procedure;
use crate::value::BlockId;

struct Graph {
    root: usize,
    succs: Vec<Vec<usize>>,
    preds: Vec<Vec<usize>>,
}

impl Graph {
    fn forward(proc: &Procedure) -> Graph {
        let n = proc.num_block_slots();
        let mut succs = vec![Vec::new(); n];
        let mut preds = vec![Vec::new(); n];
        for &b in proc.block_order() {
            for s in proc.block(b).successor_blocks() {
                if !succs[b.index()].contains(&s.index()) {
                    succs[b.index()].push(s.index());
                    preds[s.index()].push(b.index());
                }
            }
        }
        Graph { root: proc.root().index(), succs, preds }
    }

    fn backward(proc: &Procedure) -> Graph {
        let n = proc.num_block_slots();
        let root = n;
        let mut succs = vec![Vec::new(); n + 1];
        let mut preds = vec![Vec::new(); n + 1];
        let add = |from: usize, to: usize, succs: &mut Vec<Vec<usize>>, preds: &mut Vec<Vec<usize>>| {
            if !succs[from].contains(&to) {
                succs[from].push(to);
                preds[to].push(from);
            }
        };
        for &b in proc.block_order() {
            for s in proc.block(b).successor_blocks() {
                add(s.index(), b.index(), &mut succs, &mut preds);
            }
            if proc.block(b).num_successors() == 0 {
                add(root, b.index(), &mut succs, &mut preds);
            }
        }
        let mut graph = Graph { root, succs, preds };
        let forward_post = proc.blocks_in_post_order();
        loop {
            let reached = graph.reachable();
            match forward_post.iter().copied().find(|b| !reached[b.index()]) {
                None => break,
                Some(candidate) => {
                    graph.succs[root].push(candidate.index());
                    graph.preds[candidate.index()].push(root);
                }
            }
        }
        graph
    }

    fn reachable(&self) -> Vec<bool> {
        let mut seen = vec![false; self.succs.len()];
        let mut stack = vec![self.root];
        seen[self.root] = true;
        while let Some(n) = stack.pop() {
            for &s in &self.succs[n] {
                if !seen[s] {
                    seen[s] = true;
                    stack.push(s);
                }
            }
        }
        seen
    }

    fn post_order(&self) -> Vec<usize> {
        let mut seen = vec![false; self.succs.len()];
        let mut result = Vec::new();
        let mut stack = vec![(self.root, 0usize)];
        seen[self.root] = true;
        while let Some((n, i)) = stack.pop() {
            if i < self.succs[n].len() {
                stack.push((n, i + 1));
                let s = self.succs[n][i];
                if !seen[s] {
                    seen[s] = true;
                    stack.push((s, 0));
                }
            } else {
                result.push(n);
            }
        }
        result
    }
}

#[derive(Debug, Clone)]
struct DomTree {
    idom: Vec<Option<usize>>,
    children: Vec<Vec<usize>>,
    pre: Vec<u32>,
    post: Vec<u32>,
    reachable: Vec<bool>,
    preds: Vec<Vec<usize>>,
    succs: Vec<Vec<usize>>,
    root: usize,
}

impl DomTree {
    fn compute(graph: Graph) -> DomTree {
        let n = graph.succs.len();
        let post = graph.post_order();
        let mut post_number = vec![u32::MAX; n];
        for (i, &b) in post.iter().enumerate() {
            post_number[b] = i as u32;
        }
        let mut idom: Vec<Option<usize>> = vec![None; n];
        idom[graph.root] = Some(graph.root);
        let rpo: Vec<usize> = post.iter().rev().copied().collect();
        let intersect = |idom: &Vec<Option<usize>>, mut a: usize, mut b: usize| {
            while a != b {
                while post_number[a] < post_number[b] {
                    a = idom[a].unwrap();
                }
                while post_number[b] < post_number[a] {
                    b = idom[b].unwrap();
                }
            }
            a
        };
        let mut changed = true;
        while changed {
            changed = false;
            for &b in rpo.iter().skip(1) {
                let mut new_idom: Option<usize> = None;
                for &p in &graph.preds[b] {
                    if idom[p].is_none() {
                        continue;
                    }
                    new_idom = Some(match new_idom {
                        None => p,
                        Some(current) => intersect(&idom, p, current),
                    });
                }
                if new_idom.is_some() && idom[b] != new_idom {
                    idom[b] = new_idom;
                    changed = true;
                }
            }
        }
        let mut reachable = vec![false; n];
        for &b in &post {
            reachable[b] = true;
        }
        let mut children = vec![Vec::new(); n];
        for &b in &rpo {
            if b != graph.root {
                if let Some(d) = idom[b] {
                    children[d].push(b);
                }
            }
        }
        idom[graph.root] = None;
        let mut pre = vec![0u32; n];
        let mut postn = vec![0u32; n];
        let mut counter = 0u32;
        let mut stack = vec![(graph.root, 0usize)];
        pre[graph.root] = counter;
        counter += 1;
        while let Some((node, i)) = stack.pop() {
            if i < children[node].len() {
                stack.push((node, i + 1));
                let c = children[node][i];
                pre[c] = counter;
                counter += 1;
                stack.push((c, 0));
            } else {
                postn[node] = counter;
                counter += 1;
            }
        }
        DomTree { idom, children, pre, post: postn, reachable, preds: graph.preds, succs: graph.succs, root: graph.root }
    }

    fn dominates(&self, a: usize, b: usize) -> bool {
        if a >= self.reachable.len() || b >= self.reachable.len() || !self.reachable[a] || !self.reachable[b] {
            return a == b;
        }
        self.pre[a] <= self.pre[b] && self.post[b] <= self.post[a]
    }

    fn dominance_frontier_of(&self, node: usize) -> Vec<usize> {
        let mut result = Vec::new();
        let mut stack = vec![node];
        while let Some(d) = stack.pop() {
            for &s in &self.succs[d] {
                if !(self.dominates(node, s) && node != s) && !result.contains(&s) {
                    result.push(s);
                }
            }
            for &c in &self.children[d] {
                stack.push(c);
            }
        }
        result
    }

    fn iterated_dominance_frontier_of(&self, from: &[usize]) -> Vec<usize> {
        let mut result: Vec<usize> = Vec::new();
        let mut worklist: Vec<usize> = from.to_vec();
        let mut seen = vec![false; self.succs.len()];
        while let Some(node) = worklist.pop() {
            for f in self.dominance_frontier_of(node) {
                if !seen[f] {
                    seen[f] = true;
                    result.push(f);
                    worklist.push(f);
                }
            }
        }
        result
    }
}

#[derive(Debug, Clone)]
pub struct Dominators {
    tree: DomTree,
}

impl Dominators {
    pub fn compute(proc: &Procedure) -> Dominators {
        Dominators { tree: DomTree::compute(Graph::forward(proc)) }
    }
    pub fn root(&self) -> BlockId {
        BlockId(self.tree.root as u32)
    }
    pub fn idom(&self, block: BlockId) -> Option<BlockId> {
        self.tree.idom.get(block.index()).copied().flatten().map(|b| BlockId(b as u32))
    }
    pub fn is_reachable(&self, block: BlockId) -> bool {
        self.tree.reachable.get(block.index()).copied().unwrap_or(false)
    }
    pub fn dominates(&self, a: BlockId, b: BlockId) -> bool {
        self.tree.dominates(a.index(), b.index())
    }
    pub fn strictly_dominates(&self, a: BlockId, b: BlockId) -> bool {
        a != b && self.dominates(a, b)
    }
    pub fn dom_children(&self, block: BlockId) -> Vec<BlockId> {
        self.tree.children[block.index()].iter().map(|&b| BlockId(b as u32)).collect()
    }
    pub fn dominators_of(&self, block: BlockId) -> Vec<BlockId> {
        let mut result = vec![block];
        let mut current = block;
        while let Some(d) = self.idom(current) {
            result.push(d);
            current = d;
        }
        result
    }
    pub fn strict_dominators_of(&self, block: BlockId) -> Vec<BlockId> {
        let mut result = self.dominators_of(block);
        result.remove(0);
        result
    }
    pub fn blocks_dominated_by(&self, block: BlockId) -> Vec<BlockId> {
        let mut result = Vec::new();
        let mut stack = vec![block.index()];
        while let Some(b) = stack.pop() {
            result.push(BlockId(b as u32));
            stack.extend(self.tree.children[b].iter().copied());
        }
        result
    }
    pub fn dominance_frontier_of(&self, block: BlockId) -> Vec<BlockId> {
        self.tree.dominance_frontier_of(block.index()).into_iter().map(|b| BlockId(b as u32)).collect()
    }
    pub fn iterated_dominance_frontier_of(&self, blocks: &[BlockId]) -> Vec<BlockId> {
        let from: Vec<usize> = blocks.iter().map(|b| b.index()).collect();
        self.tree.iterated_dominance_frontier_of(&from).into_iter().map(|b| BlockId(b as u32)).collect()
    }
    pub fn pre_order(&self) -> Vec<BlockId> {
        let mut result = Vec::new();
        let mut stack = vec![self.tree.root];
        while let Some(b) = stack.pop() {
            result.push(BlockId(b as u32));
            for &c in self.tree.children[b].iter().rev() {
                stack.push(c);
            }
        }
        result
    }
}

#[derive(Debug, Clone)]
pub struct BackwardsDominators {
    tree: DomTree,
}

impl BackwardsDominators {
    pub fn compute(proc: &Procedure) -> BackwardsDominators {
        BackwardsDominators { tree: DomTree::compute(Graph::backward(proc)) }
    }
    pub fn dominates(&self, a: BlockId, b: BlockId) -> bool {
        self.tree.dominates(a.index(), b.index())
    }
    pub fn strictly_dominates(&self, a: BlockId, b: BlockId) -> bool {
        a != b && self.dominates(a, b)
    }
    pub fn idom(&self, block: BlockId) -> Option<BlockId> {
        let d = self.tree.idom.get(block.index()).copied().flatten()?;
        if d == self.tree.root { None } else { Some(BlockId(d as u32)) }
    }
    pub fn post_dominance_frontier_of(&self, block: BlockId) -> Vec<BlockId> {
        self.tree.dominance_frontier_of(block.index()).into_iter().filter(|&b| b != self.tree.root).map(|b| BlockId(b as u32)).collect()
    }
    pub fn _preds(&self, block: BlockId) -> usize {
        self.tree.preds[block.index()].len()
    }
}

#[derive(Debug, Clone)]
pub struct NaturalLoop {
    pub header: BlockId,
    pub index: usize,
    pub body: Vec<BlockId>,
    pub outer_loop_index: Option<usize>,
}

impl NaturalLoop {
    pub fn size(&self) -> usize {
        self.body.len()
    }
    pub fn at(&self, i: usize) -> BlockId {
        self.body[i]
    }
    pub fn contains(&self, block: BlockId) -> bool {
        self.body.contains(&block)
    }
}

#[derive(Debug, Clone)]
pub struct NaturalLoops {
    loops: Vec<NaturalLoop>,
    inner_most_loop_of: Vec<Option<usize>>,
}

impl NaturalLoops {
    pub fn compute(proc: &Procedure, dominators: &Dominators) -> NaturalLoops {
        let n = proc.num_block_slots();
        let mut loops: Vec<NaturalLoop> = Vec::new();
        let mut header_to_loop: Vec<Option<usize>> = vec![None; n];
        let mut back_edges: Vec<Vec<BlockId>> = Vec::new();
        for &b in proc.block_order() {
            if !dominators.is_reachable(b) {
                continue;
            }
            for s in proc.block(b).successor_blocks() {
                if !dominators.dominates(s, b) {
                    continue;
                }
                let index = match header_to_loop[s.index()] {
                    Some(i) => i,
                    None => {
                        let i = loops.len();
                        loops.push(NaturalLoop { header: s, index: i, body: vec![s], outer_loop_index: None });
                        back_edges.push(Vec::new());
                        header_to_loop[s.index()] = Some(i);
                        i
                    }
                };
                if !back_edges[index].contains(&b) {
                    back_edges[index].push(b);
                }
            }
        }
        for (i, l) in loops.iter_mut().enumerate() {
            let mut in_body = vec![false; n];
            in_body[l.header.index()] = true;
            let mut worklist: Vec<BlockId> = Vec::new();
            for &tail in &back_edges[i] {
                if !in_body[tail.index()] {
                    in_body[tail.index()] = true;
                    l.body.push(tail);
                    worklist.push(tail);
                }
            }
            while let Some(b) = worklist.pop() {
                for &p in &proc.block(b).predecessors {
                    if !dominators.is_reachable(p) || in_body[p.index()] {
                        continue;
                    }
                    in_body[p.index()] = true;
                    l.body.push(p);
                    worklist.push(p);
                }
            }
        }
        let mut inner_most_loop_of: Vec<Option<usize>> = vec![None; n];
        for l in &loops {
            for &b in &l.body {
                match inner_most_loop_of[b.index()] {
                    Some(current) if loops[current].size() <= l.size() => {}
                    _ => inner_most_loop_of[b.index()] = Some(l.index),
                }
            }
        }
        for i in 0..loops.len() {
            let header = loops[i].header;
            let mut best: Option<usize> = None;
            for (j, other) in loops.iter().enumerate() {
                if j == i {
                    continue;
                }
                if other.contains(header) && other.size() > loops[i].size() {
                    match best {
                        Some(b) if loops[b].size() <= other.size() => {}
                        _ => best = Some(j),
                    }
                }
            }
            loops[i].outer_loop_index = best;
        }
        NaturalLoops { loops, inner_most_loop_of }
    }
    pub fn num_loops(&self) -> usize {
        self.loops.len()
    }
    pub fn loop_at(&self, index: usize) -> &NaturalLoop {
        &self.loops[index]
    }
    pub fn loops(&self) -> &[NaturalLoop] {
        &self.loops
    }
    pub fn header_of(&self, block: BlockId) -> Option<&NaturalLoop> {
        let l = self.inner_most_loop_of(block)?;
        if l.header == block { Some(l) } else { None }
    }
    pub fn inner_most_loop_of(&self, block: BlockId) -> Option<&NaturalLoop> {
        self.inner_most_loop_of.get(block.index()).copied().flatten().map(|i| &self.loops[i])
    }
    pub fn inner_most_outer_loop(&self, l: &NaturalLoop) -> Option<&NaturalLoop> {
        l.outer_loop_index.map(|i| &self.loops[i])
    }
    pub fn belongs_to(&self, block: BlockId, l: &NaturalLoop) -> bool {
        let mut current = self.inner_most_loop_of(block);
        while let Some(c) = current {
            if c.index == l.index {
                return true;
            }
            current = self.inner_most_outer_loop(c);
        }
        false
    }
    pub fn loop_depth(&self, block: BlockId) -> usize {
        let mut depth = 0;
        let mut current = self.inner_most_loop_of(block);
        while let Some(c) = current {
            depth += 1;
            current = self.inner_most_outer_loop(c);
        }
        depth
    }
    pub fn loops_of(&self, block: BlockId) -> Vec<&NaturalLoop> {
        let mut result = Vec::new();
        let mut current = self.inner_most_loop_of(block);
        while let Some(c) = current {
            result.push(c);
            current = self.inner_most_outer_loop(c);
        }
        result
    }
}
