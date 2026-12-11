use crate::ssa::ir::*;

const NUM_OR_BIG: SpecType = SpecType(SpecType::NUMBER.0 | SpecType::BIGINT.0);

fn transfer(g: &Graph, n: NodeId) -> SpecType {
    let node = g.node(n);
    let k = |i: usize| g.ty(node.kids[i].node());
    match &node.kind {
        Kind::Param => g.ty(n),
        Kind::Binop(c) => {
            let (a, b) = (k(0), k(1));
            if a.is_none() || b.is_none() {
                SpecType::NONE
            } else if a.within(SpecType::NUMBER) && b.within(SpecType::NUMBER) {
                if *c >= 6 {
                    SpecType::INT32
                } else {
                    SpecType::NUMBER
                }
            } else if *c == 0 {
                if a.within(SpecType::STRING) || b.within(SpecType::STRING) {
                    SpecType::STRING
                } else {
                    SpecType::TOP
                }
            } else {
                NUM_OR_BIG
            }
        }
        Kind::Unop(c) => {
            let a = k(0);
            match c {
                4 => SpecType::STRING,
                2 => SpecType::BOOL,
                1 => SpecType::NUMBER,
                _ if a.is_none() => SpecType::NONE,
                3 if a.within(SpecType::NUMBER) => SpecType::INT32,
                _ if a.within(SpecType::NUMBER) => SpecType::NUMBER,
                _ => NUM_OR_BIG,
            }
        }
        Kind::NumBinop(c) if *c >= 6 => SpecType::INT32,
        Kind::NumBinop(c) if *c <= 2 && node.fs.is_some() => {
            let (a, b) = (k(0), k(1));
            if a.is_none() || b.is_none() {
                SpecType::NONE
            } else if a.within(SpecType::INTEGRAL) && b.within(SpecType::INTEGRAL) {
                SpecType::INTEGRAL
            } else {
                SpecType::NUMBER
            }
        }
        Kind::SetProp { .. } => k(1),
        Kind::SetElem => k(2),
        Kind::CheckInt => {
            let a = k(0);
            if a.is_none() {
                SpecType::NONE
            } else if a.overlaps(SpecType::INTEGRAL) {
                a.inter(SpecType::INTEGRAL)
            } else {
                SpecType::INTEGRAL
            }
        }
        Kind::CheckNum => {
            let a = k(0);
            if a.is_none() {
                SpecType::NONE
            } else {
                a.inter(SpecType::NUMBER).union(if a.overlaps(SpecType::NUMBER) {
                    SpecType::NONE
                } else {
                    SpecType::NUMBER
                })
            }
        }
        kind => kind.result_type(),
    }
}

fn incoming(g: &Graph) -> overture_air::fx::HashMap<NodeId, Vec<NodeId>> {
    let mut m: overture_air::fx::HashMap<NodeId, Vec<NodeId>> = overture_air::fx::HashMap::default();
    for b in g.live_blocks() {
        for t in g.blocks[b.idx()].term.targets() {
            let ps = &g.blocks[t.block.idx()].params;
            for (k, a) in t.args.iter().enumerate() {
                if let Some(&p) = ps.get(k) {
                    m.entry(p).or_default().push(a.node());
                }
            }
        }
    }
    m
}

fn unbounded(g: &Graph, inc: &overture_air::fx::HashMap<NodeId, Vec<NodeId>>, n: NodeId) -> bool {
    let node = g.node(n);
    let Kind::NumBinop(c) = node.kind else { return false };
    for (i, e) in node.kids.iter().enumerate() {
        let p = e.node();
        if inc.get(&p).is_some_and(|v| v.contains(&n)) {
            let other = node.kids[1 - i].node();
            if c == 2 || g.konst(other).is_none() {
                return true;
            }
        }
    }
    false
}

fn wants_int(g: &Graph, inc: &overture_air::fx::HashMap<NodeId, Vec<NodeId>>) -> Vec<bool> {
    let mut want = vec![false; g.nodes.len()];
    let mut work = Vec::new();
    for b in g.live_blocks() {
        for &n in &g.blocks[b.idx()].insts {
            let node = &g.nodes[n.idx()];
            match &node.kind {
                Kind::LoadElem | Kind::LoadElemObj | Kind::GetElem | Kind::SetElem | Kind::CharCodeAt => {
                    work.push(node.kids[1].node());
                }
                Kind::Binop(c) | Kind::NumBinop(c) if *c >= 4 && *c != 5 => {
                    for e in &node.kids {
                        work.push(e.node());
                    }
                }
                _ => {}
            }
        }
    }
    while let Some(n) = work.pop() {
        if want[n.idx()] {
            continue;
        }
        want[n.idx()] = true;
        match &g.nodes[n.idx()].kind {
            Kind::Param => {
                if let Some(v) = inc.get(&n) {
                    work.extend(v.iter().copied());
                }
            }
            Kind::NumBinop(0..=2) | Kind::CheckNum | Kind::CheckInt => {
                for e in &g.nodes[n.idx()].kids {
                    work.push(e.node());
                }
            }
            _ => {}
        }
    }
    want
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

fn integral(g: &Graph, n: NodeId) -> bool {
    let t = g.ty(n);
    !t.is_none() && t.within(SpecType::INTEGRAL)
}

pub fn bounded_steps(g: &Graph) -> overture_air::fx::HashSet<NodeId> {
    let mut out = overture_air::fx::HashSet::default();
    let (_, idom) = g.idom();
    let mut facts: Vec<(BlockId, NodeId, u8)> = Vec::new();
    for h in g.live_blocks() {
        let Term::Branch { cond, t, .. } = &g.blocks[h.idx()].term else { continue };
        if g.blocks[t.block.idx()].preds.len() != 1 {
            continue;
        }
        let mut c = cond.node();
        if g.kind(c) == &Kind::Truthy {
            c = g.node(c).kids[0].node();
        }
        let Kind::NumCmp(op) = g.kind(c) else { continue };
        let (a, b) = (g.node(c).kids[0].node(), g.node(c).kids[1].node());
        match op {
            4 if integral(g, b) => facts.push((t.block, a, 0)),
            6 if integral(g, b) => facts.push((t.block, a, 1)),
            _ => {}
        }
    }
    if facts.is_empty() {
        return out;
    }
    for b in g.live_blocks() {
        for &n in &g.blocks[b.idx()].insts {
            let node = g.node(n);
            let Kind::NumBinop(c @ 0..=1) = node.kind else { continue };
            if node.fs.is_none() {
                continue;
            }
            let (x, y) = (node.kids[0].node(), node.kids[1].node());
            let one = g.konst(y) == Some(1.0f64.to_bits());
            if !one {
                continue;
            }
            if facts.iter().any(|&(tb, a, dir)| a == x && dir == c && dominates(&idom, tb, b)) {
                out.insert(n);
            }
        }
    }
    out
}

pub fn strip_int_states(g: &mut Graph) {
    let inc = incoming(g);
    let want = wants_int(g, &inc);
    for i in 0..g.nodes.len() {
        let n = &g.nodes[i];
        if n.dead || n.fs.is_none() {
            continue;
        }
        let int_kind = matches!(n.kind, Kind::NumBinop(0..=2));
        let leftover = matches!(n.kind, Kind::Binop(_) | Kind::Unop(_) | Kind::NumBinop(_));
        if leftover && !(int_kind && want[i] && !n.ty.is_none() && n.ty.within(SpecType::INTEGRAL) && !unbounded(g, &inc, NodeId(i as u32))) {
            g.nodes[i].fs = None;
        }
    }
}

pub fn relax_int_checks(g: &mut Graph) -> bool {
    let mut gain = vec![false; g.nodes.len()];
    for b in g.live_blocks() {
        for &n in &g.blocks[b.idx()].insts {
            let node = &g.nodes[n.idx()];
            match &node.kind {
                Kind::LoadElem | Kind::LoadElemObj | Kind::GetElem | Kind::SetElem | Kind::CharCodeAt => {
                    gain[node.kids[1].node().idx()] = true;
                }
                Kind::NumBinop(0..=2) if node.fs.is_some() => {
                    for e in &node.kids {
                        gain[e.node().idx()] = true;
                    }
                }
                Kind::NumBinop(c) if *c >= 4 && *c != 5 => {
                    for e in &node.kids {
                        gain[e.node().idx()] = true;
                    }
                }
                Kind::NumCmp(_) => {
                    let (x, y) = (node.kids[0].node(), node.kids[1].node());
                    if integral(g, y) {
                        gain[x.idx()] = true;
                    }
                    if integral(g, x) {
                        gain[y.idx()] = true;
                    }
                }
                _ => {}
            }
        }
        for t in g.blocks[b.idx()].term.targets() {
            let ps = &g.blocks[t.block.idx()].params;
            for (k, a) in t.args.iter().enumerate() {
                if ps.get(k).is_some_and(|p| integral(g, *p)) {
                    gain[a.node().idx()] = true;
                }
            }
        }
    }
    let mut any = false;
    for i in 0..g.nodes.len() {
        if g.nodes[i].dead || g.nodes[i].kind != Kind::CheckInt {
            continue;
        }
        let gain = gain[i];
        if !gain {
            g.nodes[i].kind = Kind::CheckNum;
            any = true;
        }
    }
    any
}

pub fn infer(g: &mut Graph) {
    g.compute_preds();
    let order = g.rpo();
    for b in &order {
        for &p in &g.blocks[b.idx()].params.clone() {
            g.nodes[p.idx()].ty = SpecType::NONE;
        }
        for &n in &g.blocks[b.idx()].insts.clone() {
            g.nodes[n.idx()].ty = SpecType::NONE;
        }
    }
    let mut changed = true;
    let mut rounds = 0;
    while changed && rounds < 50 {
        changed = false;
        rounds += 1;
        for &b in &order {
            let params = g.blocks[b.idx()].params.clone();
            for (i, &p) in params.iter().enumerate() {
                let mut t = SpecType::NONE;
                for &pb in &g.blocks[b.idx()].preds {
                    for tg in g.blocks[pb.idx()].term.targets() {
                        if tg.block == b {
                            t = t.union(g.ty(tg.args[i].node()));
                        }
                    }
                }
                if t != g.ty(p) {
                    g.nodes[p.idx()].ty = t.union(g.ty(p));
                    changed = true;
                }
            }
            for &n in &g.blocks[b.idx()].insts.clone() {
                let t = transfer(g, n).union(g.ty(n));
                if t != g.ty(n) {
                    g.nodes[n.idx()].ty = t;
                    changed = true;
                }
            }
        }
    }
    if changed {
        for n in g.nodes.iter_mut() {
            if n.kind.repr() == Repr::Boxed && !matches!(n.kind, Kind::Const(_)) {
                n.ty = SpecType::TOP;
            }
        }
    }
}

pub fn specialize(g: &mut Graph) {
    for i in 0..g.nodes.len() {
        let node = &g.nodes[i];
        if node.dead || node.kind != Kind::GetElem || node.fs.is_none() {
            continue;
        }
        if g.ty(node.kids[1].node()).within(SpecType::NUMBER) && !g.ty(node.kids[1].node()).is_none() {
            g.nodes[i].kind = Kind::LoadElem;
            g.nodes[i].cfs = None;
        }
    }
    for i in 0..g.nodes.len() {
        let node = &g.nodes[i];
        if node.dead || !matches!(node.kind, Kind::CheckShape { .. }) {
            continue;
        }
        let k = node.kids[0].node();
        if g.nodes[k.idx()].kind == Kind::LoadElem && g.nodes[k.idx()].block == node.block {
            g.nodes[k.idx()].kind = Kind::LoadElemObj;
            g.nodes[k.idx()].ty = SpecType::OBJECT;
        }
    }
    let one = {
        let bits = 1.0f64.to_bits();
        let found = g.blocks[g.entry.idx()].insts.iter().copied().find(|n| g.konst(*n) == Some(bits));
        match found {
            Some(n) => n,
            None => {
                let e = g.entry;
                let n = g.make_node(e, Kind::Const(bits), vec![], 0);
                g.blocks[e.idx()].insts.insert(0, n);
                n
            }
        }
    };
    for b in g.live_blocks() {
        for n in g.blocks[b.idx()].insts.clone() {
            let node = g.node(n);
            let num =
                |i: usize| g.ty(node.kids[i].node()).within(SpecType::NUMBER) && !g.ty(node.kids[i].node()).is_none();
            let new = match &node.kind {
                Kind::Binop(c) if num(0) && num(1) => Some((Kind::NumBinop(*c), node.kids.clone())),
                Kind::Cmp(c) if num(0) && num(1) => Some((Kind::NumCmp(*c), node.kids.clone())),
                Kind::Unop(5) if num(0) => Some((Kind::NumBinop(0), vec![node.kids[0], Edge::of(one)])),
                Kind::Unop(6) if num(0) => Some((Kind::NumBinop(1), vec![node.kids[0], Edge::of(one)])),
                Kind::Unop(7) | Kind::Unop(1) if num(0) => Some((Kind::Unop(255), node.kids.clone())),
                Kind::CheckNum if num(0) => Some((Kind::Unop(255), node.kids.clone())),
                Kind::CheckInt if g.ty(node.kids[0].node()).within(SpecType::INTEGRAL) && !g.ty(node.kids[0].node()).is_none() => {
                    Some((Kind::Unop(255), node.kids.clone()))
                }
                _ => None,
            };
            if let Some((k, kids)) = new {
                let node = &mut g.nodes[n.idx()];
                let keep = matches!(k, Kind::NumBinop(0..=2));
                node.kind = k;
                node.kids = kids;
                node.cfs = None;
                if !keep {
                    node.fs = None;
                }
            }
        }
    }
    let mut map: Vec<NodeId> = (0..g.nodes.len()).map(|i| NodeId(i as u32)).collect();
    let mut any = false;
    for b in g.live_blocks() {
        let mut keep = Vec::new();
        for n in g.blocks[b.idx()].insts.clone() {
            if matches!(g.kind(n), Kind::Unop(255)) {
                map[n.idx()] = g.node(n).kids[0].node();
                g.nodes[n.idx()].dead = true;
                any = true;
            } else {
                keep.push(n);
            }
        }
        g.blocks[b.idx()].insts = keep;
    }
    if any {
        g.replace_uses(&map);
    }
}
