use super::osr_exit::{DataFormat, ExitArgument, ExitDest, ExitValue, OsrExitDescriptor};
use super::{Emitter, Opd};
use crate::r6emit::cl::ir::condcodes::IntCC;
use crate::r6emit::cl::ir::{types, InstBuilder, Value};
use crate::ssa::exit_profile::{ExitKind, QueryableExitProfile};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

pub(super) struct ExitState {
    pub on: bool,
    pub arith: bool,
    pub profile: QueryableExitProfile,
    pub sites: Option<crate::SiteAddrs>,
    pub flag: usize,
    pub cell: Arc<AtomicUsize>,
    pub pcs: Vec<usize>,
    pub count: usize,
    pub i32s: overture_air::fx::HashSet<Value>,
}

impl Default for ExitState {
    fn default() -> ExitState {
        ExitState {
            on: false,
            arith: false,
            profile: QueryableExitProfile::default(),
            sites: None,
            flag: 0,
            cell: Arc::new(AtomicUsize::new(0)),
            pcs: Vec::new(),
            count: 0,
            i32s: Default::default(),
        }
    }
}

impl<'a, 'b> Emitter<'a, 'b> {
    pub fn enable_osr_exits(&mut self, sites: &crate::SiteAddrs) {
        let o = overture_base::options();
        if !o.r6_osr_exits || self.env_mode || self.resumable || self.num_arity.is_some() || self.compact || self.compact_mask.is_some() || self.pure_self.is_some() {
            return;
        }
        let owner = self.code as *const overture_engine::bytecode::FuncCode as usize;
        self.exits.on = true;
        self.exits.arith = o.r6_check_arith;
        self.exits.profile = QueryableExitProfile::initialize(owner);
        self.exits.sites = Some(sites.clone());
        self.exits.flag = sites.flag;
    }

    pub(super) fn exit_xfer_offset(&self) -> usize {
        self.total * super::VSZ as usize
    }

    fn exit_state(&mut self, resume: usize, clone: Option<(usize, Value)>) -> Option<(Vec<Value>, Vec<(ExitDest, ExitValue)>, Option<ExitArgument>)> {
        if self.stack.iter().enumerate().any(|(k, o)| matches!(o, Opd::Ref(..)) && clone.is_none_or(|c| c.0 != k)) {
            return None;
        }
        if clone.is_some_and(|c| c.0 >= self.stack.len()) {
            return None;
        }
        let mut live = Vec::new();
        let base = self.addr(0);
        live.push(base);
        live.extend([self.vm, self.ctx, self.args, self.argc, self.out]);
        let gen = match self.gen_ss {
            Some(g) => {
                let a = self.b.ins().stack_addr(types::I64, g, 0);
                live.push(a);
                Some(ExitArgument::new(DataFormat::JS, 6))
            }
            None => None,
        };
        let mut values = Vec::new();
        let arg = |live: &mut Vec<Value>, v: Value, f: DataFormat| {
            live.push(v);
            ExitValue::exit_argument(ExitArgument::new(f, (live.len() - 1) as u32))
        };
        for i in 0..self.stack.len() {
            let dest = ExitDest::Frame((self.stack_base + i) as u32);
            if let Some((_, src)) = clone.filter(|c| c.0 == i) {
                live.push(src);
                values.push((dest, ExitValue::Clone(ExitArgument::new(DataFormat::JS, (live.len() - 1) as u32))));
                continue;
            }
            match self.stack[i] {
                Opd::Mem | Opd::Ref(..) => {}
                Opd::Num(x) => values.push((dest, arg(&mut live, x, DataFormat::Double))),
                Opd::Int(x) => values.push((dest, arg(&mut live, x, DataFormat::Int52))),
                Opd::Bool(x) => values.push((dest, arg(&mut live, x, DataFormat::Boolean))),
            }
        }
        let ints = self.has_ints && self.spec;
        let osr_list = self.osr_list.clone();
        for l in 0..self.plan.locals.len() {
            let is_live = self.plan.live_at(resume, l);
            if self.plan.num_class[l] {
                let k = osr_list.iter().position(|x| *x == l)?;
                let dest = ExitDest::Xfer(k as u32);
                let iv = self.ivar.get(l).copied().flatten().filter(|_| ints && is_live);
                if let Some(iv) = iv {
                    let x = self.b.use_var(iv);
                    values.push((dest, arg(&mut live, x, DataFormat::Int52)));
                } else if let Some(v) = self.var_of[l] {
                    let x = self.b.use_var(v);
                    values.push((dest, arg(&mut live, x, DataFormat::Double)));
                } else {
                    values.push((dest, ExitValue::constant(0f64.to_bits(), DataFormat::Double)));
                }
                continue;
            }
            if !is_live || self.da.is_empty() || !self.plan.spec || !self.plan.spec_class[l] || self.da[l / 64] >> (l % 64) & 1 == 0 {
                continue;
            }
            let (Some(v), Some(m)) = (self.var_of[l], self.mem_of[l]) else { continue };
            let dest = ExitDest::Frame(m as u32);
            if let Some(iv) = self.ivar.get(l).copied().flatten().filter(|_| ints) {
                let x = self.b.use_var(iv);
                values.push((dest, arg(&mut live, x, DataFormat::Int52)));
            } else {
                let x = self.b.use_var(v);
                values.push((dest, arg(&mut live, x, DataFormat::Double)));
            }
        }
        Some((live, values, gen))
    }

    fn exit_descriptor(&mut self, resume: usize, kind: ExitKind, set_flag: bool, values: Vec<(ExitDest, ExitValue)>, gen: Option<ExitArgument>) -> Arc<OsrExitDescriptor> {
        let env = [1, 2, 3, 4, 5].map(|i| ExitArgument::new(DataFormat::JS, i));
        self.exits.pcs.push(resume);
        self.exits.count += 1;
        Arc::new(OsrExitDescriptor {
            pc: resume as u32,
            kind,
            owner: self.code as *const overture_engine::bytecode::FuncCode as usize,
            values,
            frame: ExitArgument::new(DataFormat::JS, 0),
            env,
            gen,
            xfer_offset: self.exit_xfer_offset() as u32,
            cell: self.exits.cell.clone(),
            flag: self.exits.flag,
            set_flag,
            count: AtomicU32::new(0),
            extra: Default::default(),
        })
    }

    fn exit_allowed(&self, resume: usize, kind: ExitKind) -> bool {
        self.exits.on && self.spec && !self.in_select && resume < self.code.ops.len() && self.plan.depth[resume] >= 0 && !self.exits.profile.has_exit_site_at(resume as u32, kind)
    }

    pub(super) fn exit_guard(&mut self, ok: Value, resume: usize, kind: ExitKind, set_flag: bool) -> bool {
        self.exit_guard_with(ok, resume, kind, set_flag, None)
    }

    pub(super) fn exit_guard_clone(&mut self, ok: Value, resume: usize, kind: ExitKind, dst: usize, src: Value) -> bool {
        self.exit_guard_with(ok, resume, kind, false, Some((dst, src)))
    }

    fn exit_guard_with(&mut self, ok: Value, resume: usize, kind: ExitKind, set_flag: bool, clone: Option<(usize, Value)>) -> bool {
        if !self.exit_allowed(resume, kind) {
            return false;
        }
        let Some((live, values, gen)) = self.exit_state(resume, clone) else { return false };
        let desc = self.exit_descriptor(resume, kind, set_flag, values, gen);
        let fail = self.b.ins().icmp_imm(IntCC::Equal, ok, 0);
        let g = desc.generator();
        self.regs.exits.insert(super::regs::gen_key(&g), desc.clone());
        self.b.check_exit(fail, &live, g);
        true
    }

    pub(super) fn known_i32(&self, v: Value) -> bool {
        self.exits.i32s.contains(&v)
    }

    pub(super) fn note_i32(&mut self, v: Value) {
        if self.exits.on {
            self.exits.i32s.insert(v);
        }
    }

    pub(super) fn check_arith_i32(&mut self, op: overture_r6::Opcode, a: Value, b: Value, resume: usize) -> Option<Value> {
        if !self.exits.arith || !self.known_i32(a) || !self.known_i32(b) || !self.exit_allowed(resume, ExitKind::Overflow) {
            return None;
        }
        let (live, values, gen) = self.exit_state(resume, None)?;
        let desc = self.exit_descriptor(resume, ExitKind::Overflow, false, values, gen);
        let x = self.b.ins().ireduce(types::I32, a);
        let y = self.b.ins().ireduce(types::I32, b);
        let g = desc.generator();
        self.regs.exits.insert(super::regs::gen_key(&g), desc.clone());
        let r = self.b.check_arith(op, x, y, &live, g);
        let r64 = self.b.ins().sextend(types::I64, r);
        self.note_i32(r64);
        Some(r64)
    }

    pub(super) fn finish_osr_exits(&mut self) {
        if self.exits.count == 0 {
            return;
        }
        let Some(sites) = self.exits.sites.take() else { return };
        let fc = self.code as *const overture_engine::bytecode::FuncCode as usize;
        let key = crate::ssa::land::Key { fc, num: self.plan.num_class.clone(), env: self.plan.env_mode };
        let pcs = std::mem::take(&mut self.exits.pcs);
        let cell = crate::ssa::land::cell(fc, fc, sites, pcs, key);
        self.exits.cell.store(cell as usize, Ordering::Release);
    }
}
