use super::cl::{Syms, SYM_SPACE};
use anyhow::{anyhow, Result};
use overture_air::code::Code;
use overture_air::generate::PipelineOptions;
use overture_air::generation_context::GenerationContext;
use overture_air::masm::{label_to_asm, Label, Linker, MacroAssembler as AirMasm, RelocationKind, Symbol, TrustedImm32};
use overture_air::masm_impl::label_from_air;
use overture_air::reg::{RegisterAtOffsetList, FRAME_POINTER_REGISTER, STACK_POINTER_REGISTER};
use overture_assembler::executable::ExecutableMemory;
use overture_assembler::link_buffer::{LinkBuffer, LinkableMacroAssembler};
pub use overture_assembler::relocation::ObjectRelocationKind;
use overture_r6::insertion_set::InsertionSet;
use overture_r6::procedure::Policy;
use overture_r6::relocatable::{DirectCallee, RelocationLowering, RuntimeFunction, RUNTIME_FUNCTION_SPACE};
use overture_r6::stackmap::{StackmapGenerationParams, StackmapGenerator};
use overture_r6::value_rep::{ValueRep, ValueRepKind};
use overture_r6::{Effects, Opcode, Procedure, Type as BType, ValueId};
use overture_air::fx::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    Jit,
    Object,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RelocTarget {
    Name(u32),
    Data(u32),
}

#[derive(Clone, Debug, Default)]
pub struct Save {
    pub gpr: bool,
    pub reg: u8,
    pub fp_offset: i32,
    pub wide: bool,
    pub pushed: bool,
    pub end: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Epilogue {
    pub begin: u32,
    pub end: Option<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub push_end: u32,
    pub set_end: u32,
    pub alloc_end: u32,
    pub size: u32,
    pub saves: Vec<Save>,
    pub epilogues: Vec<Epilogue>,
}

struct Marks {
    push: Label,
    set: Label,
    alloc: Label,
    size: u32,
    saves: Vec<(bool, u8, i32, bool, bool, Label)>,
}

fn save_of(r: &overture_air::reg::RegisterAtOffset) -> (bool, u8, i32, bool) {
    let reg = r.reg();
    let (gpr, idx) = if reg.is_gpr() { (true, reg.gpr().0) } else { (false, reg.fpr().0) };
    (gpr, idx, r.offset() as i32, overture_air::width::bytes_for_width(r.width()) >= 16)
}

#[derive(Default)]
struct Shared {
    tables: Vec<(Label, u32)>,
    data: Vec<(u32, Vec<u8>)>,
}

pub struct ObjReloc {
    pub offset: u32,
    pub target: RelocTarget,
    pub addend: i64,
    pub kind: ObjectRelocationKind,
}

pub struct ObjLocal {
    pub offset: u32,
    pub target: u32,
    pub kind: ObjectRelocationKind,
}

pub struct ObjCode {
    pub bytes: Vec<u8>,
    pub relocs: Vec<ObjReloc>,
    pub locals: Vec<ObjLocal>,
    pub data: Vec<(u32, Vec<u8>)>,
    pub names: Vec<String>,
    pub frame: Option<Frame>,
    pub rows: Vec<(u32, u32)>,
}

pub struct JitCode {
    pub start: usize,
    pub size: usize,
    pub rows: Vec<(u32, u32)>,
}

pub(crate) fn jit_symbols() -> &'static HashMap<&'static str, usize> {
    static S: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();
    S.get_or_init(|| {
        let mut m: HashMap<&'static str, usize> = overture_engine::aot::helper_symbols().into_iter().collect();
        m.extend(super::rt::symbols());
        m
    })
}

struct Lowering {
    target: Target,
    syms: Arc<Mutex<Syms>>,
    shared: Arc<Mutex<Shared>>,
}

impl RelocationLowering for Lowering {
    fn direct_callee(&self, proc: &Procedure, rel: ValueId) -> Option<DirectCallee> {
        if !matches!(self.target, Target::Object) {
            return None;
        }
        let (sym, addend) = proc.value(rel).relocation();
        let name = match sym.space {
            RUNTIME_FUNCTION_SPACE => self.syms.lock().ok()?.intern(super::rt::runtime_symbol(RuntimeFunction::from_index(sym.index)?)?),
            SYM_SPACE => sym.index,
            _ => return None,
        };
        Some(DirectCallee { symbol: encode_symbol(RelocTarget::Name(name)), addend })
    }

    fn lower(&self, proc: &mut Procedure, ins: &mut InsertionSet, index: usize, rel: ValueId) -> Option<ValueId> {
        let (sym, addend) = proc.value(rel).relocation();
        let origin = proc.value(rel).origin;
        let target = match sym.space {
            RUNTIME_FUNCTION_SPACE => {
                let f = RuntimeFunction::from_index(sym.index)?;
                match self.target {
                    Target::Jit => return Some(opaque(proc, ins, index, origin, super::rt::runtime_address(f)? as i64 + addend)),
                    Target::Object => RelocTarget::Name(self.syms.lock().ok()?.intern(super::rt::runtime_symbol(f)?)),
                }
            }
            1 => {
                let bytes = proc.data_sections().get(sym.index as usize)?.data.clone();
                match self.target {
                    Target::Jit => {
                        let words = bytes.len().div_ceil(16).max(1);
                        let mut v: Vec<u128> = vec![0; words];
                        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), v.as_mut_ptr() as *mut u8, bytes.len()) };
                        let leaked: &'static mut [u128] = Box::leak(v.into_boxed_slice());
                        return Some(opaque(proc, ins, index, origin, leaked.as_ptr() as i64 + addend));
                    }
                    Target::Object => {
                        self.shared.lock().ok()?.data.push((sym.index, bytes));
                        RelocTarget::Data(sym.index)
                    }
                }
            }
            SYM_SPACE => match self.target {
                Target::Jit => {
                    let name = self.syms.lock().ok()?.names.get(sym.index as usize)?.clone();
                    let addr = *jit_symbols().get(name.as_str())?;
                    return Some(opaque(proc, ins, index, origin, addr as i64 + addend));
                }
                Target::Object => RelocTarget::Name(sym.index),
            },
            space if space == JUMP_TABLE_SPACE => {
                let table = sym.index;
                let shared = self.shared.clone();
                let g: StackmapGenerator = Arc::new(move |jit: &mut dyn AirMasm, params: &mut StackmapGenerationParams<'_>| {
                    let r = params.get(0).get_reg().to_air().gpr();
                    let site = if cfg!(target_arch = "aarch64") { jit.move_pc_relative_address_far(r) } else { jit.move_pc_relative_address(r) };
                    if let Ok(mut s) = shared.lock() {
                        s.tables.push((site, table));
                    }
                });
                return address_patchpoint(proc, ins, index, origin, g);
            }
            _ => return None,
        };
        let symbol = encode_symbol(target);
        let g: StackmapGenerator = Arc::new(move |jit: &mut dyn AirMasm, params: &mut StackmapGenerationParams<'_>| {
            let r = params.get(0).get_reg().to_air().gpr();
            let site = label_to_asm(jit.move_pc_relative_address_far(r));
            jit.add_link_task(Arc::new(move |linker: &mut dyn Linker| {
                linker.link_relocation_to_symbol(site, RelocationKind::AddressFar, symbol, addend);
            }));
        });
        address_patchpoint(proc, ins, index, origin, g)
    }
}

pub(crate) fn symbol_address_into(jit: &mut dyn AirMasm, syms: &Arc<Mutex<Syms>>, sym: u32, dest: overture_air::reg::GPRReg) -> bool {
    let (is_jit, name) = match syms.lock() {
        Ok(s) => (s.jit, s.names.get(sym as usize).cloned()),
        Err(_) => return false,
    };
    if is_jit {
        let Some(addr) = name.and_then(|n| jit_symbols().get(n.as_str()).copied()) else { return false };
        jit.move_imm_ptr(overture_air::masm::TrustedImmPtr(addr), dest);
        return true;
    }
    let symbol = encode_symbol(RelocTarget::Name(sym));
    let site = label_to_asm(jit.move_pc_relative_address_far(dest));
    jit.add_link_task(Arc::new(move |linker: &mut dyn Linker| {
        linker.link_relocation_to_symbol(site, RelocationKind::AddressFar, symbol, 0);
    }));
    true
}

const JUMP_TABLE_SPACE: u32 = 2;
const DATA_SYMBOL_BIT: u32 = 1 << 31;

fn encode_symbol(target: RelocTarget) -> Symbol {
    match target {
        RelocTarget::Name(k) => Symbol(k),
        RelocTarget::Data(d) => Symbol(DATA_SYMBOL_BIT | d),
    }
}

fn decode_symbol(symbol: Symbol) -> RelocTarget {
    if symbol.0 & DATA_SYMBOL_BIT != 0 {
        RelocTarget::Data(symbol.0 & !DATA_SYMBOL_BIT)
    } else {
        RelocTarget::Name(symbol.0)
    }
}

fn address_patchpoint(proc: &mut Procedure, ins: &mut InsertionSet, index: usize, origin: overture_r6::Origin, g: StackmapGenerator) -> Option<ValueId> {
    let pp = proc.add_patchpoint(BType::Int64, origin);
    {
        let sm = proc.value_mut(pp).stackmap_mut()?;
        let p = sm.patchpoint.as_mut()?;
        p.effects = Effects::none();
        p.result_constraints = vec![ValueRep::new(ValueRepKind::SomeRegister)];
        p.rematerializable = true;
        sm.generator = Some(g);
    }
    Some(ins.insert_value(index, pp))
}

fn jump_table_bytes(proc: &Procedure) -> usize {
    (0..proc.number_of_jump_tables()).map(|i| proc.jump_table(i).target_offsets.lock().map(|o| o.len() * 4 + 4).unwrap_or(0)).sum()
}

fn place_jump_tables(proc: &Procedure, tables: &[(u32, u32)], code_size: usize, mut write: impl FnMut(usize, &[u8])) -> (usize, Vec<(usize, usize)>) {
    let mut end = code_size;
    let mut sites = Vec::with_capacity(tables.len());
    let mut placed: HashMap<u32, usize> = HashMap::default();
    for &(site, table) in tables {
        let at = match placed.get(&table) {
            Some(at) => *at,
            None => {
                let at = end.div_ceil(4) * 4;
                if at > end {
                    write(end, &vec![0xcc; at - end]);
                }
                let offsets = proc.jump_table(table as usize).target_offsets.lock().map(|o| o.clone()).unwrap_or_default();
                let mut bytes = Vec::with_capacity(offsets.len() * 4);
                for o in offsets {
                    bytes.extend_from_slice(&((o as i64 - at as i64) as i32).to_le_bytes());
                }
                write(at, &bytes);
                end = at + bytes.len();
                placed.insert(table, at);
                at
            }
        };
        sites.push((site as usize, at));
    }
    (end, sites)
}

fn x86_rip_disp(site: usize, at: usize) -> [u8; 4] {
    ((at as i64 - (site as i64 + 7)) as i32).to_le_bytes()
}

fn arm64_adrp(word: u32, pc: u64, target: u64) -> Option<u32> {
    let pages = (target >> 12) as i64 - (pc >> 12) as i64;
    if !(-(1 << 20)..(1 << 20)).contains(&pages) {
        return None;
    }
    let imm = pages as u32;
    Some((word & 0x9f00_001f) | ((imm & 3) << 29) | (((imm >> 2) & 0x7_ffff) << 5))
}

fn arm64_add_lo12(word: u32, target: u64) -> u32 {
    (word & !(0xfff << 10)) | (((target & 0xfff) as u32) << 10)
}

fn opaque(proc: &mut Procedure, ins: &mut InsertionSet, index: usize, origin: overture_r6::Origin, addr: i64) -> ValueId {
    ins.insert_int_constant(proc, index, origin, BType::Int64, addr)
}

pub struct Session {
    pub proc: Procedure,
    pub syms: Arc<Mutex<Syms>>,
    shared: Arc<Mutex<Shared>>,
    pub target: Target,
}

pub fn opt_level() -> u32 {
    match overture_base::options().tier_opt.as_str() {
        "none" => 0,
        _ => 2,
    }
}

pub fn pipeline_options(target: Target) -> PipelineOptions {
    let _ = target;
    PipelineOptions { opt_level: opt_level(), ..Default::default() }
}

impl Session {
    pub fn new(target: Target) -> Session {
        let syms = Arc::new(Mutex::new(Syms { jit: target == Target::Jit, ..Syms::default() }));
        let shared = Arc::new(Mutex::new(Shared::default()));
        let mut policy = Policy::default();
        policy.opt_level = opt_level();
        policy.addressing.is_position_independent = true;
        policy.addressing.allows_absolute_callees = target == Target::Jit;
        policy.addressing.data_section_space = 1;
        policy.addressing.jump_table_space = JUMP_TABLE_SPACE;
        policy.uses_jump_tables = true;
        policy.rewrites_with_egraph = overture_base::options().build_egraph;
        policy.addressing.relocation_lowering = Some(Arc::new(Lowering { target, syms: syms.clone(), shared: shared.clone() }));
        let mut proc = Procedure::with_policy(policy);
        proc.set_opt_level(opt_level());
        Session { proc, syms, shared, target }
    }

    pub fn num_values(&self) -> usize {
        self.proc.num_value_slots()
    }

    fn prepare(&mut self) -> Result<(Code, Rc<std::cell::RefCell<Option<Marks>>>)> {
        self.proc.reset_reachability();
        self.proc.reset_reachability();
        let options = pipeline_options(self.target);
        if options.opt_level > 0 && options.allocate_registers.is_none() {
            return Err(anyhow!("the Air pipeline has no register allocator yet"));
        }
        let code = overture_r6::generate::prepare_for_generation(&mut self.proc, &options);
        let Some(mut code) = code else {
            let why = self.proc.report().failure.as_ref().map(|f| format!("{:?} at {} {}", f.0, f.1, f.2)).unwrap_or_default();
            return Err(anyhow!("b3 pipeline failed in {}: {why}", self.proc.last_phase_name()));
        };
        let marks: Rc<std::cell::RefCell<Option<Marks>>> = Rc::new(std::cell::RefCell::new(None));
        let m = marks.clone();
        code.set_prologue_for_entrypoint(
            0,
            Rc::new(move |jit: &mut dyn AirMasm, ctx: &mut GenerationContext| {
                let code = ctx.code();
                if code.policy().frame.emits_frame {
                    return;
                }
                jit.push_frame_record();
                let push = jit.label();
                jit.move_reg(STACK_POINTER_REGISTER, FRAME_POINTER_REGISTER);
                let set = jit.label();
                let size = code.frame_size();
                if size != 0 {
                    jit.sub_ptr_imm(TrustedImm32(size as i32), STACK_POINTER_REGISTER);
                }
                let alloc = jit.label();
                let mut saves = Vec::new();
                for r in code.callee_save_register_at_offset_list().iter() {
                    let mut one = RegisterAtOffsetList::new();
                    one.append(*r);
                    jit.emit_save(&one);
                    let (gpr, idx, off, wide) = save_of(r);
                    saves.push((gpr, idx, off, wide, false, jit.label()));
                }
                *m.borrow_mut() = Some(Marks { push, set, alloc, size, saves });
            }),
        );
        Ok((code, marks))
    }

    pub fn generate<M: AirMasm>(&mut self, masm: &mut M) -> Result<Option<FrameLabels>> {
        let n = self.proc.num_value_slots();
        let (mut code, marks) = self.prepare()?;
        let rec = overture_r6::generate::DUMP_THIS.with(|d| d.get());
        if rec {
            overture_air::generate::ORIGIN_BYTES.with(|r| *r.borrow_mut() = Some(Vec::new()));
        }
        overture_r6::generate::generate(&mut code, masm);
        if rec {
            let rows = overture_air::generate::ORIGIN_BYTES.with(|r| r.borrow_mut().take()).unwrap_or_default();
            let mut by: std::collections::BTreeMap<u64, u64> = Default::default();
            for (o, b) in rows {
                let pc = if o == 0 { 0 } else { self.proc.value(overture_r6::ValueId((o - 1) as u32)).origin.0 };
                *by.entry(pc).or_default() += b as u64;
            }
            for (pc, b) in by {
                eprintln!("pcbytes {} {}", pc as i64 - 1, b);
            }
        }
        overture_air::timing::flush(if self.target == Target::Jit { "jit" } else { "obj" }, n);
        let fm = code.frame_marks();
        let pops: Vec<(Label, Option<Label>)> = fm.epilogues.clone();
        if let Some(m) = marks.borrow_mut().take() {
            return Ok(Some(FrameLabels { marks: m, pops, ranges: None }));
        }
        if !code.policy().frame.emits_frame {
            return Ok(None);
        }
        let Some(Some(setup)) = fm.setups.first().cloned() else { return Ok(None) };
        let saves = setup
            .saves
            .iter()
            .map(|s| {
                let (gpr, idx, off, wide) = save_of(&s.save);
                (gpr, idx, off, wide, s.pushed, s.end)
            })
            .collect();
        let m = Marks { push: setup.push, set: setup.set, alloc: setup.alloc, size: code.frame_size(), saves };
        let ranges = code.frame_ranges().iter().map(|r| (r.begin, r.end)).collect();
        Ok(Some(FrameLabels { marks: m, pops, ranges: Some(ranges) }))
    }

    pub fn finish_object<M: AirMasm + LinkableMacroAssembler>(self, masm: &mut M, frame: Option<FrameLabels>) -> Result<ObjCode> {
        let lb = LinkBuffer::new_object(masm);
        let shared = std::mem::take(&mut *self.shared.lock().map_err(|_| anyhow!("poisoned"))?);
        let off = |l: Label| lb.offset_of(label_from_air(l));
        let tables: Vec<(u32, u32)> = shared.tables.iter().map(|(l, t)| (off(*l), *t)).collect();
        let code_end = lb.size() as u32;
        let frame = frame.map(|f| f.resolve(&off, code_end));
        let pcs = self.syms.lock().map(|s| s.pcs.clone()).unwrap_or_default();
        let rows: Vec<(u32, u32)> = pcs.iter().map(|(l, pc)| (off(*l), *pc)).collect();
        let rc = lb.finalize_object();
        let relocs: Vec<ObjReloc> =
            rc.relocations.iter().map(|r| ObjReloc { offset: r.offset, target: decode_symbol(r.symbol), addend: r.addend, kind: r.kind }).collect();
        let mut bytes = rc.bytes;
        let code_size = bytes.len();
        let (_, sites) = place_jump_tables(&self.proc, &tables, code_size, |at, data| {
            if bytes.len() < at + data.len() {
                bytes.resize(at + data.len(), 0);
            }
            bytes[at..at + data.len()].copy_from_slice(data);
        });
        let mut locals: Vec<ObjLocal> = rc.local_fixups.iter().map(|f| ObjLocal { offset: f.offset, target: f.target_offset, kind: f.kind }).collect();
        for (site, at) in sites {
            if cfg!(target_arch = "aarch64") {
                locals.push(ObjLocal { offset: site as u32, target: at as u32, kind: ObjectRelocationKind::Arm64AdrpPage21 });
                locals.push(ObjLocal { offset: site as u32 + 4, target: at as u32, kind: ObjectRelocationKind::Arm64AddLo12 });
            } else {
                bytes[site + 3..site + 7].copy_from_slice(&x86_rip_disp(site, at));
            }
        }
        let names = self.syms.lock().map(|s| s.names.clone()).unwrap_or_default();
        Ok(ObjCode { bytes, relocs, locals, data: shared.data, names, frame, rows })
    }

    pub fn finish_jit<M: AirMasm + LinkableMacroAssembler>(self, masm: &mut M, frame: Option<FrameLabels>) -> Result<JitCode> {
        let est = AirMasm::label_ignoring_watchpoints(masm).offset as usize;
        let room = est + 64 + 256 + jump_table_bytes(&self.proc);
        let page = overture_assembler::executable::page_size();
        let mut mem = ExecutableMemory::allocate(room.div_ceil(page) * page).ok_or_else(|| anyhow!("out of executable memory"))?;
        let lb = LinkBuffer::new_jit(masm, &mut mem, 0).map_err(|e| anyhow!("link failed: {e:?}"))?;
        let shared = std::mem::take(&mut *self.shared.lock().map_err(|_| anyhow!("poisoned"))?);
        let off = |l: Label| lb.offset_of(label_from_air(l));
        let tables: Vec<(u32, u32)> = shared.tables.iter().map(|(l, t)| (off(*l), *t)).collect();
        let pcs = self.syms.lock().map(|s| s.pcs.clone()).unwrap_or_default();
        let rows: Vec<(u32, u32)> = pcs.iter().map(|(l, pc)| (off(*l), *pc)).collect();
        let frame = frame.map(|f| f.resolve(&off, lb.size() as u32));
        let size = lb.size();
        let start = lb.code() as usize;
        let _ = lb.finalize_code();
        let base = mem.start() as usize;
        let end = match mem.writable() {
            Some(w) => {
                let origin = start - base;
                let (end, sites) = place_jump_tables(&self.proc, &tables, size, |at, data| {
                    let from = origin + at;
                    if from + data.len() <= w.len() {
                        w[from..from + data.len()].copy_from_slice(data);
                    }
                });
                for (site, at) in sites {
                    let from = origin + site;
                    if cfg!(target_arch = "aarch64") {
                        if from + 8 > w.len() {
                            continue;
                        }
                        let read = |w: &[u8], i: usize| u32::from_le_bytes(w[i..i + 4].try_into().unwrap_or_default());
                        let (pc, target) = ((start + site) as u64, (start + at) as u64);
                        let Some(adrp) = arm64_adrp(read(w, from), pc, target) else {
                            return Err(anyhow!("jump table out of adrp range"));
                        };
                        let add = arm64_add_lo12(read(w, from + 4), target);
                        w[from..from + 4].copy_from_slice(&adrp.to_le_bytes());
                        w[from + 4..from + 8].copy_from_slice(&add.to_le_bytes());
                    } else if from + 7 <= w.len() {
                        w[from + 3..from + 7].copy_from_slice(&x86_rip_disp(site, at));
                    }
                }
                end
            }
            None => size,
        };
        if let Some(f) = &frame {
            install_unwind(&mut mem, start, size, end, f);
        }
        if !mem.make_executable() {
            return Err(anyhow!("cannot make code executable"));
        }
        overture_assembler::executable::flush_instruction_cache(start as *const u8, end);
        std::mem::forget(mem);
        Ok(JitCode { start, size, rows })
    }
}

pub struct FrameLabels {
    marks: Marks,
    pops: Vec<(Label, Option<Label>)>,
    ranges: Option<Vec<(Label, Label)>>,
}

impl FrameLabels {
    fn resolve(self, off: &dyn Fn(Label) -> u32, code_end: u32) -> Frame {
        let m = self.marks;
        let mut epilogues: Vec<Epilogue> = match &self.ranges {
            None => self.pops.iter().map(|(p, e)| Epilogue { begin: off(*p), end: e.map(off) }).collect(),
            Some(ranges) => {
                let mut rs: Vec<(u32, u32)> = ranges.iter().map(|(b, e)| (off(*b), off(*e))).collect();
                rs.sort();
                let pops: Vec<u32> = self.pops.iter().map(|(p, _)| off(*p)).collect();
                let mut out = Vec::new();
                for (i, &(_, gap)) in rs.iter().enumerate() {
                    let next = rs[i + 1..].iter().map(|r| r.0).find(|&b| b >= gap);
                    let stop = next.unwrap_or(code_end);
                    if gap >= stop {
                        continue;
                    }
                    let begin = pops.iter().copied().filter(|&p| p >= gap && p < stop).min().unwrap_or(gap);
                    out.push(Epilogue { begin, end: next });
                }
                out
            }
        };
        epilogues.retain(|e| e.begin < code_end && e.end.is_none_or(|x| x > e.begin));
        epilogues.sort_by_key(|e| e.begin);
        epilogues.dedup_by_key(|e| e.begin);
        Frame {
            push_end: off(m.push),
            set_end: off(m.set),
            alloc_end: off(m.alloc),
            size: m.size,
            saves: m
                .saves
                .into_iter()
                .map(|(gpr, reg, fp_offset, wide, pushed, l)| Save { gpr, reg, fp_offset, wide, pushed, end: off(l) })
                .collect(),
            epilogues,
        }
    }
}

#[cfg(windows)]
fn install_unwind(mem: &mut ExecutableMemory, start: usize, size: usize, end: usize, frame: &Frame) {
    #[repr(C)]
    struct RuntimeFunction {
        begin: u32,
        end: u32,
        info: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn RtlAddFunctionTable(table: *const RuntimeFunction, count: u32, base: u64) -> u8;
    }
    let Some(info) = super::unwind::win64(frame) else { return };
    let base = mem.start() as usize;
    let at = (start - base + end).div_ceil(4) * 4;
    let Some(w) = mem.writable() else { return };
    if at + info.len() > w.len() {
        return;
    }
    w[at..at + info.len()].copy_from_slice(&info);
    let rf = Box::leak(Box::new(RuntimeFunction { begin: (start - base) as u32, end: (start - base + size) as u32, info: at as u32 }));
    unsafe {
        RtlAddFunctionTable(rf, 1, base as u64);
    }
}

#[cfg(not(windows))]
fn install_unwind(_mem: &mut ExecutableMemory, _start: usize, _size: usize, _end: usize, _frame: &Frame) {}

#[cfg(test)]
mod jump_table_tests {
    use super::{arm64_add_lo12, arm64_adrp, x86_rip_disp};

    #[test]
    fn encodes_arm64_table_address() {
        assert_eq!(arm64_adrp(0x9000_0005, 0x1000, 0x2010), Some(0xb000_0005));
        assert_eq!(arm64_adrp(0x9000_0005, 0x5000, 0x1000), Some(0x90ff_ffe5));
        assert_eq!(arm64_adrp(0x9000_0005, 0, 1 << 33), None);
        assert_eq!(arm64_add_lo12(0x9100_00a5, 0x7123), 0x9104_8ca5);
    }

    #[test]
    fn encodes_x86_table_displacement() {
        assert_eq!(x86_rip_disp(16, 64), 41i32.to_le_bytes());
    }
}
