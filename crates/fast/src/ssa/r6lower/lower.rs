// Ported from JavaScriptCore ftl/FTLLowerDFGToB3.cpp, ftl/FTLLoweredNodeValue.h and ftl/FTLCommonValues.cpp, BSD-2-Clause, Copyright Apple Inc.
use super::abstract_heap::TypedPointer;
use super::exit::{ExitTimeObjectMaterialization, FtlExitValue, MaterializationKind, OsrExitDescriptor, MAX_MATERIALIZATIONS, MAX_MATERIALIZATION_FIELDS};
use super::output::{rarely, unsure, usually, Output};
use crate::r6emit::osr_exit::{DataFormat, ExitArgument, ExitDest};
use crate::ssa::exit_profile::ExitKind;
use crate::ssa::ir::*;
use crate::ssa::lower::Layout;
use overture_r6::{BlockId as B3Block, Origin, Reg, Type, ValueId, VariableId};
use overture_engine::value::{CANON_NAN, EMPTY_BITS, INT_BASE, NULL_BITS, NUM_LIMIT, TAG_SHIFT, T_BOOL, UNDEFINED_BITS};
use overture_air::fx::{HashMap, HashSet};
use std::sync::Arc;

#[path = "heap_ops.rs"]
mod heap_ops;
#[path = "call_ops.rs"]
mod call_ops;
#[path = "poly_ops.rs"]
mod poly_ops;

pub const INT52_SHIFT_AMOUNT: i32 = 10;

#[derive(Debug, Clone)]
pub struct Unsupported(pub String);

pub type LowerResult<T> = Result<T, Unsupported>;

#[derive(Clone, Copy, Debug)]
struct LoweredNodeValue {
    value: ValueId,
    block: BlockId,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PhiRep {
    Js,
    StrictInt52,
    Double,
}

pub fn supports(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Const(_)
            | Kind::Param
            | Kind::Arg(_)
            | Kind::OsrLoad(_)
            | Kind::ExcValue
            | Kind::Special(_)
            | Kind::LoadThis
            | Kind::Str(_)
            | Kind::Closure(_)
            | Kind::NewObject(_)
            | Kind::NewArray
            | Kind::MaterializeObject { .. }
            | Kind::MaterializeArray
            | Kind::PhantomObject { .. }
            | Kind::PhantomArray
            | Kind::PhantomClosure(_)
            | Kind::Binop(_)
            | Kind::NumBinop(_)
            | Kind::Cmp(_)
            | Kind::NumCmp(_)
            | Kind::Unop(_)
            | Kind::Not
            | Kind::Truthy
            | Kind::IsNullish
            | Kind::IsUndef
            | Kind::TypeofIs(..)
            | Kind::CheckNum
            | Kind::CheckInt
            | Kind::CheckNotEmpty
            | Kind::CheckCallee(_)
            | Kind::ForcePoint
            | Kind::Reprofile
            | Kind::Tick
            | Kind::GuardCode(..)
            | Kind::GuardProp(_)
            | Kind::CheckGuard(..)
            | Kind::GetGlobal { .. }
            | Kind::SetGlobal(_)
            | Kind::LoadGlobal { .. }
            | Kind::GetProp { .. }
            | Kind::SetProp { .. }
            | Kind::InitProp { .. }
            | Kind::HasProp { .. }
            | Kind::InOp { .. }
            | Kind::InstOf
            | Kind::CheckShape { .. }
            | Kind::GetByOffset { .. }
            | Kind::PutByOffset { .. }
            | Kind::GetOuter(..)
            | Kind::SetOuter(..)
            | Kind::EnvCell(_)
            | Kind::EnvSlot(..)
            | Kind::GetEnvVar(..)
            | Kind::SetEnvVar(..)
    ) || call_ops::supports(kind)
}

pub fn can_compile(g: &Graph) -> LowerResult<()> {
    for b in g.live_blocks() {
        for &n in &g.block(b).insts {
            let node = g.node(n);
            if !node.dead && !supports(&node.kind) {
                return Err(Unsupported(format!("unsupported node kind {}", node.kind.name())));
            }
        }
    }
    Ok(())
}

pub struct LowerDfgToB3<'a, 'g> {
    pub out: Output<'a>,
    graph: &'g Graph,
    lay: &'g Layout,
    landing: usize,
    ctx_code: Option<usize>,
    pub ocb: usize,
    pub exit_sites: Vec<(u32, ExitKind)>,
    exit_index: HashMap<NodeId, u32>,
    block_map: Vec<Option<B3Block>>,
    phis: HashMap<NodeId, (ValueId, PhiRep)>,
    js_value_values: HashMap<NodeId, LoweredNodeValue>,
    strict_int52_values: HashMap<NodeId, LoweredNodeValue>,
    int52_values: HashMap<NodeId, LoweredNodeValue>,
    double_values: HashMap<NodeId, LoweredNodeValue>,
    boolean_values: HashMap<NodeId, LoweredNodeValue>,
    idom: Vec<Option<BlockId>>,
    high_block: BlockId,
    node: NodeId,
    vm: ValueId,
    ctx: ValueId,
    ctx0: ValueId,
    args: ValueId,
    argc: ValueId,
    out_ptr: ValueId,
    osr_frame: Option<ValueId>,
    osr_xfer: Option<ValueId>,
    win: ValueId,
    exc: ValueId,
    tmp: ValueId,
    undef_slot: ValueId,
    exit_frame: ValueId,
    budget: Option<VariableId>,
    bounded: HashSet<NodeId>,
    neg_zero_ok: HashSet<NodeId>,
    force: u64,
    calls: call_ops::CallState,
}

fn decode_number(bits: u64) -> Option<f64> {
    if bits >= NUM_LIMIT {
        return None;
    }
    if bits.wrapping_sub(INT_BASE) < (1u64 << 32) {
        Some(bits as u32 as i32 as f64)
    } else {
        Some(f64::from_bits(bits))
    }
}

fn integral_constant(bits: u64) -> Option<i64> {
    let x = decode_number(bits)?;
    if x.fract() == 0.0 && x.abs() < (1u64 << 53) as f64 && !(x == 0.0 && x.is_sign_negative()) {
        Some(x as i64)
    } else {
        None
    }
}

pub fn helper_address(name: &str) -> LowerResult<usize> {
    crate::r6emit::backend::jit_symbols().get(name).copied().ok_or_else(|| Unsupported(format!("no helper {name}")))
}

fn helper_types(name: &str) -> LowerResult<(Vec<Type>, Type)> {
    let (_, params, ret) = crate::HELPERS.iter().find(|h| h.0 == name).ok_or_else(|| Unsupported(format!("no helper signature {name}")))?;
    let mut tys = Vec::new();
    let mut result = if *ret { Type::Int32 } else { Type::Void };
    for c in params.chars() {
        match c {
            'p' => tys.push(Type::Int64),
            'f' => tys.push(Type::Double),
            ':' => result = Type::Double,
            ';' => result = Type::Int64,
            _ => tys.push(Type::Int32),
        }
    }
    Ok((tys, result))
}

impl<'a, 'g> LowerDfgToB3<'a, 'g> {
    pub fn new(out: Output<'a>, graph: &'g Graph, lay: &'g Layout, landing: usize, ctx_code: Option<usize>, ocb: usize) -> Self {
        let placeholder = ValueId(0);
        LowerDfgToB3 {
            out,
            graph,
            lay,
            landing,
            ctx_code,
            ocb,
            exit_sites: Vec::new(),
            exit_index: HashMap::default(),
            block_map: vec![None; graph.blocks.len()],
            phis: HashMap::default(),
            js_value_values: HashMap::default(),
            strict_int52_values: HashMap::default(),
            int52_values: HashMap::default(),
            double_values: HashMap::default(),
            boolean_values: HashMap::default(),
            idom: Vec::new(),
            high_block: graph.entry,
            node: NodeId(0),
            vm: placeholder,
            ctx: placeholder,
            ctx0: placeholder,
            args: placeholder,
            argc: placeholder,
            out_ptr: placeholder,
            osr_frame: None,
            osr_xfer: None,
            win: placeholder,
            exc: placeholder,
            tmp: placeholder,
            undef_slot: placeholder,
            exit_frame: placeholder,
            budget: None,
            bounded: HashSet::default(),
            neg_zero_ok: HashSet::default(),
            force: overture_base::options().ssa_force_exit as u64,
            calls: call_ops::CallState::default(),
        }
    }

    pub fn lower(&mut self) -> LowerResult<()> {
        can_compile(self.graph)?;
        let g = self.graph;
        self.bounded = crate::ssa::passes::types::bounded_steps(g);
        if overture_base::options().ssa_dfg_int_range {
            self.bounded.extend(crate::ssa::dfg::integer_range_optimization::run(g));
        }
        if overture_base::options().ssa_dfg_int_check_combining {
            self.bounded.extend(crate::ssa::dfg::integer_check_combining::run(g));
        }
        if overture_base::options().ssa_dfg_backwards_propagation {
            self.neg_zero_ok = crate::ssa::dfg::backwards_propagation::run(g);
        }
        let (order, idom) = g.idom();
        self.idom = idom;
        let root = self.out.new_block();
        self.out.append_to(root);
        self.lower_prologue();
        self.create_phi_variables(&order);
        self.block_map[g.entry.idx()] = Some(root);
        for (k, &bid) in order.iter().enumerate() {
            if k > 0 {
                let b = self.lowered_block(bid);
                self.out.append_to(b);
                let params = g.block(bid).params.clone();
                for p in params {
                    let (phi, rep) = self.phis[&p];
                    self.out.insert(phi);
                    self.high_block = bid;
                    match rep {
                        PhiRep::Js => self.set_js_value(p, phi),
                        PhiRep::StrictInt52 => self.set_strict_int52(p, phi),
                        PhiRep::Double => self.set_double(p, phi),
                    }
                }
            }
            self.compile_block(bid)?;
        }
        Ok(())
    }

    fn lower_prologue(&mut self) {
        use crate::r6emit::cl::frontend::{arg_locations, ArgLoc};
        use crate::r6emit::cl::ir::types as clt;
        let osr = self.graph.osr.is_some();
        let mut tys = vec![clt::I64, clt::I64, clt::I64, clt::I32, clt::I64];
        if osr {
            tys.push(clt::I64);
            tys.push(clt::I64);
        }
        let locs = arg_locations(&tys);
        let mut params = Vec::with_capacity(tys.len());
        for (i, loc) in locs.into_iter().enumerate() {
            let narrow = tys[i] == clt::I32;
            let v = match loc {
                ArgLoc::Gpr(r) => {
                    let a = self.out.argument_reg(Reg::gpr(r));
                    if narrow {
                        self.out.cast_to_int32(a)
                    } else {
                        a
                    }
                }
                ArgLoc::Fpr(r) => self.out.argument_reg(Reg::fpr(r)),
                ArgLoc::Stack(off) => {
                    let fp = self.out.frame_pointer();
                    let p = self.out.address(self.out.heaps.frame, fp, off);
                    if narrow {
                        self.out.load32(p)
                    } else {
                        self.out.load64(p)
                    }
                }
            };
            params.push(v);
        }
        self.vm = params[0];
        self.ctx = params[1];
        self.ctx0 = params[1];
        self.args = params[2];
        self.argc = params[3];
        self.out_ptr = params[4];
        if osr {
            self.osr_frame = Some(params[5]);
            self.osr_xfer = Some(params[6]);
        }
        let win_n = call_ops::window_words(self.graph);
        let slot = self.out.locked_stack_slot(win_n * 8);
        self.win = self.out.slot_base(slot);
        let slot = self.out.locked_stack_slot(8);
        self.exc = self.out.slot_base(slot);
        let slot = self.out.locked_stack_slot(16);
        self.tmp = self.out.slot_base(slot);
        let slot = self.out.locked_stack_slot(8);
        self.undef_slot = self.out.slot_base(slot);
        let words = self.lay.nmem + self.lay.max_depth + 1 + self.lay.nxfer;
        let slot = self.out.locked_stack_slot(words * 8);
        self.exit_frame = self.out.slot_base(slot);
        if let Some(cp) = self.ctx_code {
            let slot = self.out.locked_stack_slot(40);
            let nc = self.out.slot_base(slot);
            for off in [8, 16, 24, 32] {
                let src = self.out.address(self.out.heaps.frame, self.ctx, off);
                let w = self.out.load64(src);
                let dst = self.out.address(self.out.heaps.stack, nc, off);
                self.out.store64(w, dst);
            }
            let cpv = self.out.const_int_ptr(cp);
            let dst = self.out.address(self.out.heaps.stack, nc, 0);
            self.out.store64(cpv, dst);
            self.ctx = nc;
        }
        let u = self.out.const_int64(UNDEFINED_BITS as i64);
        let dst = self.out.address(self.out.heaps.stack, self.undef_slot, 0);
        self.out.store64(u, dst);
        if self.graph.nodes.iter().any(|n| !n.dead && n.kind == Kind::Tick) {
            let budget = self.out.new_variable(Type::Int32);
            let initial = self.out.const_int32(1024);
            self.out.set(budget, initial);
            self.budget = Some(budget);
        }
        self.lower_call_prologue();
    }

    fn int_phi(&self, p: NodeId) -> bool {
        let t = self.graph.ty(p);
        overture_base::options().ssa_int && !t.is_none() && t.within(SpecType::INTEGRAL)
    }

    fn num_phi(&self, p: NodeId) -> bool {
        let t = self.graph.ty(p);
        !t.is_none() && t.within(SpecType::NUMBER)
    }

    fn create_phi_variables(&mut self, order: &[BlockId]) {
        for &bid in order {
            for &p in &self.graph.block(bid).params {
                let (ty, rep) = if self.int_phi(p) {
                    (Type::Int64, PhiRep::StrictInt52)
                } else if self.num_phi(p) {
                    (Type::Double, PhiRep::Double)
                } else {
                    (Type::Int64, PhiRep::Js)
                };
                let phi = self.out.detached_phi(ty);
                self.phis.insert(p, (phi, rep));
            }
        }
    }

    fn lowered_block(&mut self, b: BlockId) -> B3Block {
        if let Some(x) = self.block_map[b.idx()] {
            return x;
        }
        let x = self.out.new_block();
        self.block_map[b.idx()] = Some(x);
        x
    }

    fn compile_block(&mut self, bid: BlockId) -> LowerResult<()> {
        self.high_block = bid;
        let insts = self.graph.block(bid).insts.clone();
        for n in insts {
            if self.graph.node(n).dead {
                continue;
            }
            self.node = n;
            self.out.set_origin(Origin::new(self.graph.node(n).pc as u64));
            self.compile_node(n)?;
        }
        self.compile_terminal(bid)
    }

    fn compile_node(&mut self, n: NodeId) -> LowerResult<()> {
        let node = self.graph.node(n).clone();
        match &node.kind {
            Kind::Const(bits) => self.compile_js_constant(n, *bits),
            Kind::Param | Kind::ExcValue => {}
            Kind::Arg(i) => self.compile_get_argument(n, *i),
            Kind::OsrLoad(k) => self.compile_extract_osr_entry_local(n, *k as usize),
            Kind::Special(k) => self.compile_special(n, *k)?,
            Kind::LoadThis => self.compile_load_this(n)?,
            Kind::Str(i) => self.compile_new_string(n, *i)?,
            Kind::Closure(i) => self.compile_new_function(n, *i)?,
            Kind::NewObject(cap) => self.compile_new_object(n, *cap)?,
            Kind::NewArray => self.compile_new_array(n)?,
            Kind::MaterializeObject { .. } | Kind::MaterializeArray => self.compile_materialize_new_object(n, &node)?,
            Kind::PhantomObject { .. } | Kind::PhantomArray | Kind::PhantomClosure(_) => {
                return Err(Unsupported(format!("phantom v{} placed in a block", n.0)));
            }
            Kind::NumBinop(c) if *c <= 2 && node.fs.is_some() && self.int_phi(n) => self.compile_arith_int52(n, *c, node.kids[0], node.kids[1])?,
            Kind::NumBinop(c) if (6..=11).contains(c) && self.low_strict_int52(node.kids[0]).is_some() && self.low_strict_int52(node.kids[1]).is_some() => {
                self.compile_bit_op(n, *c, node.kids[0], node.kids[1])
            }
            Kind::NumBinop(c) => self.compile_arith_double(n, *c, node.kids[0], node.kids[1])?,
            Kind::Binop(c) => self.compile_value_binop(n, *c, &node)?,
            Kind::NumCmp(c) => self.compile_compare_number(n, *c, node.kids[0], node.kids[1]),
            Kind::Cmp(c) => self.compile_compare_generic(n, *c, &node)?,
            Kind::Unop(c) => self.compile_value_unop(n, *c, &node)?,
            Kind::Not => self.compile_logical_not(n, node.kids[0])?,
            Kind::Truthy => {
                let v = self.boolify(node.kids[0])?;
                self.set_boolean(n, v);
            }
            Kind::IsNullish => self.compile_is_undefined_or_null(n, node.kids[0]),
            Kind::IsUndef => self.compile_is_undefined(n, node.kids[0]),
            Kind::TypeofIs(idx, class, ne) => self.compile_typeof_is(n, node.kids[0], *idx, *class, *ne)?,
            Kind::CheckInt => self.compile_check_int(n, node.kids[0])?,
            Kind::CheckNum => self.compile_check_number(n, node.kids[0])?,
            Kind::CheckNotEmpty => self.compile_check_not_empty(n, node.kids[0])?,
            Kind::CheckCallee(nobj) => self.compile_check_is_constant(n, node.kids[0], *nobj)?,
            Kind::ForcePoint => self.compile_force_osr_exit(n)?,
            Kind::Reprofile => self.compile_reprofile(n),
            Kind::Tick => self.compile_check_traps(n)?,
            Kind::GuardCode(want, site) => self.compile_check_is_code(n, &node, *want, *site)?,
            Kind::GuardProp(idx) => self.compile_check_has_property(n, &node, *idx)?,
            Kind::CheckGuard(want, site) => self.compile_check_guard(n, &node, *want, *site)?,
            Kind::GetGlobal { idx, site } => self.compile_get_global_var(n, *idx, *site)?,
            Kind::SetGlobal(idx) => self.compile_put_global_var(n, &node, *idx)?,
            Kind::LoadGlobal { site, .. } => self.compile_load_global_var(n, *site)?,
            Kind::GetProp { idx, site } => self.compile_get_by_id(n, &node, *idx, *site)?,
            Kind::SetProp { idx, site } => self.compile_put_by_id(n, &node, *idx, *site)?,
            Kind::InitProp { idx, site } => self.compile_put_by_id_direct(n, &node, *idx, *site)?,
            Kind::HasProp { idx, site } => self.compile_in_by_id(n, &node, *idx, *site)?,
            Kind::InOp { site } => self.compile_in_by_val(n, &node, *site)?,
            Kind::InstOf => self.compile_instance_of(n, &node)?,
            Kind::CheckShape { shape, named } => self.compile_check_structure(n, &node, *shape, *named)?,
            Kind::GetByOffset { idx, holder, hshape, num } => self.compile_get_by_offset(n, &node, *idx, *holder, *hshape, *num)?,
            Kind::PutByOffset { idx, boxed, old_num } => self.compile_put_by_offset(n, &node, *idx, *boxed, *old_num)?,
            Kind::GetOuter(h, s) => self.compile_get_closure_var_by_scope(n, *h, *s)?,
            Kind::SetOuter(h, s) => self.compile_put_closure_var_by_scope(n, &node, *h, *s)?,
            Kind::EnvCell(site) => self.compile_get_scope(n, &node, *site)?,
            Kind::EnvSlot(h, s) => self.compile_get_closure_var_slot(n, &node, *h, *s)?,
            Kind::GetEnvVar(_, _, num) => self.compile_get_closure_var(n, &node, *num)?,
            Kind::SetEnvVar(h, s, old_num) => self.compile_put_closure_var(n, &node, *h, *s, *old_num)?,
            Kind::GetElem => self.compile_get_by_val(n, &node)?,
            Kind::SetElem => self.compile_put_by_val(n, &node)?,
            Kind::ArrayPush => self.compile_array_push(n, &node)?,
            Kind::LoadElem => self.compile_load_elem(n, &node, false)?,
            Kind::LoadElemObj => self.compile_load_elem(n, &node, true)?,
            Kind::GetLength => self.compile_get_array_length(n, &node)?,
            Kind::PushNum => self.compile_push_num(n, &node)?,
            Kind::Call { argc, site } => self.compile_call_or_construct(n, &node, *argc, *site)?,
            Kind::New(argc) => self.compile_construct(n, &node, *argc)?,
            Kind::Generic { pc, pops, pushes } => self.compile_generic(n, &node, *pc, *pops, *pushes)?,
            Kind::Proj(i) => self.compile_proj(n, &node, *i)?,
            Kind::VecLoop(k) => self.compile_vec_loop(n, &node, *k)?,
            Kind::HofGuard(id) => self.compile_hof_guard(n, &node, *id)?,
            Kind::HofElem => self.compile_hof_elem(n, &node)?,
            Kind::ForInStart => self.compile_forin_start(n, &node)?,
            Kind::ForInNext => self.compile_forin_next(n, &node)?,
            Kind::CharCodeAt => self.compile_string_char_code_at(n, &node)?,
            Kind::FromCharCode => self.compile_string_from_char_code(n, &node)?,
            Kind::Intrinsic(id) => self.compile_arith_intrinsic(n, &node, *id)?,
            Kind::Tni(id) => self.compile_tni(n, &node, *id)?,
            k => return Err(Unsupported(format!("unsupported node kind {}", k.name()))),
        }
        Ok(())
    }

    fn dominates(&self, a: BlockId, mut b: BlockId) -> bool {
        loop {
            if a == b {
                return true;
            }
            match self.idom.get(b.idx()).copied().flatten() {
                Some(p) if p != b => b = p,
                _ => return false,
            }
        }
    }

    fn valid(&self, map: &HashMap<NodeId, LoweredNodeValue>, n: NodeId) -> Option<ValueId> {
        let v = map.get(&n)?;
        if self.dominates(v.block, self.high_block) {
            Some(v.value)
        } else {
            None
        }
    }

    fn lowered(&self, value: ValueId) -> LoweredNodeValue {
        LoweredNodeValue { value, block: self.high_block }
    }

    fn set_js_value(&mut self, n: NodeId, v: ValueId) {
        let l = self.lowered(v);
        self.js_value_values.insert(n, l);
    }

    fn set_strict_int52(&mut self, n: NodeId, v: ValueId) {
        let l = self.lowered(v);
        self.strict_int52_values.insert(n, l);
    }

    fn set_int52(&mut self, n: NodeId, v: ValueId) {
        let l = self.lowered(v);
        self.int52_values.insert(n, l);
    }

    fn set_double(&mut self, n: NodeId, v: ValueId) {
        let l = self.lowered(v);
        self.double_values.insert(n, l);
    }

    fn set_boolean(&mut self, n: NodeId, v: ValueId) {
        let l = self.lowered(v);
        self.boolean_values.insert(n, l);
    }

    fn box_boolean(&mut self, c: ValueId) -> ValueId {
        let w = self.out.z_ext32(c);
        self.out.bit_or_imm(w, (T_BOOL << TAG_SHIFT) as i64)
    }

    fn box_double(&mut self, x: ValueId) -> ValueId {
        self.out.bitwise_cast(x, Type::Int64)
    }

    fn unbox_double(&mut self, v: ValueId) -> ValueId {
        let d = self.out.add_imm(v, (INT_BASE as i64).wrapping_neg());
        let is_int = self.out.below_imm(d, 1i64 << 32);
        let lo = self.out.cast_to_int32(v);
        let xi = self.out.int_to_double(lo);
        let xd = self.out.bitwise_cast(v, Type::Double);
        self.out.select(is_int, xi, xd)
    }

    fn is_number(&mut self, v: ValueId) -> ValueId {
        self.out.below_imm(v, NUM_LIMIT as i64)
    }

    fn is_not_number(&mut self, v: ValueId) -> ValueId {
        self.out.above_or_equal_imm(v, NUM_LIMIT as i64)
    }

    fn purify_nan(&mut self, w: ValueId) -> ValueId {
        let big = self.out.above_or_equal_imm(w, INT_BASE as i64);
        let c = self.out.const_int64(CANON_NAN as i64);
        self.out.select(big, c, w)
    }

    fn low_js_value(&mut self, e: Edge) -> LowerResult<ValueId> {
        let n = e.node();
        if let Some(v) = self.valid(&self.js_value_values, n) {
            return Ok(v);
        }
        if let Some(bits) = self.graph.konst(n) {
            return Ok(self.out.const_int64(bits as i64));
        }
        if n == self.graph.exc {
            let p = self.out.address(self.out.heaps.stack, self.exc, 0);
            return Ok(self.out.load64(p));
        }
        let boxed = if let Some(i) = self.valid(&self.strict_int52_values, n) {
            let d = self.out.int_to_double(i);
            self.box_double(d)
        } else if let Some(d) = self.valid(&self.double_values, n) {
            self.box_double(d)
        } else if let Some(b) = self.valid(&self.boolean_values, n) {
            self.box_boolean(b)
        } else {
            return Err(Unsupported(format!("v{} has no value", n.0)));
        };
        self.set_js_value(n, boxed);
        Ok(boxed)
    }

    fn low_double(&mut self, e: Edge) -> LowerResult<ValueId> {
        let n = e.node();
        if let Some(v) = self.valid(&self.double_values, n) {
            return Ok(v);
        }
        if let Some(x) = self.graph.konst(n).and_then(decode_number) {
            return Ok(self.out.const_double(x));
        }
        let d = if let Some(i) = self.valid(&self.strict_int52_values, n) {
            self.out.int_to_double(i)
        } else {
            let v = self.low_js_value(e)?;
            self.unbox_double(v)
        };
        self.set_double(n, d);
        Ok(d)
    }

    fn low_strict_int52(&mut self, e: Edge) -> Option<ValueId> {
        let n = e.node();
        if let Some(v) = self.valid(&self.strict_int52_values, n) {
            return Some(v);
        }
        let k = self.graph.konst(n).and_then(integral_constant)?;
        Some(self.out.const_int64(k))
    }

    fn low_int52(&mut self, e: Edge) -> LowerResult<ValueId> {
        let n = e.node();
        if let Some(v) = self.valid(&self.int52_values, n) {
            return Ok(v);
        }
        if let Some(k) = self.graph.konst(n).and_then(integral_constant) {
            return Ok(self.out.const_int64(k << INT52_SHIFT_AMOUNT));
        }
        let strict = self.int_or_conv(e)?;
        let shifted = self.out.shl_imm(strict, INT52_SHIFT_AMOUNT);
        if self.valid(&self.strict_int52_values, n).is_some() {
            self.set_int52(n, shifted);
        }
        Ok(shifted)
    }

    fn int_or_conv(&mut self, e: Edge) -> LowerResult<ValueId> {
        if let Some(v) = self.low_strict_int52(e) {
            return Ok(v);
        }
        let x = self.low_double(e)?;
        Ok(self.out.double_to_int64(x))
    }

    fn low_boolean(&mut self, e: Edge) -> Option<ValueId> {
        self.valid(&self.boolean_values, e.node())
    }

    fn boolify(&mut self, e: Edge) -> LowerResult<ValueId> {
        if let Some(v) = self.low_boolean(e) {
            return Ok(v);
        }
        let n = e.node();
        let t = self.graph.ty(n);
        if t.within(SpecType::BOOL) && !t.is_none() {
            let v = self.low_js_value(e)?;
            let lo = self.out.cast_to_int32(v);
            return Ok(self.out.bit_and_imm(lo, 1));
        }
        if t.within(SpecType::NUMBER) && !t.is_none() {
            let x = self.low_double(e)?;
            let z = self.out.const_double(0.0);
            return Ok(self.out.double_not_equal_and_ordered(x, z));
        }
        let v = self.low_js_value(e)?;
        self.compile_to_boolean(v)
    }

    fn compile_to_boolean(&mut self, v: ValueId) -> LowerResult<ValueId> {
        let address = helper_address("ov_f_truthy_ref")?;
        let not_bool = self.out.new_block();
        let number_case = self.out.new_block();
        let slow_path = self.out.new_block();
        let continuation = self.out.new_block();
        let phi = self.out.detached_phi(Type::Int32);
        let tag = self.out.l_shr_imm(v, TAG_SHIFT as i32);
        let is_bool = self.out.equal_imm(tag, T_BOOL as i64);
        let lo = self.out.cast_to_int32(v);
        let bit = self.out.bit_and_imm(lo, 1);
        let bool_case = self.out.new_block();
        self.out.branch(is_bool, unsure(bool_case), unsure(not_bool));
        self.out.append_to(bool_case);
        self.out.upsilon(bit, phi);
        self.out.jump(continuation);
        self.out.append_to(not_bool);
        let is_num = self.is_number(v);
        self.out.branch(is_num, usually(number_case), rarely(slow_path));
        self.out.append_to(number_case);
        let x = self.unbox_double(v);
        let z = self.out.const_double(0.0);
        let t = self.out.double_not_equal_and_ordered(x, z);
        self.out.upsilon(t, phi);
        self.out.jump(continuation);
        self.out.append_to(slow_path);
        let p = self.out.address(self.out.heaps.stack, self.tmp, 0);
        self.out.store64(v, p);
        let f = self.out.operation(address);
        let r = self.out.call(Type::Int32, f, &[self.tmp]);
        let t = self.out.not_zero32(r);
        self.out.upsilon(t, phi);
        self.out.jump(continuation);
        self.out.append_to(continuation);
        self.out.insert(phi);
        Ok(phi)
    }

    fn window(&mut self, i: usize) -> ValueId {
        if i == 0 {
            return self.win;
        }
        let off = self.out.const_int64((i * 8) as i64);
        self.out.add(self.win, off)
    }

    fn window_pointer(&mut self, i: usize) -> TypedPointer {
        self.out.address(self.out.heaps.stack, self.win, (i * 8) as i32)
    }

    fn put_window(&mut self, kids: &[Edge], from: usize) -> LowerResult<()> {
        let mut values = Vec::with_capacity(kids.len());
        for e in kids {
            values.push(self.low_js_value(*e)?);
        }
        self.store_window(&values, from);
        Ok(())
    }

    fn store_window(&mut self, values: &[ValueId], from: usize) {
        for (i, &v) in values.iter().enumerate() {
            let p = self.window_pointer(from + i);
            self.out.store64(v, p);
        }
    }

    fn load_window(&mut self, i: usize) -> ValueId {
        let p = self.window_pointer(i);
        self.out.load64(p)
    }

    pub fn call_helper(&mut self, name: &str, args: &[ValueId]) -> LowerResult<Option<ValueId>> {
        let address = helper_address(name)?;
        let (tys, ret) = helper_types(name)?;
        let mut converted = Vec::with_capacity(args.len());
        for (i, &a) in args.iter().enumerate() {
            let want = tys.get(i).copied().unwrap_or(Type::Int64);
            let have = self.out.type_of(a);
            converted.push(match (have, want) {
                (Type::Int64, Type::Int32) => self.out.cast_to_int32(a),
                (Type::Int32, Type::Int64) => self.out.z_ext32(a),
                _ => a,
            });
        }
        let f = self.out.operation(address);
        let r = self.out.call(ret, f, &converted);
        Ok(if ret == Type::Void { None } else { Some(r) })
    }

    fn call_operation(&mut self, address: usize, ret: Type, args: &[ValueId]) -> ValueId {
        let f = self.out.operation(address);
        self.out.call(ret, f, args)
    }

    fn exit_kind(&self, n: NodeId) -> ExitKind {
        crate::ssa::lower::exit_kind_of(self.graph.kind(n))
    }

    fn note_exit(&mut self, n: NodeId, pc: u32, kind: ExitKind) -> Option<u32> {
        if self.ocb == 0 {
            return None;
        }
        if let Some(&i) = self.exit_index.get(&n) {
            return Some(i);
        }
        let i = self.exit_sites.len() as u32;
        self.exit_sites.push((pc, kind));
        self.exit_index.insert(n, i);
        Some(i)
    }

    fn exit_value_for_node(&mut self, e: Edge, live: &mut ExitArguments) -> LowerResult<FtlExitValue> {
        let n = e.node();
        if let Some(bits) = self.graph.konst(n) {
            return Ok(FtlExitValue::constant(bits));
        }
        if n == self.graph.exc {
            let p = self.out.address(self.out.heaps.stack, self.exc, 0);
            let v = self.out.load64(p);
            return Ok(live.argument(v, DataFormat::JS));
        }
        if let Some(v) = self.valid(&self.js_value_values, n) {
            return Ok(live.argument(v, DataFormat::JS));
        }
        if let Some(v) = self.valid(&self.strict_int52_values, n) {
            return Ok(live.argument(v, DataFormat::Int52));
        }
        if let Some(v) = self.valid(&self.double_values, n) {
            return Ok(live.argument(v, DataFormat::Double));
        }
        if let Some(v) = self.valid(&self.boolean_values, n) {
            return Ok(live.argument(v, DataFormat::Boolean));
        }
        Err(Unsupported(format!("v{} has no value at exit", n.0)))
    }

    fn exit_value_for_phantom(&mut self, n: NodeId, live: &mut ExitArguments, materializations: &mut Vec<ExitTimeObjectMaterialization>, memo: &mut HashMap<NodeId, u32>, depth: u32) -> LowerResult<FtlExitValue> {
        if let Some(&i) = memo.get(&n) {
            return Ok(FtlExitValue::materialization(i));
        }
        if depth >= 64 {
            return Err(Unsupported("phantom nesting too deep".into()));
        }
        let node = self.graph.node(n).clone();
        let kind = match node.kind {
            Kind::PhantomObject { shape, cap } => MaterializationKind::Object { shape, cap },
            Kind::PhantomArray => MaterializationKind::Array,
            Kind::PhantomClosure(i) => MaterializationKind::Closure(i),
            _ => return Err(Unsupported("not a phantom".into())),
        };
        if node.kids.len() > MAX_MATERIALIZATION_FIELDS {
            return Err(Unsupported("phantom has too many fields".into()));
        }
        let mut m = ExitTimeObjectMaterialization::new(kind);
        for e in &node.kids {
            let v = if self.graph.kind(e.node()).phantom() {
                self.exit_value_for_phantom(e.node(), live, materializations, memo, depth + 1)?
            } else {
                self.exit_value_for_node(*e, live)?
            };
            m.add(v);
        }
        if materializations.len() >= MAX_MATERIALIZATIONS {
            return Err(Unsupported("too many phantoms at one exit".into()));
        }
        let i = materializations.len() as u32;
        materializations.push(m);
        memo.insert(n, i);
        Ok(FtlExitValue::materialization(i))
    }

    fn build_exit_arguments(&mut self, fs: FsId, kind: ExitKind, exit_index: Option<u32>) -> LowerResult<(Vec<ValueId>, Arc<OsrExitDescriptor>)> {
        let state = self.graph.states[fs.0 as usize].clone();
        let mut live = ExitArguments::default();
        let frame = live.push(self.exit_frame);
        let env = [self.vm, self.ctx0, self.args, self.argc, self.out_ptr, self.ctx].map(|v| ExitArgument::new(DataFormat::JS, live.push(v)));
        let mut values = Vec::with_capacity(state.slots.len());
        let mut materializations = Vec::new();
        let mut memo = HashMap::default();
        let nl = state.nlocals as usize;
        for (k, e) in state.slots.iter().enumerate() {
            let dest = if k < nl {
                if let Some(m) = self.lay.mem_of.get(k).copied().flatten() {
                    ExitDest::Frame(m as u32)
                } else if let Some(x) = self.lay.xfer_of.get(k).copied().flatten() {
                    ExitDest::Xfer(x as u32)
                } else {
                    continue;
                }
            } else {
                ExitDest::Frame((self.lay.nmem + k - nl) as u32)
            };
            let value = if self.graph.kind(e.node()).phantom() {
                self.exit_value_for_phantom(e.node(), &mut live, &mut materializations, &mut memo, 0)?
            } else {
                self.exit_value_for_node(*e, &mut live)?
            };
            values.push((dest, value));
        }
        let descriptor = Arc::new(OsrExitDescriptor {
            pc: state.pc,
            kind,
            exit_index,
            ocb: self.ocb,
            values,
            materializations,
            frame: ExitArgument::new(DataFormat::JS, frame),
            env,
            xfer_offset: ((self.lay.nmem + self.lay.max_depth + 1) * 8) as u32,
            cell: self.landing,
            gen: self.calls.gen.map(|v| ExitArgument::new(DataFormat::JS, live.push(v))),
        });
        Ok((live.values, descriptor))
    }

    fn bless_speculation(&mut self, check: ValueId, kind: ExitKind, fs: FsId, exit_index: Option<u32>) -> LowerResult<()> {
        let (arguments, descriptor) = self.build_exit_arguments(fs, kind, exit_index)?;
        self.out.append_cold_anys(check, &arguments);
        let generator = descriptor.emit_osr_exit_later();
        self.out.set_generator(check, generator);
        Ok(())
    }

    fn exit_state(&self, n: NodeId) -> LowerResult<FsId> {
        self.graph.node(n).fs.ok_or_else(|| Unsupported(format!("v{} has no exit state", n.0)))
    }

    fn speculate(&mut self, fail_condition: ValueId) -> LowerResult<()> {
        let n = self.node;
        let fs = self.exit_state(n)?;
        let kind = self.exit_kind(n);
        let pc = self.graph.node(n).pc;
        let counted = self.graph.kind(n) != &Kind::ForcePoint;
        let index = if counted { self.note_exit(n, pc, kind) } else { None };
        let check = self.out.speculate(fail_condition);
        self.bless_speculation(check, kind, fs, index)
    }

    fn speculate_arith(&mut self, check: ValueId) -> LowerResult<()> {
        let n = self.node;
        let fs = self.exit_state(n)?;
        let kind = self.exit_kind(n);
        let pc = self.graph.node(n).pc;
        let index = self.note_exit(n, pc, kind);
        self.bless_speculation(check, kind, fs, index)
    }

    fn terminate(&mut self, fs: FsId) -> LowerResult<()> {
        let t = self.out.boolean_true();
        let check = self.out.speculate(t);
        self.bless_speculation(check, ExitKind::BadType, fs, None)?;
        self.out.unreachable();
        Ok(())
    }

    fn unwind(&mut self) {
        self.gen_cleanup();
        let p = self.out.address(self.out.heaps.stack, self.exc, 0);
        let e = self.out.load64(p);
        let o = self.out.address(self.out.heaps.frame, self.out_ptr, 0);
        self.out.store64(e, o);
        let one = self.out.int32_one();
        self.out.ret(Some(one));
    }

    fn fail_path(&mut self, n: NodeId, cleanup: Option<(usize, usize)>) -> LowerResult<()> {
        if let Some((s, k)) = cleanup {
            if k > 0 {
                let a = self.window(s);
                let kc = self.out.const_int32(k as i32);
                self.call_helper("ov_f_cleanup", &[a, kc])?;
            }
        }
        match self.graph.node(n).cfs {
            Some(f) => self.terminate(f),
            None => {
                self.unwind();
                Ok(())
            }
        }
    }

    fn check_status(&mut self, failed: ValueId, n: NodeId, cleanup: Option<(usize, usize)>) -> LowerResult<()> {
        let bad = self.out.new_block();
        let continuation = self.out.new_block();
        self.out.branch(failed, rarely(bad), usually(continuation));
        self.out.append_to(bad);
        self.fail_path(n, cleanup)?;
        self.out.append_to(continuation);
        Ok(())
    }

    fn compile_js_constant(&mut self, n: NodeId, bits: u64) {
        let v = self.out.const_int64(bits as i64);
        self.set_js_value(n, v);
    }

    fn compile_get_argument(&mut self, n: NodeId, i: u32) {
        let index = self.out.const_int32(i as i32);
        let in_range = self.out.above(self.argc, index);
        let offset = self.out.const_int64(i as i64 * 8);
        let p = self.out.add(self.args, offset);
        let a = self.out.select(in_range, p, self.undef_slot);
        let ptr = self.out.address(self.out.heaps.frame, a, 0);
        let v = self.out.load64(ptr);
        self.set_js_value(n, v);
    }

    fn load_osr_xfer(&mut self, xf: ValueId, x: usize) -> ValueId {
        let p = self.out.address(self.out.heaps.frame, xf, (x * 8) as i32);
        let f = self.out.load_double(p);
        let w = self.box_double(f);
        self.purify_nan(w)
    }

    fn compile_extract_osr_entry_local(&mut self, n: NodeId, k: usize) {
        let nl = self.lay.mem_of.len();
        let (fr, xf) = (self.osr_frame.unwrap(), self.osr_xfer.unwrap());
        let frame_heap = self.out.heaps.frame;
        let v = if let Some((mem, num)) = &self.lay.remap {
            let m = if k < nl { self.lay.mem_of[k] } else { Some(self.lay.nmem + k - nl) };
            let from_mem = m.and_then(|m| mem.get(&m).copied());
            let from_num = if k < nl && self.lay.xfer_of[k].is_some() { num.get(&k).copied() } else { None };
            if let Some(o) = from_mem {
                let p = self.out.address(frame_heap, fr, (o * 8) as i32);
                self.out.load64(p)
            } else if let Some(x) = from_num {
                self.load_osr_xfer(xf, x)
            } else {
                self.out.const_int64(UNDEFINED_BITS as i64)
            }
        } else if k < nl {
            if let Some(m) = self.lay.mem_of[k] {
                let p = self.out.address(frame_heap, fr, (m * 8) as i32);
                self.out.load64(p)
            } else if let Some(x) = self.lay.xfer_of[k] {
                self.load_osr_xfer(xf, x)
            } else {
                self.out.const_int64(UNDEFINED_BITS as i64)
            }
        } else {
            let p = self.out.address(frame_heap, fr, ((self.lay.nmem + k - nl) * 8) as i32);
            self.out.load64(p)
        };
        self.set_js_value(n, v);
    }

    fn compile_special(&mut self, n: NodeId, k: u8) -> LowerResult<()> {
        let kc = self.out.const_int32(k as i32);
        let st = self.call_helper("ov_f_special", &[self.vm, self.ctx, kc, self.win, self.exc])?.unwrap();
        let failed = self.out.not_zero32(st);
        self.check_status(failed, n, None)?;
        let v = self.load_window(0);
        self.set_js_value(n, v);
        Ok(())
    }

    fn compile_load_this(&mut self, n: NodeId) -> LowerResult<()> {
        self.call_helper("ov_f_loadthis", &[self.vm, self.win])?;
        let v = self.load_window(0);
        self.set_js_value(n, v);
        Ok(())
    }

    fn compile_new_string(&mut self, n: NodeId, i: u32) -> LowerResult<()> {
        if let Some(off) = crate::layout().map(|l| l.code_strs).filter(|o| *o != 0) {
            let h = self.out.heaps.inline_caches;
            let p = self.out.address(h, self.ctx, 0);
            let code = self.out.load64(p);
            let p = self.out.address(h, code, off as i32);
            let strs = self.out.load64(p);
            let p = self.out.address(h, strs, i as i32 * 8);
            let v = self.out.load64(p);
            self.set_js_value(n, v);
            return Ok(());
        }
        let ic = self.out.const_int32(i as i32);
        self.call_helper("ov_f_str", &[self.ctx, ic, self.win])?;
        let v = self.load_window(0);
        self.set_js_value(n, v);
        Ok(())
    }

    fn compile_new_function(&mut self, n: NodeId, i: u32) -> LowerResult<()> {
        let ic = self.out.const_int32(i as i32);
        self.call_helper("ov_f_closure_plain", &[self.vm, self.ctx, ic, self.win])?;
        let v = self.load_window(0);
        self.set_js_value(n, v);
        Ok(())
    }

    fn compile_new_object(&mut self, n: NodeId, cap: u32) -> LowerResult<()> {
        let ic = self.out.const_int32(cap as i32);
        self.call_helper("ov_f_newobject", &[self.vm, self.win, ic])?;
        let v = self.load_window(0);
        self.set_js_value(n, v);
        Ok(())
    }

    fn compile_new_array(&mut self, n: NodeId) -> LowerResult<()> {
        self.call_helper("ov_f_newarray", &[self.vm, self.win])?;
        let v = self.load_window(0);
        self.set_js_value(n, v);
        Ok(())
    }

    fn compile_materialize_new_object(&mut self, n: NodeId, node: &Node) -> LowerResult<()> {
        self.put_window(&node.kids, 0)?;
        let count = self.out.const_int32(node.kids.len() as i32);
        match node.kind {
            Kind::MaterializeObject { shape, cap } => {
                let sh = self.out.const_int64(shape as i64);
                let cp = self.out.const_int32(cap as i32);
                self.call_operation(overture_engine::fast_ic::ov_f_materialize_object as *const () as usize, Type::Void, &[self.vm, self.win, count, sh, cp]);
            }
            _ => {
                self.call_operation(overture_engine::fast_ic::ov_f_materialize_array as *const () as usize, Type::Void, &[self.vm, self.win, count]);
            }
        }
        let v = self.load_window(0);
        self.set_js_value(n, v);
        Ok(())
    }

    fn compile_arith_int52(&mut self, n: NodeId, c: u8, ka: Edge, kb: Edge) -> LowerResult<()> {
        let bounded = self.bounded.contains(&n);
        if c <= 1 {
            if bounded {
                let a = self.int_or_conv(ka)?;
                let b = self.int_or_conv(kb)?;
                let r = if c == 0 { self.out.add(a, b) } else { self.out.sub(a, b) };
                self.set_strict_int52(n, r);
                return Ok(());
            }
            let left = self.low_int52(ka)?;
            let right = self.low_int52(kb)?;
            let result = if c == 0 { self.out.speculate_add(left, right) } else { self.out.speculate_sub(left, right) };
            self.speculate_arith(result)?;
            self.set_int52(n, result);
            let strict = self.out.a_shr_imm(result, INT52_SHIFT_AMOUNT);
            self.set_strict_int52(n, strict);
            return Ok(());
        }
        let small = |g: &Graph, e: Edge| g.konst(e.node()).and_then(integral_constant).is_some_and(|k| (1..=1024).contains(&k));
        let small_a = small(self.graph, ka);
        let small_b = small(self.graph, kb);
        if small_a || small_b {
            let (var, konst) = if small_b { (ka, kb) } else { (kb, ka) };
            if bounded {
                let a = self.int_or_conv(var)?;
                let b = self.int_or_conv(konst)?;
                let r = self.out.mul(a, b);
                self.set_strict_int52(n, r);
                return Ok(());
            }
            let left = self.low_int52(var)?;
            let right = self.int_or_conv(konst)?;
            let result = self.out.speculate_mul(left, right);
            self.speculate_arith(result)?;
            self.set_int52(n, result);
            let strict = self.out.a_shr_imm(result, INT52_SHIFT_AMOUNT);
            self.set_strict_int52(n, strict);
            return Ok(());
        }
        let a = self.int_or_conv(ka)?;
        let b = self.int_or_conv(kb)?;
        let strict = if bounded {
            let result = self.out.speculate_mul(a, b);
            self.speculate_arith(result)?;
            result
        } else {
            let left = self.low_int52(ka)?;
            let result = self.out.speculate_mul(left, b);
            self.speculate_arith(result)?;
            self.set_int52(n, result);
            self.out.a_shr_imm(result, INT52_SHIFT_AMOUNT)
        };
        if !self.neg_zero_ok.contains(&n) {
            let z = self.out.is_zero64(strict);
            let either = self.out.bit_or(a, b);
            let negative = self.out.less_than_imm(either, 0);
            let negative_zero = self.out.bit_and(z, negative);
            self.speculate(negative_zero)?;
        }
        self.set_strict_int52(n, strict);
        Ok(())
    }

    fn int32_bit_op(&mut self, c: u8, a: ValueId, b: ValueId) -> ValueId {
        match c {
            6 => self.out.bit_and(a, b),
            7 => self.out.bit_or(a, b),
            8 => self.out.bit_xor(a, b),
            9 => {
                let s = self.out.bit_and_imm(b, 31);
                self.out.shl(a, s)
            }
            10 => {
                let s = self.out.bit_and_imm(b, 31);
                self.out.a_shr(a, s)
            }
            _ => {
                let s = self.out.bit_and_imm(b, 31);
                self.out.l_shr(a, s)
            }
        }
    }

    fn compile_bit_op(&mut self, n: NodeId, c: u8, ka: Edge, kb: Edge) {
        let a = self.low_strict_int52(ka).unwrap();
        let b = self.low_strict_int52(kb).unwrap();
        let a = self.out.cast_to_int32(a);
        let b = self.out.cast_to_int32(b);
        let r = self.int32_bit_op(c, a, b);
        let r = if c == 11 { self.out.z_ext32(r) } else { self.out.s_ext32(r) };
        self.set_strict_int52(n, r);
    }

    fn double_to_int32_or_slow(&mut self, x: ValueId, slow_path: B3Block) -> ValueId {
        let wide = self.out.double_to_int64(x);
        let lo = self.out.equal_imm(wide, i64::MIN);
        let hi = self.out.equal_imm(wide, i64::MAX);
        let out_of_range = self.out.bit_or(lo, hi);
        let ok = self.out.new_block();
        self.out.branch(out_of_range, rarely(slow_path), usually(ok));
        self.out.append_to(ok);
        self.out.cast_to_int32(wide)
    }

    fn numop(&mut self, code: u8, x: ValueId, y: ValueId) -> LowerResult<ValueId> {
        let c = self.out.const_int32(code as i32);
        Ok(self.call_helper("ov_f_numop", &[c, x, y])?.unwrap())
    }

    fn compile_int_op_on_doubles(&mut self, c: u8, x: ValueId, y: ValueId) -> LowerResult<ValueId> {
        let continuation = self.out.new_block();
        let slow_path = self.out.new_block();
        let phi = self.out.detached_phi(Type::Double);
        if c == 4 {
            let xi = self.out.double_to_int(x);
            let yi = self.out.double_to_int(y);
            let xb = self.out.int_to_double(xi);
            let yb = self.out.int_to_double(yi);
            let xbw = self.box_double(xb);
            let ybw = self.box_double(yb);
            let xw = self.box_double(x);
            let yw = self.box_double(y);
            let ex = self.out.equal(xbw, xw);
            let ey = self.out.equal(ybw, yw);
            let zero = self.out.int32_zero();
            let nn = self.out.greater_than_or_equal(xi, zero);
            let yp = self.out.greater_than(yi, zero);
            let a1 = self.out.bit_and(ex, ey);
            let a2 = self.out.bit_and(nn, yp);
            let ok = self.out.bit_and(a1, a2);
            let fast = self.out.new_block();
            self.out.branch(ok, usually(fast), rarely(slow_path));
            self.out.append_to(fast);
            let r = self.out.chill_mod(xi, yi);
            let rf = self.out.int_to_double(r);
            self.out.upsilon(rf, phi);
            self.out.jump(continuation);
        } else {
            let a = self.double_to_int32_or_slow(x, slow_path);
            let b = self.double_to_int32_or_slow(y, slow_path);
            let r = self.int32_bit_op(c, a, b);
            let rf = if c == 11 {
                let u = self.out.z_ext32(r);
                self.out.int_to_double(u)
            } else {
                self.out.int_to_double(r)
            };
            self.out.upsilon(rf, phi);
            self.out.jump(continuation);
        }
        self.out.append_to(slow_path);
        let r = self.numop(c, x, y)?;
        self.out.upsilon(r, phi);
        self.out.jump(continuation);
        self.out.append_to(continuation);
        self.out.insert(phi);
        Ok(phi)
    }

    fn compile_double_op(&mut self, c: u8, x: ValueId, y: ValueId) -> LowerResult<ValueId> {
        Ok(match c {
            0 => self.out.double_add(x, y),
            1 => self.out.double_sub(x, y),
            2 => self.out.double_mul(x, y),
            3 => self.out.double_div(x, y),
            _ => self.numop(if c == 5 { 25 } else { c }, x, y)?,
        })
    }

    fn compile_arith_double(&mut self, n: NodeId, c: u8, ka: Edge, kb: Edge) -> LowerResult<()> {
        let x = self.low_double(ka)?;
        let y = self.low_double(kb)?;
        let r = if c == 4 || (6..=11).contains(&c) { self.compile_int_op_on_doubles(c, x, y)? } else { self.compile_double_op(c, x, y)? };
        self.set_double(n, r);
        Ok(())
    }

    fn compile_value_binop(&mut self, n: NodeId, c: u8, node: &Node) -> LowerResult<()> {
        let a = self.low_js_value(node.kids[0])?;
        let b = self.low_js_value(node.kids[1])?;
        let continuation = self.out.new_block();
        let slow_path = self.out.new_block();
        let phi = self.out.detached_phi(Type::Int64);
        if c <= 3 {
            let fast = self.out.new_block();
            let na = self.is_number(a);
            let nb = self.is_number(b);
            let both = self.out.bit_and(na, nb);
            self.out.branch(both, usually(fast), rarely(slow_path));
            self.out.append_to(fast);
            let x = self.unbox_double(a);
            let y = self.unbox_double(b);
            let r = self.compile_double_op(c, x, y)?;
            let r = self.box_double(r);
            self.out.upsilon(r, phi);
            self.out.jump(continuation);
        } else {
            self.out.jump(slow_path);
        }
        self.out.append_to(slow_path);
        self.store_window(&[a, b], 0);
        let w1 = self.window(1);
        let w2 = self.window(2);
        let cc = self.out.const_int32(c as i32);
        let st = self.call_helper("ov_f_binop", &[self.vm, cc, self.win, w1, w2, self.exc])?.unwrap();
        let failed = self.out.not_zero32(st);
        self.check_status(failed, n, Some((0, 2)))?;
        let r = self.load_window(2);
        self.out.upsilon(r, phi);
        self.out.jump(continuation);
        self.out.append_to(continuation);
        self.out.insert(phi);
        self.set_js_value(n, phi);
        Ok(())
    }

    fn compile_value_unop(&mut self, n: NodeId, c: u8, node: &Node) -> LowerResult<()> {
        if c == 3 {
            let a = self.low_js_value(node.kids[0])?;
            let phi = self.out.detached_phi(Type::Int64);
            let fast = self.out.new_block();
            let slow_path = self.out.new_block();
            let continuation = self.out.new_block();
            let num = self.is_number(a);
            self.out.branch(num, usually(fast), rarely(slow_path));
            self.out.append_to(fast);
            let x = self.unbox_double(a);
            let i = self.double_to_int32_or_slow(x, slow_path);
            let r = self.out.bit_xor_imm(i, -1);
            let d = self.out.int_to_double(r);
            let w = self.box_double(d);
            self.out.upsilon(w, phi);
            self.out.jump(continuation);
            self.out.append_to(slow_path);
            self.store_window(&[a], 0);
            let cc = self.out.const_int32(c as i32);
            let st = self.call_helper("ov_f_unop", &[self.vm, cc, self.win, self.exc])?.unwrap();
            let failed = self.out.not_zero32(st);
            self.check_status(failed, n, Some((0, 1)))?;
            let v = self.load_window(0);
            self.out.upsilon(v, phi);
            self.out.jump(continuation);
            self.out.append_to(continuation);
            self.out.insert(phi);
            self.set_js_value(n, phi);
            return Ok(());
        }
        self.put_window(&node.kids, 0)?;
        let cc = self.out.const_int32(c as i32);
        let st = self.call_helper("ov_f_unop", &[self.vm, cc, self.win, self.exc])?.unwrap();
        let failed = self.out.not_zero32(st);
        self.check_status(failed, n, Some((0, 1)))?;
        let v = self.load_window(0);
        self.set_js_value(n, v);
        Ok(())
    }

    fn compare_ints(&mut self, c: u8, x: ValueId, y: ValueId) -> ValueId {
        match c {
            0 | 2 => self.out.equal(x, y),
            1 | 3 => self.out.not_equal(x, y),
            4 => self.out.less_than(x, y),
            5 => self.out.less_than_or_equal(x, y),
            6 => self.out.greater_than(x, y),
            _ => self.out.greater_than_or_equal(x, y),
        }
    }

    fn compare_doubles(&mut self, c: u8, x: ValueId, y: ValueId) -> ValueId {
        match c {
            0 | 2 => self.out.double_equal(x, y),
            1 | 3 => self.out.double_not_equal_or_unordered(x, y),
            4 => self.out.double_less_than(x, y),
            5 => self.out.double_less_than_or_equal(x, y),
            6 => self.out.double_greater_than(x, y),
            _ => self.out.double_greater_than_or_equal(x, y),
        }
    }

    fn compile_compare_number(&mut self, n: NodeId, c: u8, ka: Edge, kb: Edge) {
        let ia = self.low_strict_int52(ka);
        let ib = self.low_strict_int52(kb);
        let t = match (ia, ib) {
            (Some(x), Some(y)) => self.compare_ints(c, x, y),
            _ => {
                let x = self.low_double(ka).expect("number compare operand");
                let y = self.low_double(kb).expect("number compare operand");
                self.compare_doubles(c, x, y)
            }
        };
        self.set_boolean(n, t);
    }

    fn compile_compare_generic(&mut self, n: NodeId, c: u8, node: &Node) -> LowerResult<()> {
        let a = self.low_js_value(node.kids[0])?;
        let b = self.low_js_value(node.kids[1])?;
        let continuation = self.out.new_block();
        let slow_path = self.out.new_block();
        let fast = self.out.new_block();
        let phi = self.out.detached_phi(Type::Int32);
        let na = self.is_number(a);
        let nb = self.is_number(b);
        let both = self.out.bit_and(na, nb);
        self.out.branch(both, usually(fast), rarely(slow_path));
        self.out.append_to(fast);
        let x = self.unbox_double(a);
        let y = self.unbox_double(b);
        let t = self.compare_doubles(c, x, y);
        self.out.upsilon(t, phi);
        self.out.jump(continuation);
        self.out.append_to(slow_path);
        if c < 4 {
            let call = self.out.new_block();
            self.compare_identity(c, a, b, na, nb, phi, continuation, call);
            self.out.append_to(call);
        }
        self.store_window(&[a, b], 0);
        let w1 = self.window(1);
        let cc = self.out.const_int32(c as i32);
        let r = self.call_helper("ov_f_cmp", &[self.vm, cc, self.win, w1, self.exc])?.unwrap();
        let failed = self.out.equal_imm(r, 2);
        self.check_status(failed, n, Some((0, 2)))?;
        let t = self.out.not_zero32(r);
        self.out.upsilon(t, phi);
        self.out.jump(continuation);
        self.out.append_to(continuation);
        self.out.insert(phi);
        self.set_boolean(n, phi);
        Ok(())
    }

    fn compare_identity(&mut self, c: u8, a: ValueId, b: ValueId, na: ValueId, nb: ValueId, phi: ValueId, continuation: B3Block, call: B3Block) {
        use overture_engine::value::{T_OBJ, T_STR};
        let negate = c == 1 || c == 3;
        let same = self.out.equal(a, b);
        let finish = |this: &mut Self, t: ValueId| {
            let t = if negate { this.out.bit_xor_imm(t, 1) } else { t };
            this.out.upsilon(t, phi);
            this.out.jump(continuation);
        };
        let ta = self.out.l_shr_imm(a, TAG_SHIFT as i32);
        let tb = self.out.l_shr_imm(b, TAG_SHIFT as i32);
        if c >= 2 {
            let sa = self.out.equal_imm(ta, T_STR as i64);
            let sb = self.out.equal_imm(tb, T_STR as i64);
            let strings = self.out.bit_and(sa, sb);
            let not_strings = self.out.new_block();
            let both_strings = self.out.new_block();
            self.out.branch(strings, unsure(both_strings), usually(not_strings));
            self.out.append_to(both_strings);
            let hit = self.out.new_block();
            let differ = self.out.new_block();
            self.out.branch(same, unsure(hit), unsure(differ));
            self.out.append_to(hit);
            let one = self.out.int32_one();
            finish(self, one);
            self.out.append_to(differ);
            match crate::layout() {
                Some(l) => {
                    let h = self.out.heaps.string_meta;
                    let pa = self.out.bit_and_imm(a, overture_engine::value::PTR_MASK as i64);
                    let pb = self.out.bit_and_imm(b, overture_engine::value::PTR_MASK as i64);
                    let base = overture_engine::string::META_OFF;
                    let p = self.out.address(h, pa, l.str_len as i32 - base);
                    let la = self.out.load32(p);
                    let p = self.out.address(h, pb, l.str_len as i32 - base);
                    let lb = self.out.load32(p);
                    let p = self.out.address(h, pa, l.str_meta as i32 - base);
                    let ma = self.out.load32(p);
                    let p = self.out.address(h, pb, l.str_meta as i32 - base);
                    let mb = self.out.load32(p);
                    let lengths = self.out.not_equal(la, lb);
                    let metas = self.out.bit_and(ma, mb);
                    let atoms = self.out.bit_and_imm(metas, l.str_atom as i64);
                    let miss = self.out.new_block();
                    let same_len = self.out.new_block();
                    self.out.branch(lengths, usually(miss), unsure(same_len));
                    self.out.append_to(same_len);
                    self.out.branch(atoms, usually(miss), rarely(call));
                    self.out.append_to(miss);
                    let zero = self.out.int32_zero();
                    finish(self, zero);
                }
                None => self.out.jump(call),
            }
            self.out.append_to(not_strings);
            let mixed = self.out.bit_or(na, nb);
            let ba = self.out.equal_imm(ta, overture_engine::value::T_BIG as i64);
            let bb = self.out.equal_imm(tb, overture_engine::value::T_BIG as i64);
            let bigs = self.out.bit_or(ba, bb);
            let mixed = self.out.bit_or(mixed, bigs);
            let identity = self.out.new_block();
            self.out.branch(mixed, rarely(call), usually(identity));
            self.out.append_to(identity);
            finish(self, same);
            return;
        }
        let ua = self.out.equal_imm(a, UNDEFINED_BITS as i64);
        let la = self.out.equal_imm(a, NULL_BITS as i64);
        let xa = self.out.bit_or(ua, la);
        let ub = self.out.equal_imm(b, UNDEFINED_BITS as i64);
        let lb = self.out.equal_imm(b, NULL_BITS as i64);
        let xb = self.out.bit_or(ub, lb);
        let either = self.out.bit_or(xa, xb);
        let nullish = self.out.new_block();
        let rest = self.out.new_block();
        self.out.branch(either, unsure(nullish), unsure(rest));
        self.out.append_to(nullish);
        let both = self.out.bit_and(xa, xb);
        finish(self, both);
        self.out.append_to(rest);
        let oa = self.out.equal_imm(ta, T_OBJ as i64);
        let ob = self.out.equal_imm(tb, T_OBJ as i64);
        let objects = self.out.bit_and(oa, ob);
        let identity = self.out.new_block();
        self.out.branch(objects, unsure(identity), unsure(call));
        self.out.append_to(identity);
        finish(self, same);
    }

    fn compile_logical_not(&mut self, n: NodeId, e: Edge) -> LowerResult<()> {
        let t = self.boolify(e)?;
        let r = self.out.bit_xor_imm(t, 1);
        self.set_boolean(n, r);
        Ok(())
    }

    fn compile_is_undefined_or_null(&mut self, n: NodeId, e: Edge) {
        let a = self.low_js_value(e).expect("operand of IsNullish");
        let u = self.out.equal_imm(a, UNDEFINED_BITS as i64);
        let l = self.out.equal_imm(a, NULL_BITS as i64);
        let r = self.out.bit_or(u, l);
        self.set_boolean(n, r);
    }

    fn compile_typeof_is(&mut self, n: NodeId, e: Edge, idx: u32, class: u8, ne: bool) -> LowerResult<()> {
        use overture_engine::value::{T_BIG, T_BOOL, T_OBJ, T_STR, T_SYM};
        let a = self.low_js_value(e)?;
        let tag = self.out.l_shr_imm(a, TAG_SHIFT as i32);
        let r = match class {
            0 => self.out.equal_imm(a, UNDEFINED_BITS as i64),
            1 => self.is_number(a),
            2 => self.out.equal_imm(tag, T_STR as i64),
            3 => self.out.equal_imm(tag, T_BOOL as i64),
            4 => self.out.equal_imm(tag, T_SYM as i64),
            5 => self.out.equal_imm(tag, T_BIG as i64),
            6 | 7 => {
                let phi = self.out.detached_phi(Type::Int32);
                let join = self.out.new_block();
                let object = self.out.new_block();
                let other = self.out.new_block();
                let call = self.out.new_block();
                let is_obj = self.out.equal_imm(tag, T_OBJ as i64);
                self.out.branch(is_obj, unsure(object), unsure(other));
                self.out.append_to(other);
                let t = if class == 6 { self.out.equal_imm(a, NULL_BITS as i64) } else { self.out.int32_zero() };
                self.out.upsilon(t, phi);
                self.out.jump(join);
                self.out.append_to(object);
                match crate::layout().filter(|l| l.fn_box != 0) {
                    Some(l) => {
                        let o = self.out.bit_and_imm(a, overture_engine::value::PTR_MASK as i64);
                        let p = self.out.address(self.out.heaps.object, o, l.fn_cls as i32);
                        let cls = self.out.load8_zero_ext32(p);
                        let is_fn = self.out.equal_imm(cls, l.fn_tag as i64);
                        let known = self.out.new_block();
                        self.out.branch(is_fn, usually(known), unsure(call));
                        self.out.append_to(known);
                        let t = if class == 7 { self.out.int32_one() } else { self.out.int32_zero() };
                        self.out.upsilon(t, phi);
                        self.out.jump(join);
                    }
                    None => self.out.jump(call),
                }
                self.out.append_to(call);
                self.store_window(&[a], 0);
                let k = self.out.const_int32(idx as i32);
                let r = self.call_helper("ov_f_typeof_is", &[self.vm, self.ctx, k, self.win])?.unwrap();
                let r = self.out.not_zero32(r);
                self.out.upsilon(r, phi);
                self.out.jump(join);
                self.out.append_to(join);
                self.out.insert(phi)
            }
            _ => self.out.int32_zero(),
        };
        let r = if ne { self.out.bit_xor_imm(r, 1) } else { r };
        self.set_boolean(n, r);
        Ok(())
    }

    fn compile_is_undefined(&mut self, n: NodeId, e: Edge) {
        let a = self.low_js_value(e).expect("operand of IsUndef");
        let r = self.out.equal_imm(a, UNDEFINED_BITS as i64);
        self.set_boolean(n, r);
    }

    fn compile_check_int(&mut self, n: NodeId, e: Edge) -> LowerResult<()> {
        let a = self.low_js_value(e)?;
        let not_number = self.is_not_number(a);
        let x = self.unbox_double(a);
        let r = self.out.double_to_int64(x);
        let back = self.out.int_to_double(r);
        let inexact = self.out.double_not_equal_or_unordered(back, x);
        let t = self.out.add_imm(r, 1i64 << 53);
        let out_of_range = self.out.above_or_equal_imm(t, 1i64 << 54);
        let negative_zero = self.out.equal_imm(a, i64::MIN);
        let f1 = self.out.bit_or(not_number, inexact);
        let f2 = self.out.bit_or(out_of_range, negative_zero);
        let failed = self.out.bit_or(f1, f2);
        self.speculate(failed)?;
        self.set_js_value(n, a);
        self.set_double(n, x);
        self.set_strict_int52(n, r);
        Ok(())
    }

    fn compile_check_number(&mut self, n: NodeId, e: Edge) -> LowerResult<()> {
        let a = self.low_js_value(e)?;
        let failed = self.is_not_number(a);
        self.speculate(failed)?;
        self.set_js_value(n, a);
        Ok(())
    }

    fn compile_check_not_empty(&mut self, _n: NodeId, e: Edge) -> LowerResult<()> {
        let a = self.low_js_value(e)?;
        let failed = self.out.equal_imm(a, EMPTY_BITS as i64);
        self.speculate(failed)
    }

    fn compile_check_is_constant(&mut self, _n: NodeId, e: Edge, expected: u64) -> LowerResult<()> {
        let f = self.low_js_value(e)?;
        let failed = self.out.not_equal_imm(f, expected as i64);
        self.speculate(failed)
    }

    fn compile_force_osr_exit(&mut self, _n: NodeId) -> LowerResult<()> {
        if self.force == 0 {
            return Ok(());
        }
        let p = self.out.absolute(&crate::ssa::lower::FORCE as *const _ as usize);
        let c = self.out.load64(p);
        let c1 = self.out.add_imm(c, 1);
        self.out.store64(c1, p);
        let divisor = self.out.const_int64(self.force as i64);
        let r = self.out.proc.new_value(overture_r6::Opcode::UMod, self.out.origin(), &[c1, divisor]);
        let r = self.out.insert(r);
        let hit = self.out.is_zero64(r);
        self.speculate(hit)
    }

    fn compile_reprofile(&mut self, n: NodeId) {
        let pc = self.graph.node(n).pc;
        if self.ocb == 0 {
            return;
        }
        let index = self.exit_sites.len() as u32;
        self.exit_sites.push((pc, ExitKind::InadequateCoverage));
        let o = self.out.const_int_ptr(self.ocb);
        let i = self.out.const_int32(index as i32);
        self.call_operation(crate::ssa::reopt::ov_ssa_exit as *const () as usize, Type::Void, &[o, i]);
    }

    fn compile_check_traps(&mut self, n: NodeId) -> LowerResult<()> {
        let budget = self.budget.expect("tick budget");
        let current = self.out.get(budget);
        let next = self.out.add_imm(current, -1);
        self.out.set(budget, next);
        let expired = self.out.is_zero32(next);
        let slow_path = self.out.new_block();
        let continuation = self.out.new_block();
        self.out.branch(expired, rarely(slow_path), usually(continuation));
        self.out.append_to(slow_path);
        let pc = self.out.const_int32(-1);
        let st = self.call_helper("ov_f_tick", &[self.vm, self.exc, self.ctx, pc])?.unwrap();
        let failed = self.out.not_zero32(st);
        self.check_status(failed, n, None)?;
        let reset = self.out.const_int32(1024);
        self.out.set(budget, reset);
        self.out.jump(continuation);
        self.out.append_to(continuation);
        Ok(())
    }

    fn target_value(&mut self, param: Option<NodeId>, e: Edge) -> LowerResult<(ValueId, Option<ValueId>)> {
        let Some(p) = param else { return Ok((self.low_js_value(e)?, None)) };
        let (phi, rep) = self.phis[&p];
        let v = match rep {
            PhiRep::StrictInt52 => self.int_or_conv(e)?,
            PhiRep::Double => self.low_double(e)?,
            PhiRep::Js => self.low_js_value(e)?,
        };
        Ok((v, Some(phi)))
    }

    fn target_values(&mut self, t: &Target) -> LowerResult<Vec<(ValueId, ValueId)>> {
        let params = self.graph.block(t.block).params.clone();
        let mut out = Vec::with_capacity(t.args.len());
        for (k, e) in t.args.iter().enumerate() {
            if let (v, Some(phi)) = self.target_value(params.get(k).copied(), *e)? {
                out.push((v, phi));
            }
        }
        Ok(out)
    }

    fn weighted(&mut self, b: BlockId) -> super::output::WeightedTarget {
        let x = self.lowered_block(b);
        if self.graph.block(b).cold {
            rarely(x)
        } else {
            unsure(x)
        }
    }

    fn edge_block(&mut self, t: &Target, values: &[(ValueId, ValueId)]) -> super::output::WeightedTarget {
        let w = self.weighted(t.block);
        if values.is_empty() {
            return w;
        }
        let here = self.out.current_block();
        let edge = self.out.new_block();
        self.out.append_to(edge);
        for &(v, phi) in values {
            self.out.upsilon(v, phi);
        }
        self.out.jump(w.block);
        self.out.append_to(here);
        super::output::WeightedTarget { block: edge, frequency: w.frequency }
    }

    fn compile_terminal(&mut self, b: BlockId) -> LowerResult<()> {
        let term = self.graph.block(b).term.clone();
        match &term {
            Term::Jump(t) => {
                let values = self.target_values(t)?;
                for (v, phi) in values {
                    self.out.upsilon(v, phi);
                }
                let tb = self.lowered_block(t.block);
                self.out.jump(tb);
            }
            Term::Branch { cond, t, f } => {
                let c = self.boolify(*cond)?;
                let tv = self.target_values(t)?;
                let fv = self.target_values(f)?;
                let tw = self.edge_block(t, &tv);
                let fw = self.edge_block(f, &fv);
                self.out.branch(c, tw, fw);
            }
            Term::Return(e) => {
                let v = self.low_js_value(*e)?;
                self.gen_cleanup();
                let o = self.out.address(self.out.heaps.frame, self.out_ptr, 0);
                self.out.store64(v, o);
                let z = self.out.int32_zero();
                self.out.ret(Some(z));
            }
            Term::Throw { v, cfs } => {
                let x = self.low_js_value(*v)?;
                match cfs {
                    Some(f) => {
                        let p = self.out.address(self.out.heaps.stack, self.exc, 0);
                        self.out.store64(x, p);
                        self.terminate(*f)?;
                    }
                    None => {
                        self.gen_cleanup();
                        let o = self.out.address(self.out.heaps.frame, self.out_ptr, 0);
                        self.out.store64(x, o);
                        let one = self.out.int32_one();
                        self.out.ret(Some(one));
                    }
                }
            }
            Term::Exit(f) => self.terminate(*f)?,
            Term::None => self.out.unreachable(),
        }
        Ok(())
    }
}

#[derive(Default)]
struct ExitArguments {
    values: Vec<ValueId>,
    index: HashMap<ValueId, u32>,
}

impl ExitArguments {
    fn push(&mut self, v: ValueId) -> u32 {
        if let Some(&i) = self.index.get(&v) {
            return i;
        }
        let i = self.values.len() as u32;
        self.values.push(v);
        self.index.insert(v, i);
        i
    }

    fn argument(&mut self, v: ValueId, format: DataFormat) -> FtlExitValue {
        let i = self.push(v);
        FtlExitValue::exit_argument(ExitArgument::new(format, i))
    }
}
