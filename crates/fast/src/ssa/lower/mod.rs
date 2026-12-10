use crate::plan::Plan;
use crate::ssa::ir::*;
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{self, types, FuncRef, InstBuilder, MemFlagsData, SourceLoc, StackSlot, StackSlotData, StackSlotKind, Value};
use cranelift_frontend::{FunctionBuilder, Variable};
use overture_engine::value::{EMPTY_BITS, NULL_BITS, NUM_LIMIT, TAG_SHIFT, T_BOOL, T_STR, UNDEFINED_BITS};
use std::collections::HashMap;

const T: MemFlagsData = MemFlagsData::trusted();

pub static FORCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub struct Layout {
    pub mem_of: Vec<Option<usize>>,
    pub nmem: usize,
    pub xfer_of: Vec<Option<usize>>,
    pub nxfer: usize,
    pub max_depth: usize,
}

impl Layout {
    pub fn new(plan: &Plan) -> Layout {
        let n = plan.locals.len();
        let mut mem_of = vec![None; n];
        let mut xfer_of = vec![None; n];
        let (mut nmem, mut nxfer) = (0, 0);
        for i in 0..n {
            if plan.num_class[i] {
                xfer_of[i] = Some(nxfer);
                nxfer += 1;
            } else if !plan.env_mode {
                mem_of[i] = Some(nmem);
                nmem += 1;
            }
        }
        Layout { mem_of, nmem, xfer_of, nxfer, max_depth: plan.max_depth }
    }
}

pub struct Lower<'a, 'b> {
    pub b: FunctionBuilder<'b>,
    g: &'a Graph,
    lay: &'a Layout,
    hrefs: HashMap<&'static str, FuncRef>,
    landing: FuncRef,
    ctx_code: Option<usize>,
    vm: Value,
    ctx: Value,
    ctx0: Value,
    args: Value,
    argc: Value,
    out: Value,
    win: StackSlot,
    win_n: usize,
    exc: StackSlot,
    tmp: StackSlot,
    frame: StackSlot,
    xfer: StackSlot,
    undef_ss: StackSlot,
    gen: Option<StackSlot>,
    vals: Vec<Option<Value>>,
    bools: HashMap<NodeId, Value>,
    blocks: Vec<Option<ir::Block>>,
    budget: Variable,
    force: u64,
    srcloc: bool,
}

fn slot(b: &mut FunctionBuilder, words: usize) -> StackSlot {
    b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, (words.max(1) * 8) as u32, 3))
}

impl<'a, 'b> Lower<'a, 'b> {
    pub fn new(mut b: FunctionBuilder<'b>, g: &'a Graph, lay: &'a Layout, hrefs: HashMap<&'static str, FuncRef>, landing: FuncRef, ctx_code: Option<usize>) -> Self {
        let mut win_n = 4;
        let mut has_gen = false;
        for n in &g.nodes {
            if n.dead {
                continue;
            }
            win_n = win_n.max(n.kids.len() + 1);
            if let Kind::Generic { pops, pushes, .. } = n.kind {
                has_gen = true;
                win_n = win_n.max(pops as usize + 1).max(pushes as usize + 1);
            }
        }
        let win = slot(&mut b, win_n);
        let exc = slot(&mut b, 1);
        let tmp = slot(&mut b, 2);
        let frame = slot(&mut b, lay.nmem + lay.max_depth + 1);
        let xfer = slot(&mut b, lay.nxfer);
        let undef_ss = slot(&mut b, 1);
        let gen = if has_gen { Some(b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, overture_engine::fast::GEN_FRAME_SIZE as u32, 3))) } else { None };
        let budget = b.declare_var(types::I32);
        let dummy = Value::from_u32(0);
        let o = overture_base::options();
        Lower {
            b,
            g,
            lay,
            hrefs,
            landing,
            ctx_code,
            vm: dummy,
            ctx: dummy,
            ctx0: dummy,
            args: dummy,
            argc: dummy,
            out: dummy,
            win,
            win_n,
            exc,
            tmp,
            frame,
            xfer,
            undef_ss,
            gen,
            vals: vec![None; g.nodes.len()],
            bools: HashMap::new(),
            blocks: vec![None; g.blocks.len()],
            budget,
            force: o.ssa_force_exit as u64,
            srcloc: crate::pcmap::enabled(),
        }
    }

    fn addr(&mut self, ss: StackSlot, off: i32) -> Value {
        self.b.ins().stack_addr(types::I64, ss, off)
    }

    fn w(&mut self, i: usize) -> Value {
        let ss = self.win;
        self.addr(ss, (i * 8) as i32)
    }

    fn i32c(&mut self, v: i64) -> Value {
        self.b.ins().iconst(types::I32, v)
    }

    fn i64c(&mut self, v: i64) -> Value {
        self.b.ins().iconst(types::I64, v)
    }

    fn call(&mut self, name: &'static str, args: &[Value]) -> Option<Value> {
        let r = self.hrefs[name];
        let c = self.b.ins().call(r, args);
        self.b.inst_results(c).first().copied()
    }

    fn val(&self, e: Edge) -> Value {
        self.vals[e.node().idx()].unwrap_or_else(|| panic!("ssa: v{} has no value", e.node().0))
    }

    fn ld(&mut self, a: Value, off: i32) -> Value {
        self.b.ins().load(types::I64, T, a, off)
    }

    fn st(&mut self, v: Value, a: Value, off: i32) {
        self.b.ins().store(T, v, a, off);
    }

    fn block(&mut self, b: BlockId) -> ir::Block {
        if let Some(x) = self.blocks[b.idx()] {
            return x;
        }
        let x = self.b.create_block();
        if self.g.block(b).cold {
            self.b.set_cold_block(x);
        }
        self.blocks[b.idx()] = Some(x);
        x
    }

    fn box_bool(&mut self, c: Value) -> Value {
        let w = self.b.ins().uextend(types::I64, c);
        self.b.ins().bor_imm(w, (T_BOOL << TAG_SHIFT) as i64)
    }

    fn is_num(&mut self, v: Value) -> Value {
        self.b.ins().icmp_imm(IntCC::UnsignedLessThan, v, NUM_LIMIT as i64)
    }

    fn f(&mut self, v: Value) -> Value {
        self.b.ins().bitcast(types::F64, MemFlagsData::new(), v)
    }

    fn i(&mut self, v: Value) -> Value {
        self.b.ins().bitcast(types::I64, MemFlagsData::new(), v)
    }

    fn rc_test(&mut self, v: Value) -> Value {
        let t = self.b.ins().ushr_imm(v, TAG_SHIFT as i64);
        let d = self.b.ins().iadd_imm(t, -(T_STR as i64));
        self.b.ins().icmp_imm(IntCC::UnsignedLessThan, d, 3)
    }

    fn retain(&mut self, v: Value) {
        let c = self.rc_test(v);
        let yes = self.b.create_block();
        let cont = self.b.create_block();
        self.b.set_cold_block(yes);
        self.b.ins().brif(c, yes, &[], cont, &[]);
        self.b.switch_to_block(yes);
        let tmp = self.tmp;
        let a0 = self.addr(tmp, 0);
        let a1 = self.addr(tmp, 8);
        self.st(v, a0, 0);
        self.call("ov_f_clone", &[a1, a0]);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }

    fn release(&mut self, v: Value) {
        let c = self.rc_test(v);
        let yes = self.b.create_block();
        let cont = self.b.create_block();
        self.b.set_cold_block(yes);
        self.b.ins().brif(c, yes, &[], cont, &[]);
        self.b.switch_to_block(yes);
        let tmp = self.tmp;
        let a0 = self.addr(tmp, 0);
        self.st(v, a0, 0);
        self.call("ov_f_drop", &[a0]);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }

    fn gen_cleanup(&mut self) {
        let Some(g) = self.gen else { return };
        let a = self.addr(g, 0);
        let live = self.b.ins().load(types::I8, T, a, 0);
        let drop = self.b.create_block();
        let cont = self.b.create_block();
        self.b.ins().brif(live, drop, &[], cont, &[]);
        self.b.switch_to_block(drop);
        self.call("ov_f_gen_drop", &[a]);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }

    fn adjust(&mut self, slots: &[NodeId], held: &[NodeId]) {
        let mut counts: HashMap<NodeId, i32> = HashMap::new();
        for &n in slots {
            *counts.entry(n).or_default() += 1;
        }
        for &h in held {
            counts.entry(h).or_default();
        }
        let mut keys: Vec<NodeId> = counts.keys().copied().collect();
        keys.sort();
        for x in keys {
            if !self.g.may_rc(x) {
                continue;
            }
            let d = counts[&x] - held.contains(&x) as i32;
            let v = self.vals[x.idx()].expect("exit value");
            for _ in 0..d.max(0) {
                self.retain(v);
            }
            if d < 0 {
                self.release(v);
            }
        }
    }

    fn exit(&mut self, f: FsId, held: &[NodeId]) {
        let s = self.g.states[f.0 as usize].clone();
        let exc_node = self.g.exc;
        let slots: Vec<NodeId> = s.slots.iter().map(|e| e.node()).filter(|n| *n != exc_node).collect();
        self.adjust(&slots, held);
        let fr = self.frame;
        let fa = self.addr(fr, 0);
        let xs = self.xfer;
        let xa = self.addr(xs, 0);
        let nl = s.nlocals as usize;
        for (k, e) in s.slots.iter().enumerate() {
            let v = if e.node() == exc_node {
                let es = self.exc;
                let a = self.addr(es, 0);
                self.ld(a, 0)
            } else {
                self.val(*e)
            };
            if k < nl {
                if let Some(m) = self.lay.mem_of[k] {
                    self.st(v, fa, (m * 8) as i32);
                } else if let Some(x) = self.lay.xfer_of[k] {
                    self.st(v, xa, (x * 8) as i32);
                }
            } else {
                let off = ((self.lay.nmem + k - nl) * 8) as i32;
                self.st(v, fa, off);
            }
        }
        self.gen_cleanup();
        let pc = self.i32c(s.pc as i64);
        let (vm, ctx0, args, argc, out) = (self.vm, self.ctx0, self.args, self.argc, self.out);
        let lr = self.landing;
        let c = self.b.ins().call(lr, &[vm, ctx0, args, argc, out, fa, xa, pc]);
        let r = self.b.inst_results(c)[0];
        self.b.ins().return_(&[r]);
    }

    fn unwind(&mut self, held: &[NodeId]) {
        for &h in held {
            if self.g.may_rc(h) {
                let v = self.vals[h.idx()].expect("held value");
                self.release(v);
            }
        }
        self.gen_cleanup();
        let es = self.exc;
        let a = self.addr(es, 0);
        let e = self.ld(a, 0);
        let out = self.out;
        self.st(e, out, 0);
        let one = self.i32c(1);
        self.b.ins().return_(&[one]);
    }

    fn fail_path(&mut self, n: NodeId, cleanup: Option<(usize, usize)>) {
        let node = self.g.node(n);
        let (cfs, held) = (node.cfs, node.fail.clone());
        if let Some((s, k)) = cleanup {
            if k > 0 {
                let a = self.w(s);
                let kc = self.i32c(k as i64);
                self.call("ov_f_cleanup", &[a, kc]);
            }
        }
        match cfs {
            Some(f) => self.exit(f, &held),
            None => self.unwind(&held),
        }
    }

    fn check(&mut self, st: Value, n: NodeId, cleanup: Option<(usize, usize)>) {
        let bad = self.b.create_block();
        let cont = self.b.create_block();
        self.b.set_cold_block(bad);
        self.b.ins().brif(st, bad, &[], cont, &[]);
        self.b.switch_to_block(bad);
        self.fail_path(n, cleanup);
        self.b.switch_to_block(cont);
    }

    fn exit_if(&mut self, cond: Value, n: NodeId) {
        let node = self.g.node(n);
        let f = node.fs.expect("exit state");
        let held = node.fail.clone();
        let bad = self.b.create_block();
        let cont = self.b.create_block();
        self.b.set_cold_block(bad);
        self.b.ins().brif(cond, bad, &[], cont, &[]);
        self.b.switch_to_block(bad);
        self.exit(f, &held);
        self.b.switch_to_block(cont);
    }

    fn put(&mut self, kids: &[Edge], from: usize) {
        for (i, e) in kids.iter().enumerate() {
            let v = self.val(*e);
            let a = self.w(from + i);
            self.st(v, a, 0);
        }
    }

    fn exc_addr(&mut self) -> Value {
        let es = self.exc;
        self.addr(es, 0)
    }

    fn truthy(&mut self, v: Value) -> Value {
        let join = self.b.create_block();
        self.b.append_block_param(join, types::I8);
        let notbool = self.b.create_block();
        let numb = self.b.create_block();
        let slow = self.b.create_block();
        self.b.set_cold_block(slow);
        let tag = self.b.ins().ushr_imm(v, TAG_SHIFT as i64);
        let isb = self.b.ins().icmp_imm(IntCC::Equal, tag, T_BOOL as i64);
        let lowbit = self.b.ins().band_imm(v, 1);
        let lb = self.b.ins().ireduce(types::I8, lowbit);
        self.b.ins().brif(isb, join, &[lb.into()], notbool, &[]);
        self.b.switch_to_block(notbool);
        let isn = self.is_num(v);
        self.b.ins().brif(isn, numb, &[], slow, &[]);
        self.b.switch_to_block(numb);
        let x = self.f(v);
        let z = self.b.ins().f64const(0.0);
        let t = self.b.ins().fcmp(FloatCC::OrderedNotEqual, x, z);
        self.b.ins().jump(join, &[t.into()]);
        self.b.switch_to_block(slow);
        let tmp = self.tmp;
        let a = self.addr(tmp, 0);
        self.st(v, a, 0);
        let r = self.call("ov_f_truthy_ref", &[a]).unwrap();
        let t = self.b.ins().icmp_imm(IntCC::NotEqual, r, 0);
        self.b.ins().jump(join, &[t.into()]);
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    fn fop(&mut self, c: u8, x: Value, y: Value) -> Value {
        match c {
            0 => self.b.ins().fadd(x, y),
            1 => self.b.ins().fsub(x, y),
            2 => self.b.ins().fmul(x, y),
            3 => self.b.ins().fdiv(x, y),
            _ => {
                let code = self.i32c(if c == 5 { 25 } else { c as i64 });
                self.call("ov_f_numop", &[code, x, y]).unwrap()
            }
        }
    }

    fn cond_of(&mut self, e: Edge) -> Value {
        if let Some(v) = self.bools.get(&e.node()) {
            return *v;
        }
        let v = self.val(e);
        let t = self.g.ty(e.node());
        if t.within(SpecType::BOOL) && !t.is_none() {
            let lowbit = self.b.ins().band_imm(v, 1);
            return self.b.ins().ireduce(types::I8, lowbit);
        }
        if t.within(SpecType::NUMBER) && !t.is_none() {
            let x = self.f(v);
            let z = self.b.ins().f64const(0.0);
            return self.b.ins().fcmp(FloatCC::OrderedNotEqual, x, z);
        }
        self.truthy(v)
    }

    fn fcc(c: u8) -> FloatCC {
        match c {
            0 | 2 => FloatCC::Equal,
            1 | 3 => FloatCC::NotEqual,
            4 => FloatCC::LessThan,
            5 => FloatCC::LessThanOrEqual,
            6 => FloatCC::GreaterThan,
            _ => FloatCC::GreaterThanOrEqual,
        }
    }

    fn node(&mut self, n: NodeId) {
        let node = self.g.node(n).clone();
        if self.srcloc {
            self.b.set_srcloc(SourceLoc::new(node.pc));
        }
        let (vm, ctx) = (self.vm, self.ctx);
        let res: Option<Value> = match &node.kind {
            Kind::Const(bits) => Some(self.i64c(*bits as i64)),
            Kind::Arg(i) => {
                let inr = self.b.ins().icmp_imm(IntCC::UnsignedGreaterThan, self.argc, *i as i64);
                let p = self.b.ins().iadd_imm(self.args, (*i as i64) * 8);
                let us = self.undef_ss;
                let u = self.addr(us, 0);
                let a = self.b.ins().select(inr, p, u);
                Some(self.ld(a, 0))
            }
            Kind::Param | Kind::ExcValue => None,
            Kind::Special(k) => {
                let kc = self.i32c(*k as i64);
                let d = self.w(0);
                let e = self.exc_addr();
                let st = self.call("ov_f_special", &[vm, ctx, kc, d, e]).unwrap();
                self.check(st, n, None);
                let d = self.w(0);
                Some(self.ld(d, 0))
            }
            Kind::LoadThis => {
                let d = self.w(0);
                self.call("ov_f_loadthis", &[vm, d]);
                Some(self.ld(d, 0))
            }
            Kind::Str(i) => {
                let d = self.w(0);
                let ic = self.i32c(*i as i64);
                self.call("ov_f_str", &[ctx, ic, d]);
                Some(self.ld(d, 0))
            }
            Kind::Closure(i) => {
                let d = self.w(0);
                let ic = self.i32c(*i as i64);
                self.call("ov_f_closure_plain", &[vm, ctx, ic, d]);
                Some(self.ld(d, 0))
            }
            Kind::NewObject(cap) => {
                let d = self.w(0);
                let ic = self.i32c(*cap as i64);
                self.call("ov_f_newobject", &[vm, d, ic]);
                Some(self.ld(d, 0))
            }
            Kind::NewArray => {
                let d = self.w(0);
                self.call("ov_f_newarray", &[vm, d]);
                Some(self.ld(d, 0))
            }
            Kind::NumBinop(c) => {
                let (a, b) = (self.val(node.kids[0]), self.val(node.kids[1]));
                let (x, y) = (self.f(a), self.f(b));
                let r = self.fop(*c, x, y);
                Some(self.i(r))
            }
            Kind::Binop(c) => {
                let (a, b) = (self.val(node.kids[0]), self.val(node.kids[1]));
                let join = self.b.create_block();
                self.b.append_block_param(join, types::I64);
                let slow = self.b.create_block();
                if *c <= 3 {
                    let fast = self.b.create_block();
                    let na = self.is_num(a);
                    let nb = self.is_num(b);
                    let both = self.b.ins().band(na, nb);
                    self.b.ins().brif(both, fast, &[], slow, &[]);
                    self.b.switch_to_block(fast);
                    let (x, y) = (self.f(a), self.f(b));
                    let r = self.fop(*c, x, y);
                    let r = self.i(r);
                    self.b.ins().jump(join, &[r.into()]);
                } else {
                    self.b.ins().jump(slow, &[]);
                }
                self.b.switch_to_block(slow);
                self.put(&node.kids, 0);
                let (w0, w1, w2) = (self.w(0), self.w(1), self.w(2));
                let e = self.exc_addr();
                let cc = self.i32c(*c as i64);
                let st = self.call("ov_f_binop", &[vm, cc, w0, w1, w2, e]).unwrap();
                self.check(st, n, Some((0, 2)));
                let w2 = self.w(2);
                let r = self.ld(w2, 0);
                self.b.ins().jump(join, &[r.into()]);
                self.b.switch_to_block(join);
                Some(self.b.block_params(join)[0])
            }
            Kind::NumCmp(c) => {
                let (a, b) = (self.val(node.kids[0]), self.val(node.kids[1]));
                let (x, y) = (self.f(a), self.f(b));
                let t = self.b.ins().fcmp(Self::fcc(*c), x, y);
                self.bools.insert(n, t);
                Some(self.box_bool(t))
            }
            Kind::Cmp(c) => {
                let (a, b) = (self.val(node.kids[0]), self.val(node.kids[1]));
                let join = self.b.create_block();
                self.b.append_block_param(join, types::I8);
                let slow = self.b.create_block();
                let fast = self.b.create_block();
                let na = self.is_num(a);
                let nb = self.is_num(b);
                let both = self.b.ins().band(na, nb);
                self.b.ins().brif(both, fast, &[], slow, &[]);
                self.b.switch_to_block(fast);
                let (x, y) = (self.f(a), self.f(b));
                let t = self.b.ins().fcmp(Self::fcc(*c), x, y);
                self.b.ins().jump(join, &[t.into()]);
                self.b.switch_to_block(slow);
                self.put(&node.kids, 0);
                let (w0, w1) = (self.w(0), self.w(1));
                let e = self.exc_addr();
                let cc = self.i32c(*c as i64);
                let r = self.call("ov_f_cmp", &[vm, cc, w0, w1, e]).unwrap();
                let bad = self.b.ins().icmp_imm(IntCC::Equal, r, 2);
                self.check(bad, n, Some((0, 2)));
                let t = self.b.ins().icmp_imm(IntCC::NotEqual, r, 0);
                self.b.ins().jump(join, &[t.into()]);
                self.b.switch_to_block(join);
                let t = self.b.block_params(join)[0];
                self.bools.insert(n, t);
                Some(self.box_bool(t))
            }
            Kind::Unop(c) => {
                self.put(&node.kids, 0);
                let w0 = self.w(0);
                let e = self.exc_addr();
                let cc = self.i32c(*c as i64);
                let st = self.call("ov_f_unop", &[vm, cc, w0, e]).unwrap();
                self.check(st, n, Some((0, 1)));
                let w0 = self.w(0);
                Some(self.ld(w0, 0))
            }
            Kind::Not => {
                let t = self.cond_of(node.kids[0]);
                let nt = self.b.ins().bxor_imm(t, 1);
                self.bools.insert(n, nt);
                Some(self.box_bool(nt))
            }
            Kind::Truthy => Some(self.cond_of(node.kids[0])),
            Kind::IsNullish => {
                let a = self.val(node.kids[0]);
                let u = self.b.ins().icmp_imm(IntCC::Equal, a, UNDEFINED_BITS as i64);
                let l = self.b.ins().icmp_imm(IntCC::Equal, a, NULL_BITS as i64);
                Some(self.b.ins().bor(u, l))
            }
            Kind::IsUndef => {
                let a = self.val(node.kids[0]);
                Some(self.b.ins().icmp_imm(IntCC::Equal, a, UNDEFINED_BITS as i64))
            }
            Kind::GuardCode(want) => {
                let a = self.val(node.kids[0]);
                let tmp = self.tmp;
                let t = self.addr(tmp, 0);
                self.st(a, t, 0);
                let wv = self.i64c(*want as i64);
                let r = self.call("ov_f_guardcode", &[vm, t, wv]).unwrap();
                Some(self.b.ins().icmp_imm(IntCC::NotEqual, r, 0))
            }
            Kind::GuardProp(idx) => {
                let a = self.val(node.kids[0]);
                let tmp = self.tmp;
                let t = self.addr(tmp, 0);
                self.st(a, t, 0);
                let ic = self.i32c(*idx as i64);
                let r = self.call("ov_f_guardprop", &[vm, ctx, ic, t]).unwrap();
                Some(self.b.ins().icmp_imm(IntCC::NotEqual, r, 0))
            }
            Kind::GetGlobal { idx, site } => {
                let d = self.w(0);
                let e = self.exc_addr();
                let ic = self.i32c(*idx as i64);
                let s = self.i64c(*site as i64);
                let st = self.call("ov_f_getglobal_cached", &[vm, ctx, ic, d, e, s]).unwrap();
                self.check(st, n, None);
                let d = self.w(0);
                Some(self.ld(d, 0))
            }
            Kind::SetGlobal(idx) => {
                self.put(&node.kids, 0);
                let d = self.w(0);
                let e = self.exc_addr();
                let ic = self.i32c(*idx as i64);
                let st = self.call("ov_f_setglobal", &[vm, ctx, ic, d, e]).unwrap();
                self.check(st, n, Some((0, 1)));
                None
            }
            Kind::GetProp { idx, site } | Kind::SetProp { idx, site } | Kind::InitProp { idx, site } => {
                self.put(&node.kids, 0);
                let d = self.w(0);
                let e = self.exc_addr();
                let ic = self.i32c(*idx as i64);
                let s = self.i64c(*site as i64);
                let name = match node.kind {
                    Kind::GetProp { .. } => "ov_f_getprop_ic",
                    Kind::SetProp { .. } => "ov_f_setprop_ic",
                    _ => "ov_f_initprop_ic",
                };
                let st = self.call(name, &[vm, ctx, ic, d, e, s]).unwrap();
                let cl = if matches!(node.kind, Kind::InitProp { .. }) { (1, 1) } else { (0, node.kids.len()) };
                self.check(st, n, Some(cl));
                if matches!(node.kind, Kind::InitProp { .. }) {
                    None
                } else {
                    let d = self.w(0);
                    Some(self.ld(d, 0))
                }
            }
            Kind::GetElem | Kind::SetElem => {
                self.put(&node.kids, 0);
                let d = self.w(0);
                let e = self.exc_addr();
                let st = if matches!(node.kind, Kind::GetElem) {
                    self.call("ov_f_getelem_ic", &[vm, d, e]).unwrap()
                } else {
                    self.call("ov_f_setelem_ic", &[vm, ctx, d, e]).unwrap()
                };
                self.check(st, n, Some((0, node.kids.len())));
                let d = self.w(0);
                Some(self.ld(d, 0))
            }
            Kind::ArrayPush => {
                self.put(&node.kids, 0);
                let d = self.w(0);
                self.call("ov_f_arraypush", &[vm, d]);
                None
            }
            Kind::Call { argc, site } => {
                self.put(&node.kids, 0);
                let d = self.w(0);
                let e = self.exc_addr();
                let ac = self.i32c(*argc as i64);
                let s = self.i64c(*site as i64);
                let st = self.call("ov_f_call_cached", &[vm, ac, d, e, s]).unwrap();
                self.check(st, n, Some((0, node.kids.len())));
                let d = self.w(0);
                Some(self.ld(d, 0))
            }
            Kind::New(argc) => {
                self.put(&node.kids, 0);
                let d = self.w(0);
                let e = self.exc_addr();
                let ac = self.i32c(*argc as i64);
                let st = self.call("ov_f_new", &[vm, ac, d, e]).unwrap();
                self.check(st, n, Some((0, node.kids.len())));
                let d = self.w(0);
                Some(self.ld(d, 0))
            }
            Kind::GetOuter(h, s) => {
                let d = self.w(0);
                let e = self.exc_addr();
                let (hc, sc) = (self.i32c(*h as i64), self.i32c(*s as i64));
                let st = self.call("ov_f_getouter", &[vm, ctx, hc, sc, d, e]).unwrap();
                self.check(st, n, None);
                let d = self.w(0);
                Some(self.ld(d, 0))
            }
            Kind::SetOuter(h, s) => {
                self.put(&node.kids, 0);
                let d = self.w(0);
                let e = self.exc_addr();
                let (hc, sc) = (self.i32c(*h as i64), self.i32c(*s as i64));
                let st = self.call("ov_f_setouter", &[vm, ctx, hc, sc, d, e]).unwrap();
                self.check(st, n, Some((0, 1)));
                None
            }
            Kind::Generic { pc, pops, pushes } => {
                self.put(&node.kids, 0);
                let g = self.gen.expect("generic frame");
                let gf = self.addr(g, 0);
                let base = self.w(0);
                let d = self.i32c(*pops as i64);
                let cap = self.i32c(self.win_n as i64);
                let p = self.i32c(*pc as i64);
                let e = self.exc_addr();
                let st = self.call("ov_f_op", &[vm, ctx, gf, base, d, cap, p, e]).unwrap();
                let wn = self.win_n;
                self.check(st, n, Some((0, wn)));
                let mut outs = Vec::new();
                for i in 0..*pushes as usize {
                    let a = self.w(i);
                    outs.push(self.ld(a, 0));
                }
                if *pushes == 1 {
                    Some(outs[0])
                } else {
                    for (k, &m) in self.g.block(node.block).insts.iter().enumerate() {
                        let _ = k;
                        if let Kind::Proj(i) = self.g.kind(m) {
                            if self.g.node(m).kids[0].node() == n {
                                self.vals[m.idx()] = Some(outs[*i as usize]);
                            }
                        }
                    }
                    None
                }
            }
            Kind::Proj(_) => self.vals[n.idx()],
            Kind::CheckNum => {
                let a = self.val(node.kids[0]);
                let bad = self.b.ins().icmp_imm(IntCC::UnsignedGreaterThanOrEqual, a, NUM_LIMIT as i64);
                self.exit_if(bad, n);
                Some(a)
            }
            Kind::CheckNotEmpty => {
                let a = self.val(node.kids[0]);
                let bad = self.b.ins().icmp_imm(IntCC::Equal, a, EMPTY_BITS as i64);
                self.exit_if(bad, n);
                None
            }
            Kind::ForcePoint => {
                if self.force > 0 {
                    let addr = self.i64c(&FORCE as *const _ as i64);
                    let c = self.b.ins().load(types::I64, T, addr, 0);
                    let c1 = self.b.ins().iadd_imm(c, 1);
                    self.b.ins().store(T, c1, addr, 0);
                    let r = self.b.ins().urem_imm(c1, self.force as i64);
                    let hit = self.b.ins().icmp_imm(IntCC::Equal, r, 0);
                    self.exit_if(hit, n);
                }
                None
            }
            Kind::Retain => {
                let a = self.val(node.kids[0]);
                self.retain(a);
                None
            }
            Kind::Release => {
                let a = self.val(node.kids[0]);
                self.release(a);
                None
            }
            Kind::Tick => {
                let bud = self.b.use_var(self.budget);
                let nb = self.b.ins().iadd_imm(bud, -1);
                self.b.def_var(self.budget, nb);
                let z = self.b.ins().icmp_imm(IntCC::Equal, nb, 0);
                let tb = self.b.create_block();
                let cont = self.b.create_block();
                self.b.set_cold_block(tb);
                self.b.ins().brif(z, tb, &[], cont, &[]);
                self.b.switch_to_block(tb);
                let e = self.exc_addr();
                let p = self.i32c(-1);
                let st = self.call("ov_f_tick", &[vm, e, ctx, p]).unwrap();
                self.check(st, n, None);
                let r = self.i32c(1024);
                self.b.def_var(self.budget, r);
                self.b.ins().jump(cont, &[]);
                self.b.switch_to_block(cont);
                None
            }
        };
        if let Some(v) = res {
            self.vals[n.idx()] = Some(v);
        }
    }

    fn term(&mut self, b: BlockId) {
        let blk = self.g.block(b).clone();
        match &blk.term {
            Term::Jump(t) => {
                let args: Vec<ir::BlockArg> = t.args.iter().map(|e| self.val(*e).into()).collect();
                let tb = self.block(t.block);
                self.b.ins().jump(tb, &args);
            }
            Term::Branch { cond, t, f } => {
                let c = self.val(*cond);
                let ta: Vec<ir::BlockArg> = t.args.iter().map(|e| self.val(*e).into()).collect();
                let fa: Vec<ir::BlockArg> = f.args.iter().map(|e| self.val(*e).into()).collect();
                let tb = self.block(t.block);
                let fb = self.block(f.block);
                self.b.ins().brif(c, tb, &ta, fb, &fa);
            }
            Term::Return(e) => {
                let v = self.val(*e);
                let out = self.out;
                self.st(v, out, 0);
                self.gen_cleanup();
                let z = self.i32c(0);
                self.b.ins().return_(&[z]);
            }
            Term::Throw { v, cfs } => {
                let x = self.val(*v);
                match cfs {
                    Some(f) => {
                        let a = self.exc_addr();
                        self.st(x, a, 0);
                        self.exit(*f, &blk.fail);
                    }
                    None => {
                        for &h in &blk.fail {
                            let hv = self.vals[h.idx()].unwrap();
                            self.release(hv);
                        }
                        let out = self.out;
                        self.st(x, out, 0);
                        self.gen_cleanup();
                        let one = self.i32c(1);
                        self.b.ins().return_(&[one]);
                    }
                }
            }
            Term::Exit(f) => {
                self.exit(*f, &blk.fail);
            }
            Term::None => {
                self.b.ins().trap(ir::TrapCode::unwrap_user(7));
            }
        }
    }

    pub fn run(&mut self) {
        let entry = self.b.create_block();
        self.b.append_block_params_for_function_params(entry);
        self.b.switch_to_block(entry);
        let p = self.b.block_params(entry).to_vec();
        self.vm = p[0];
        self.ctx = p[1];
        self.ctx0 = p[1];
        self.args = p[2];
        self.argc = p[3];
        self.out = p[4];
        if let Some(cp) = self.ctx_code {
            let rs = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 40, 3));
            let nc = self.b.ins().stack_addr(types::I64, rs, 0);
            for off in [8, 16, 24, 32] {
                let w = self.b.ins().load(types::I64, T, self.ctx, off);
                self.b.ins().store(T, w, nc, off);
            }
            let cpv = self.b.ins().iconst(types::I64, cp as i64);
            self.b.ins().store(T, cpv, nc, 0);
            self.ctx = nc;
        }
        let us = self.undef_ss;
        let ua = self.addr(us, 0);
        let uv = self.i64c(UNDEFINED_BITS as i64);
        self.st(uv, ua, 0);
        if let Some(g) = self.gen {
            let a = self.addr(g, 0);
            let z = self.b.ins().iconst(types::I8, 0);
            self.b.ins().store(T, z, a, 0);
        }
        let bud = self.i32c(1024);
        self.b.def_var(self.budget, bud);
        self.blocks[self.g.entry.idx()] = Some(entry);
        let order = self.g.rpo();
        for (k, &bid) in order.iter().enumerate() {
            let cb = self.block(bid);
            if k > 0 {
                self.b.switch_to_block(cb);
                let params = self.g.block(bid).params.clone();
                for p in params {
                    let v = self.b.append_block_param(cb, types::I64);
                    self.vals[p.idx()] = Some(v);
                }
            }
            let insts = self.g.block(bid).insts.clone();
            for n in insts {
                self.node(n);
            }
            self.term(bid);
        }
        self.b.seal_all_blocks();
    }
}
