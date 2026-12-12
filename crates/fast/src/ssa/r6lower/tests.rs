use super::lower_into;
use crate::ssa::ir::*;
use crate::ssa::lower::Layout;
use overture_r6::Procedure;

fn layout(nlocals: usize) -> Layout {
    Layout { mem_of: (0..nlocals).map(Some).collect(), nmem: nlocals, xfer_of: vec![None; nlocals], nxfer: 0, max_depth: 2, remap: None }
}

fn konst(g: &mut Graph, b: BlockId, x: f64) -> NodeId {
    g.add_node(b, Kind::Const(x.to_bits()), vec![], 0)
}

fn with_state(g: &mut Graph, n: NodeId, fs: FsId) {
    g.nodes[n.idx()].fs = Some(fs);
}

fn lower_and_validate(g: &mut Graph, nlocals: usize) {
    g.compute_preds();
    let lay = layout(nlocals);
    let mut proc = Procedure::new();
    lower_into(&mut proc, g, &lay, 0, None, 0).unwrap_or_else(|e| panic!("lowering failed: {}", e.0));
    proc.reset_reachability();
    overture_r6::validate::validate_result(&proc).unwrap_or_else(|e| panic!("b3 validation failed: {e}"));
}

#[test]
fn int_add_with_overflow_check() {
    let mut g = Graph::new();
    let e = g.entry;
    let a = g.add_node(e, Kind::Arg(0), vec![], 0);
    let fs = g.add_state(0, 1, vec![Edge::of(a)]);
    let ci = g.add_node(e, Kind::CheckInt, vec![Edge::of(a)], 0);
    with_state(&mut g, ci, fs);
    let one = konst(&mut g, e, 1.0);
    let add = g.add_node(e, Kind::NumBinop(0), vec![Edge::of(ci), Edge::of(one)], 1);
    with_state(&mut g, add, fs);
    g.nodes[add.idx()].ty = SpecType::INTEGRAL;
    let mul = g.add_node(e, Kind::NumBinop(2), vec![Edge::of(add), Edge::of(ci)], 2);
    with_state(&mut g, mul, fs);
    g.nodes[mul.idx()].ty = SpecType::INTEGRAL;
    g.blocks[e.idx()].term = Term::Return(Edge::of(mul));
    lower_and_validate(&mut g, 1);
}

#[test]
fn counted_loop_with_int_phi() {
    let mut g = Graph::new();
    let e = g.entry;
    let header = g.add_block(Some(1));
    let body = g.add_block(Some(2));
    let done = g.add_block(Some(3));
    g.blocks[header.idx()].loop_head = true;
    let a = g.add_node(e, Kind::Arg(0), vec![], 0);
    let fs0 = g.add_state(0, 1, vec![Edge::of(a)]);
    let ci = g.add_node(e, Kind::CheckInt, vec![Edge::of(a)], 0);
    with_state(&mut g, ci, fs0);
    let zero = konst(&mut g, e, 0.0);
    g.blocks[e.idx()].term = Term::Jump(Target { block: header, args: vec![Edge::of(zero)] });
    let i = g.add_param(header);
    g.nodes[i.idx()].ty = SpecType::INTEGRAL;
    let lt = g.add_node(header, Kind::NumCmp(4), vec![Edge::of(i), Edge::of(ci)], 1);
    g.blocks[header.idx()].term = Term::Branch { cond: Edge::of(lt), t: Target { block: body, args: vec![] }, f: Target { block: done, args: vec![] } };
    let fs1 = g.add_state(2, 1, vec![Edge::of(i)]);
    g.add_node(body, Kind::Tick, vec![], 2);
    let one = konst(&mut g, body, 1.0);
    let inc = g.add_node(body, Kind::NumBinop(0), vec![Edge::of(i), Edge::of(one)], 2);
    with_state(&mut g, inc, fs1);
    g.nodes[inc.idx()].ty = SpecType::INTEGRAL;
    g.blocks[body.idx()].term = Term::Jump(Target { block: header, args: vec![Edge::of(inc)] });
    g.blocks[done.idx()].term = Term::Return(Edge::of(i));
    lower_and_validate(&mut g, 1);
}

#[test]
fn doubles_booleans_and_exits() {
    let mut g = Graph::new();
    let e = g.entry;
    let yes = g.add_block(Some(4));
    let no = g.add_block(Some(5));
    let a = g.add_node(e, Kind::Arg(0), vec![], 0);
    let b = g.add_node(e, Kind::Arg(1), vec![], 0);
    let fs = g.add_state(0, 2, vec![Edge::of(a), Edge::of(b)]);
    let na = g.add_node(e, Kind::CheckNum, vec![Edge::of(a)], 0);
    with_state(&mut g, na, fs);
    let nb = g.add_node(e, Kind::CheckNum, vec![Edge::of(b)], 0);
    with_state(&mut g, nb, fs);
    let q = g.add_node(e, Kind::NumBinop(3), vec![Edge::of(na), Edge::of(nb)], 1);
    let m = g.add_node(e, Kind::NumBinop(4), vec![Edge::of(q), Edge::of(nb)], 1);
    let x = g.add_node(e, Kind::NumBinop(8), vec![Edge::of(m), Edge::of(na)], 1);
    let t = g.add_node(e, Kind::Truthy, vec![Edge::of(x)], 2);
    let nt = g.add_node(e, Kind::Not, vec![Edge::of(t)], 2);
    let un = g.add_node(e, Kind::IsNullish, vec![Edge::of(a)], 2);
    let fp = g.add_node(e, Kind::ForcePoint, vec![], 2);
    with_state(&mut g, fp, fs);
    let ne = g.add_node(e, Kind::CheckNotEmpty, vec![Edge::of(b)], 2);
    with_state(&mut g, ne, fs);
    g.blocks[e.idx()].term = Term::Branch { cond: Edge::of(nt), t: Target { block: yes, args: vec![] }, f: Target { block: no, args: vec![] } };
    let fs2 = g.add_state(4, 2, vec![Edge::of(q), Edge::of(un)]);
    g.blocks[yes.idx()].term = Term::Exit(fs2);
    g.blocks[no.idx()].term = Term::Return(Edge::of(x));
    lower_and_validate(&mut g, 2);
}

#[test]
fn generic_compare_and_phantom_exit() {
    let mut g = Graph::new();
    let e = g.entry;
    let a = g.add_node(e, Kind::Arg(0), vec![], 0);
    let b = g.add_node(e, Kind::Arg(1), vec![], 0);
    let ph = g.make_node(e, Kind::PhantomObject { shape: 1, cap: 2 }, vec![Edge::of(a), Edge::of(b)], 0);
    let fs = g.add_state(0, 2, vec![Edge::of(ph), Edge::of(b)]);
    let c = g.add_node(e, Kind::Cmp(4), vec![Edge::of(a), Edge::of(b)], 1);
    g.nodes[c.idx()].cfs = Some(fs);
    let ca = g.add_node(e, Kind::CheckNum, vec![Edge::of(a)], 1);
    with_state(&mut g, ca, fs);
    let s = g.add_node(e, Kind::Binop(0), vec![Edge::of(ca), Edge::of(b)], 1);
    g.blocks[e.idx()].term = Term::Return(Edge::of(s));
    let _ = c;
    lower_and_validate(&mut g, 2);
}

#[test]
fn length_reads_are_supported() {
    let mut g = Graph::new();
    let e = g.entry;
    let a = g.add_node(e, Kind::Arg(0), vec![], 0);
    let l = g.add_node(e, Kind::GetLength, vec![Edge::of(a)], 0);
    g.blocks[e.idx()].term = Term::Return(Edge::of(l));
    g.compute_preds();
    assert!(super::lower::can_compile(&g).is_ok());
}
