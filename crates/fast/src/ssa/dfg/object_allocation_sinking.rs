// Ported from JavaScriptCore dfg/DFGObjectAllocationSinkingPhase.cpp, BSD-2-Clause, Copyright Apple Inc.
use crate::ssa::ir::{BlockId, Edge, FsId, Graph, Kind, NodeId, SpecType, Term};
use overture_engine::fast_ic::KIND_ADD_PLAIN;
use overture_air::fx::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Site {
    Node(NodeId),
    Term(BlockId),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Alloc {
    Object(u32),
    Array,
    Closure(u32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Promoted {
    Def(usize, Edge),
    Read(usize),
    Check,
    Length,
}

#[derive(Clone, Debug)]
struct SiteInfo {
    block: BlockId,
    pos: usize,
    escape: bool,
    op: Option<Promoted>,
    states: bool,
}

struct Region {
    full: HashSet<BlockId>,
    block: BlockId,
    pos: usize,
}

impl Region {
    fn contains(&self, b: BlockId, pos: usize) -> bool {
        self.full.contains(&b) || (b == self.block && pos >= self.pos)
    }
}

struct ObjectAllocationSinkingPhase<'g> {
    g: &'g mut Graph,
    fb: &'g crate::Feedback,
    idom: Vec<Option<BlockId>>,
    has_generic: bool,
}

struct Promotion {
    home: BlockId,
    chain: Vec<(usize, u64)>,
    defs: HashMap<BlockId, Vec<(usize, usize, Edge)>>,
    entry: HashMap<(BlockId, usize), Edge>,
    undef: Edge,
}

impl Promotion {
    fn count_at(&self, b: BlockId, pos: usize) -> usize {
        if b == self.home {
            self.chain.iter().filter(|(p, _)| *p < pos).count()
        } else {
            self.chain.len()
        }
    }

    fn shape_at(&self, b: BlockId, pos: usize) -> u64 {
        match self.count_at(b, pos) {
            0 => 0,
            k => self.chain[k - 1].1,
        }
    }
}

fn read(g: &mut Graph, pr: &mut Promotion, b: BlockId, pos: usize, slot: usize) -> Edge {
    if let Some(ds) = pr.defs.get(&b) {
        if let Some(&(_, _, v)) = ds.iter().filter(|(p, s, _)| *p < pos && *s == slot).max_by_key(|(p, _, _)| *p) {
            return v;
        }
    }
    if b == pr.home {
        return pr.undef;
    }
    read_entry(g, pr, b, slot)
}

fn read_entry(g: &mut Graph, pr: &mut Promotion, b: BlockId, slot: usize) -> Edge {
    if let Some(&e) = pr.entry.get(&(b, slot)) {
        return e;
    }
    let mut preds = g.blocks[b.idx()].preds.clone();
    preds.sort();
    preds.dedup();
    if preds.len() == 1 {
        let p = preds[0];
        let edges = g.blocks[p.idx()].term.targets().iter().filter(|t| t.block == b).count();
        if edges == 1 {
            let end = g.blocks[p.idx()].insts.len();
            let v = read(g, pr, p, end, slot);
            pr.entry.insert((b, slot), v);
            return v;
        }
    }
    let param = g.add_param(b);
    let e = Edge::of(param);
    pr.entry.insert((b, slot), e);
    for p in preds {
        let end = g.blocks[p.idx()].insts.len();
        let v = read(g, pr, p, end, slot);
        for t in g.blocks[p.idx()].term.targets_mut() {
            if t.block == b {
                t.args.push(Edge::of(v.node()));
            }
        }
    }
    e
}

impl<'g> ObjectAllocationSinkingPhase<'g> {
    fn dominates(&self, a: BlockId, mut b: BlockId) -> bool {
        loop {
            if a == b {
                return true;
            }
            match self.idom[b.idx()] {
                Some(p) if p != b => b = p,
                _ => return false,
            }
        }
    }

    fn point_dominates(&self, a: (BlockId, usize), b: (BlockId, usize)) -> bool {
        if a.0 == b.0 {
            a.1 <= b.1
        } else {
            self.dominates(a.0, b.0)
        }
    }

    fn candidates(&self) -> Vec<NodeId> {
        let mut v = Vec::new();
        for b in self.g.live_blocks() {
            for &n in &self.g.blocks[b.idx()].insts {
                match self.g.nodes[n.idx()].kind {
                    Kind::NewObject(_) | Kind::NewArray => v.push(n),
                    Kind::Closure(_) if !self.has_generic => v.push(n),
                    _ => {}
                }
            }
        }
        v.sort();
        v
    }

    fn state_has(&self, f: FsId, objs: &HashSet<NodeId>) -> bool {
        self.g.states[f.0 as usize].slots.iter().any(|e| objs.contains(&e.node()))
    }

    fn site_states(&self, s: Site) -> Vec<FsId> {
        match s {
            Site::Node(n) => [self.g.nodes[n.idx()].fs, self.g.nodes[n.idx()].cfs].into_iter().flatten().collect(),
            Site::Term(b) => self.g.blocks[b.idx()].term.fs().into_iter().collect(),
        }
    }

    fn region(&self, home: BlockId, at: BlockId, pos: usize) -> Region {
        let mut full = HashSet::default();
        let mut work: Vec<BlockId> = self.g.succs(at);
        while let Some(s) = work.pop() {
            if s == home || !full.insert(s) {
                continue;
            }
            work.extend(self.g.succs(s));
        }
        Region { full, block: at, pos }
    }

    fn sink(&mut self, a: NodeId) -> bool {
        let alloc = match self.g.nodes[a.idx()].kind {
            Kind::NewObject(cap) => Alloc::Object(cap),
            Kind::NewArray => Alloc::Array,
            Kind::Closure(i) => Alloc::Closure(i),
            _ => return false,
        };
        let home = self.g.nodes[a.idx()].block;
        let mut pos: HashMap<NodeId, (BlockId, usize)> = HashMap::default();
        let live = self.g.live_blocks();
        for &b in &live {
            for (i, &n) in self.g.blocks[b.idx()].insts.iter().enumerate() {
                pos.insert(n, (b, i));
            }
        }
        let Some(&(_, home_pos)) = pos.get(&a) else { return false };

        let mut objs: HashSet<NodeId> = HashSet::default();
        objs.insert(a);
        loop {
            let before = objs.len();
            for &b in &live {
                for &n in &self.g.blocks[b.idx()].insts {
                    let node = &self.g.nodes[n.idx()];
                    if matches!(node.kind, Kind::CheckShape { .. }) && objs.contains(&node.kids[0].node()) {
                        objs.insert(n);
                    }
                }
            }
            if objs.len() == before {
                break;
            }
        }
        for node in self.g.nodes.iter() {
            if !node.dead && node.kind.phantom() && node.kids.iter().any(|e| objs.contains(&e.node())) {
                return false;
            }
        }

        let mut chain: Vec<(usize, u64)> = Vec::new();
        {
            let insts = &self.g.blocks[home.idx()].insts;
            let mut cur = 0u64;
            for (i, &n) in insts.iter().enumerate().skip(home_pos + 1) {
                let node = &self.g.nodes[n.idx()];
                match (alloc, &node.kind) {
                    (Alloc::Object(_), Kind::InitProp { site, .. }) if objs.contains(&node.kids[0].node()) => {
                        if objs.contains(&node.kids[1].node()) || *site == 0 {
                            break;
                        }
                        let c = self.fb.prop(*site as usize);
                        if c.kind != KIND_ADD_PLAIN || c.shape as u64 != cur || c.to <= 1 {
                            break;
                        }
                        cur = c.to as u64;
                        chain.push((i, cur));
                    }
                    (Alloc::Array, Kind::ArrayPush) if objs.contains(&node.kids[0].node()) => {
                        if objs.contains(&node.kids[1].node()) {
                            break;
                        }
                        chain.push((i, 0));
                    }
                    _ => {}
                }
            }
        }
        let mut pr = Promotion { home, chain, defs: HashMap::default(), entry: HashMap::default(), undef: Edge::of(self.g.undef) };

        let mut sites: HashMap<Site, SiteInfo> = HashMap::default();
        for &b in &live {
            let insts = self.g.blocks[b.idx()].insts.clone();
            for (i, &n) in insts.iter().enumerate() {
                if n == a {
                    continue;
                }
                let node = &self.g.nodes[n.idx()];
                let uses: Vec<usize> = (0..node.kids.len()).filter(|&k| objs.contains(&node.kids[k].node())).collect();
                let states = [node.fs, node.cfs].into_iter().flatten().any(|f| self.state_has(f, &objs));
                if uses.is_empty() && !states {
                    continue;
                }
                let mut escape = false;
                let mut op = None;
                for &k in &uses {
                    let other = node.kids.iter().enumerate().any(|(j, e)| j != k && objs.contains(&e.node()));
                    let p = match (alloc, &node.kind, k) {
                        (_, Kind::CheckShape { shape, .. }, 0) => match alloc {
                            Alloc::Object(_) => {
                                let want = pr.shape_at(b, i);
                                let ok = if want == 0 { *shape <= 1 } else { *shape == want };
                                ok.then_some(Promoted::Check)
                            }
                            _ => None,
                        },
                        (Alloc::Object(_), Kind::InitProp { .. }, 0) if !other => {
                            pr.chain.iter().position(|(p, _)| b == home && *p == i).map(|s| Promoted::Def(s, node.kids[1]))
                        }
                        (Alloc::Array, Kind::ArrayPush, 0) if !other => {
                            pr.chain.iter().position(|(p, _)| b == home && *p == i).map(|s| Promoted::Def(s, node.kids[1]))
                        }
                        (Alloc::Object(_), Kind::PutByOffset { idx, .. }, 0) if !other => {
                            ((*idx as usize) < pr.count_at(b, i)).then_some(Promoted::Def(*idx as usize, node.kids[1]))
                        }
                        (Alloc::Object(_), Kind::GetByOffset { idx, holder: 0, .. }, 0) => {
                            ((*idx as usize) < pr.count_at(b, i)).then_some(Promoted::Read(*idx as usize))
                        }
                        (Alloc::Array, Kind::GetLength, 0) => Some(Promoted::Length),
                        _ => None,
                    };
                    match p {
                        Some(p) => op = Some(p),
                        None => escape = true,
                    }
                }
                sites.insert(Site::Node(n), SiteInfo { block: b, pos: i, escape, op, states });
            }
            let term = &self.g.blocks[b.idx()].term;
            let escape = term.uses().iter().any(|e| objs.contains(&e.node()));
            let states = term.fs().is_some_and(|f| self.state_has(f, &objs));
            if escape || states {
                sites.insert(Site::Term(b), SiteInfo { block: b, pos: insts.len(), escape, op: None, states });
            }
        }

        let escapes: Vec<Site> = sites.iter().filter(|(_, s)| s.escape).map(|(k, _)| *k).collect();
        let regions: HashMap<Site, Region> = escapes
            .iter()
            .map(|&e| {
                let s = &sites[&e];
                (e, self.region(home, s.block, s.pos))
            })
            .collect();
        for (&e, r) in &regions {
            let at = (sites[&e].block, sites[&e].pos);
            for s in sites.values() {
                if r.contains(s.block, s.pos) && !self.point_dominates(at, (s.block, s.pos)) {
                    return false;
                }
            }
        }
        let roots: Vec<Site> = escapes
            .iter()
            .copied()
            .filter(|&e| {
                let s = &sites[&e];
                !regions.iter().any(|(&o, r)| o != e && r.contains(s.block, s.pos))
            })
            .collect();
        for &r in &roots {
            let s = &sites[&r];
            if regions[&r].full.contains(&s.block) {
                return false;
            }
        }
        let mut assign: HashMap<Site, Site> = HashMap::default();
        for (&k, s) in &sites {
            let owners: Vec<Site> = roots.iter().copied().filter(|r| regions[r].contains(s.block, s.pos)).collect();
            match owners.len() {
                0 if s.escape => return false,
                0 => {}
                1 => {
                    assign.insert(k, owners[0]);
                }
                _ => return false,
            }
        }

        let mut real_alias: HashSet<NodeId> = HashSet::default();
        for &c in objs.iter().filter(|&&c| c != a) {
            if let Some(&r) = assign.get(&Site::Node(c)) {
                real_alias.insert(c);
                for (&k, _) in sites.iter() {
                    let uses_c = match k {
                        Site::Node(n) => {
                            let node = &self.g.nodes[n.idx()];
                            node.kids.iter().any(|e| e.node() == c)
                                || [node.fs, node.cfs].into_iter().flatten().any(|f| self.g.states[f.0 as usize].slots.iter().any(|e| e.node() == c))
                        }
                        Site::Term(b) => {
                            let t = &self.g.blocks[b.idx()].term;
                            t.uses().iter().any(|e| e.node() == c) || t.fs().is_some_and(|f| self.g.states[f.0 as usize].slots.iter().any(|e| e.node() == c))
                        }
                    };
                    if uses_c && k != Site::Node(c) && assign.get(&k) != Some(&r) {
                        return false;
                    }
                }
            }
        }
        let virt: HashSet<NodeId> = objs.iter().copied().filter(|n| !real_alias.contains(n)).collect();

        let gain = roots.is_empty()
            || roots.iter().any(|r| sites[r].block != home)
            || sites.iter().any(|(k, s)| !assign.contains_key(k) && matches!(s.op, Some(Promoted::Read(_) | Promoted::Check | Promoted::Length)));
        if !gain {
            return false;
        }

        for (k, s) in &sites {
            if assign.contains_key(k) {
                continue;
            }
            if let Some(Promoted::Def(slot, v)) = s.op {
                pr.defs.entry(s.block).or_default().push((s.pos, slot, v));
            }
        }

        let slots_at = |g: &mut Graph, pr: &mut Promotion, b: BlockId, p: usize| -> Vec<Edge> {
            let n = match alloc {
                Alloc::Closure(_) => 0,
                _ => pr.count_at(b, p),
            };
            (0..n).map(|s| Edge::of(read(g, pr, b, p, s).node())).collect()
        };

        let mut materialized: HashMap<Site, NodeId> = HashMap::default();
        let mut root_list: Vec<Site> = roots.clone();
        root_list.sort_by_key(|r| match r {
            Site::Node(n) => (0, n.0),
            Site::Term(b) => (1, b.0),
        });
        let apc = self.g.nodes[a.idx()].pc;
        for &r in &root_list {
            let (b, p) = (sites[&r].block, sites[&r].pos);
            let kids = slots_at(self.g, &mut pr, b, p);
            let kind = match alloc {
                Alloc::Object(cap) => Kind::MaterializeObject { shape: pr.shape_at(b, p), cap },
                Alloc::Array => Kind::MaterializeArray,
                Alloc::Closure(i) => Kind::Closure(i),
            };
            let pc = match r {
                Site::Node(n) => self.g.nodes[n.idx()].pc,
                Site::Term(_) => apc,
            };
            let m = self.g.make_node(b, kind, kids, pc);
            materialized.insert(r, m);
        }

        let mut map: Vec<NodeId> = (0..self.g.nodes.len()).map(|i| NodeId(i as u32)).collect();
        let mut kill: HashSet<NodeId> = HashSet::default();
        let mut phantoms: Vec<(Site, Vec<Edge>, u64)> = Vec::new();
        let mut virtual_sites: Vec<(Site, SiteInfo)> = sites.iter().filter(|(k, _)| !assign.contains_key(k)).map(|(k, s)| (*k, s.clone())).collect();
        virtual_sites.sort_by_key(|(_, s)| (s.block, s.pos));
        let mut convert_num: Vec<(NodeId, Edge)> = Vec::new();
        let mut lengths: Vec<(NodeId, usize)> = Vec::new();
        for (k, s) in &virtual_sites {
            let mut keep = true;
            if let (Site::Node(n), Some(op)) = (*k, s.op) {
                match op {
                    Promoted::Def(..) | Promoted::Check => {
                        kill.insert(n);
                        keep = false;
                    }
                    Promoted::Read(slot) => {
                        let v = read(self.g, &mut pr, s.block, s.pos, slot);
                        let num = matches!(self.g.nodes[n.idx()].kind, Kind::GetByOffset { num: true, .. });
                        let vt = self.g.ty(v.node());
                        if num && !(vt.within(SpecType::NUMBER) && !vt.is_none()) {
                            convert_num.push((n, Edge::of(v.node())));
                        } else {
                            map[n.idx()] = v.node();
                            kill.insert(n);
                            keep = false;
                        }
                    }
                    Promoted::Length => {
                        lengths.push((n, pr.count_at(s.block, s.pos)));
                        keep = false;
                    }
                }
            }
            if keep && s.states {
                let kids = slots_at(self.g, &mut pr, s.block, s.pos);
                let shape = pr.shape_at(s.block, s.pos);
                phantoms.push((*k, kids, shape));
            }
        }

        for (&r, &m) in &materialized {
            match r {
                Site::Node(n) => {
                    let b = self.g.nodes[n.idx()].block;
                    let i = self.g.blocks[b.idx()].insts.iter().position(|&x| x == n).unwrap();
                    self.g.blocks[b.idx()].insts.insert(i, m);
                }
                Site::Term(b) => self.g.blocks[b.idx()].insts.push(m),
            }
        }

        for (&k, &r) in &assign {
            let m = materialized[&r];
            let swap = |e: &mut Edge| {
                if virt.contains(&e.node()) {
                    *e = e.with_node(m);
                }
            };
            match k {
                Site::Node(n) => {
                    for e in self.g.nodes[n.idx()].kids.iter_mut() {
                        swap(e);
                    }
                }
                Site::Term(b) => {
                    for e in self.g.blocks[b.idx()].term.edges_mut() {
                        swap(e);
                    }
                }
            }
            for f in self.site_states(k) {
                if !self.state_has(f, &virt) {
                    continue;
                }
                let mut st = self.g.states[f.0 as usize].clone();
                for e in st.slots.iter_mut() {
                    if virt.contains(&e.node()) {
                        *e = e.with_node(m);
                    }
                }
                let nf = self.g.add_state(st.pc, st.nlocals as usize, st.slots);
                self.retarget(k, f, nf);
            }
        }

        for (n, v) in convert_num {
            let node = &mut self.g.nodes[n.idx()];
            node.kind = Kind::CheckNum;
            node.kids = vec![v];
            node.ty = SpecType::NUMBER;
        }
        for (n, c) in lengths {
            let bits = (c as f64).to_bits();
            let node = &mut self.g.nodes[n.idx()];
            node.kind = Kind::Const(bits);
            node.kids.clear();
            node.fs = None;
            node.cfs = None;
            node.fail.clear();
            node.ty = SpecType::of_bits(bits);
        }

        for (k, kids, shape) in phantoms {
            let (b, pc) = match k {
                Site::Node(n) => (self.g.nodes[n.idx()].block, self.g.nodes[n.idx()].pc),
                Site::Term(b) => (b, apc),
            };
            let kind = match alloc {
                Alloc::Object(cap) => Kind::PhantomObject { shape, cap },
                Alloc::Array => Kind::PhantomArray,
                Alloc::Closure(i) => Kind::PhantomClosure(i),
            };
            let ph = self.g.make_node(b, kind, kids, pc);
            for f in self.site_states(k) {
                if !self.state_has(f, &virt) {
                    continue;
                }
                let mut st = self.g.states[f.0 as usize].clone();
                for e in st.slots.iter_mut() {
                    if virt.contains(&e.node()) {
                        *e = Edge::of(ph);
                    }
                }
                let nf = self.g.add_state(st.pc, st.nlocals as usize, st.slots);
                self.retarget(k, f, nf);
            }
        }

        kill.insert(a);
        for &c in &virt {
            kill.insert(c);
        }
        for &n in &kill {
            self.g.nodes[n.idx()].dead = true;
        }
        for &b in &live {
            self.g.blocks[b.idx()].insts.retain(|n| !kill.contains(n));
            self.g.blocks[b.idx()].fail.retain(|n| !kill.contains(n));
        }
        for node in self.g.nodes.iter_mut() {
            if !node.fail.is_empty() {
                node.fail.retain(|n| !kill.contains(n));
            }
        }
        let stale: Vec<BlockId> = self
            .g
            .entry_states
            .iter()
            .filter(|(_, f)| self.g.states[f.0 as usize].slots.iter().any(|e| kill.contains(&e.node())))
            .map(|(b, _)| *b)
            .collect();
        for b in stale {
            self.g.entry_states.remove(&b);
        }
        while map.len() < self.g.nodes.len() {
            map.push(NodeId(map.len() as u32));
        }
        self.g.replace_uses(&map);
        true
    }

    fn retarget(&mut self, k: Site, from: FsId, to: FsId) {
        match k {
            Site::Node(n) => {
                let node = &mut self.g.nodes[n.idx()];
                if node.fs == Some(from) {
                    node.fs = Some(to);
                }
                if node.cfs == Some(from) {
                    node.cfs = Some(to);
                }
            }
            Site::Term(b) => match &mut self.g.blocks[b.idx()].term {
                Term::Exit(f) if *f == from => *f = to,
                Term::Throw { cfs: Some(f), .. } if *f == from => *f = to,
                _ => {}
            },
        }
    }
}

pub fn run(g: &mut Graph, fb: &crate::Feedback) -> bool {
    g.compute_preds();
    let (_, idom) = g.idom();
    let has_generic = g.nodes.iter().any(|n| !n.dead && matches!(n.kind, Kind::Generic { .. }));
    let mut phase = ObjectAllocationSinkingPhase { g, fb, idom, has_generic };
    let mut changed = false;
    for a in phase.candidates() {
        if !phase.g.nodes[a.idx()].dead && phase.sink(a) {
            changed = true;
        }
    }
    changed
}
