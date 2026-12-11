use super::cl::{Syms, SYM_SPACE};
use anyhow::{anyhow, Result};
use overture_air::code::Code;
use overture_air::generate::PipelineOptions;
use overture_air::generation_context::GenerationContext;
use overture_air::masm::{Label, MacroAssembler as AirMasm, TrustedImm32, TrustedImmPtr};
use overture_air::masm_impl::label_from_air;
use overture_air::reg::{RegisterAtOffsetList, FRAME_POINTER_REGISTER, STACK_POINTER_REGISTER};
use overture_assembler::executable::ExecutableMemory;
use overture_assembler::link_buffer::{LinkBuffer, LinkableMacroAssembler};
use overture_assembler::relocation::ObjectRelocationKind;
use overture_b3::insertion_set::InsertionSet;
use overture_b3::procedure::Policy;
use overture_b3::relocatable::{RelocationLowering, RuntimeFunction, RUNTIME_FUNCTION_SPACE};
use overture_b3::stackmap::{StackmapGenerationParams, StackmapGenerator};
use overture_b3::value_rep::{ValueRep, ValueRepKind};
use overture_b3::{Effects, Opcode, Procedure, Type as BType, ValueId};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};

const SENTINEL: usize = 0x7fbe_ad00_0000_0000;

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

struct Rec {
    label: Label,
    target: RelocTarget,
    addend: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Save {
    pub gpr: bool,
    pub reg: u8,
    pub fp_offset: i32,
    pub wide: bool,
    pub end: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub push_end: u32,
    pub set_end: u32,
    pub alloc_end: u32,
    pub size: u32,
    pub saves: Vec<Save>,
}

struct Marks {
    push: Label,
    set: Label,
    alloc: Label,
    size: u32,
    saves: Vec<(bool, u8, i32, bool, Label)>,
}

#[derive(Default)]
struct Shared {
    records: Vec<Rec>,
    data: Vec<(u32, Vec<u8>)>,
}

pub struct ObjReloc {
    pub offset: u32,
    pub target: RelocTarget,
    pub addend: i64,
}

pub struct ObjCode {
    pub bytes: Vec<u8>,
    pub relocs: Vec<ObjReloc>,
    pub local_abs: Vec<(u32, u32)>,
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

fn jit_symbols() -> &'static HashMap<&'static str, usize> {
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
            _ => return None,
        };
        let pp = proc.add_patchpoint(BType::Int64, origin);
        {
            let sm = proc.value_mut(pp).stackmap_mut()?;
            let p = sm.patchpoint.as_mut()?;
            p.effects = Effects::none();
            p.result_constraints = vec![ValueRep::new(ValueRepKind::SomeRegister)];
            let shared = self.shared.clone();
            let g: StackmapGenerator = Arc::new(move |jit: &mut dyn AirMasm, params: &mut StackmapGenerationParams<'_>| {
                let r = params.get(0).get_reg().to_air().gpr();
                jit.move_imm_ptr(TrustedImmPtr(SENTINEL), r);
                let label = jit.label();
                if let Ok(mut s) = shared.lock() {
                    s.records.push(Rec { label, target, addend });
                }
            });
            sm.generator = Some(g);
        }
        Some(ins.insert_value(index, pp))
    }
}

fn opaque(proc: &mut Procedure, ins: &mut InsertionSet, index: usize, origin: overture_b3::Origin, addr: i64) -> ValueId {
    let k = ins.insert_int_constant(proc, index, origin, BType::Int64, addr);
    ins.insert(proc, index, Opcode::Opaque, origin, &[k])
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
    PipelineOptions { opt_level: opt_level().max(1), ..Default::default() }
}

impl Session {
    pub fn new(target: Target) -> Session {
        let syms = Arc::new(Mutex::new(Syms::default()));
        let shared = Arc::new(Mutex::new(Shared::default()));
        let mut policy = Policy::default();
        policy.opt_level = opt_level();
        policy.addressing.is_position_independent = true;
        policy.addressing.data_section_space = 1;
        policy.addressing.jump_table_space = 2;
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
        if options.allocate_registers.is_none() {
            return Err(anyhow!("the Air pipeline has no register allocator yet"));
        }
        let code = overture_b3::generate::prepare_for_generation(&mut self.proc, &options);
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
                jit.push_reg(FRAME_POINTER_REGISTER);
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
                    let reg = r.reg();
                    let (gpr, idx) = if reg.is_gpr() { (true, reg.gpr().0) } else { (false, reg.fpr().0) };
                    let wide = overture_air::width::bytes_for_width(r.width()) >= 16;
                    saves.push((gpr, idx, r.offset() as i32, wide, jit.label()));
                }
                *m.borrow_mut() = Some(Marks { push, set, alloc, size, saves });
            }),
        );
        Ok((code, marks))
    }

    pub fn generate<M: AirMasm>(&mut self, masm: &mut M) -> Result<Option<FrameLabels>> {
        let (mut code, marks) = self.prepare()?;
        overture_b3::generate::generate(&mut code, masm);
        let m = marks.borrow_mut().take();
        Ok(m.map(FrameLabels))
    }

    pub fn finish_object<M: AirMasm + LinkableMacroAssembler>(self, masm: &mut M, frame: Option<FrameLabels>) -> Result<ObjCode> {
        let lb = LinkBuffer::new_object(masm);
        let shared = std::mem::take(&mut *self.shared.lock().map_err(|_| anyhow!("poisoned"))?);
        let off = |l: Label| lb.offset_of(label_from_air(l));
        let mut relocs = Vec::with_capacity(shared.records.len());
        for r in &shared.records {
            relocs.push(ObjReloc { offset: off(r.label) - 8, target: r.target, addend: r.addend });
        }
        let frame = frame.map(|f| f.resolve(&off));
        let pcs = self.syms.lock().map(|s| s.pcs.clone()).unwrap_or_default();
        let rows: Vec<(u32, u32)> = pcs.iter().map(|(l, pc)| (off(*l), *pc)).collect();
        let rc = lb.finalize_object();
        if !rc.relocations.is_empty() {
            return Err(anyhow!("unexpected assembler relocations in b3 output"));
        }
        let mut bytes = rc.bytes;
        for r in relocs.iter() {
            let o = r.offset as usize;
            if o + 8 <= bytes.len() {
                bytes[o..o + 8].copy_from_slice(&0u64.to_le_bytes());
            }
        }
        let mut local_abs = Vec::with_capacity(rc.local_fixups.len());
        for f in &rc.local_fixups {
            match f.kind {
                ObjectRelocationKind::X86Abs64 | ObjectRelocationKind::Abs64 => local_abs.push((f.offset, f.target_offset)),
                k => return Err(anyhow!("unsupported local fixup {k:?} in b3 output")),
            }
        }
        let names = self.syms.lock().map(|s| s.names.clone()).unwrap_or_default();
        Ok(ObjCode { bytes, relocs, local_abs, data: shared.data, names, frame, rows })
    }

    pub fn finish_jit<M: AirMasm + LinkableMacroAssembler>(self, masm: &mut M, frame: Option<FrameLabels>) -> Result<JitCode> {
        let est = AirMasm::label_ignoring_watchpoints(masm).offset as usize;
        let room = est + 64 + 256;
        let page = overture_assembler::executable::page_size();
        let mut mem = ExecutableMemory::allocate(room.div_ceil(page) * page).ok_or_else(|| anyhow!("out of executable memory"))?;
        let lb = LinkBuffer::new_jit(masm, &mut mem, 0).map_err(|e| anyhow!("link failed: {e:?}"))?;
        let off = |l: Label| lb.offset_of(label_from_air(l));
        let pcs = self.syms.lock().map(|s| s.pcs.clone()).unwrap_or_default();
        let rows: Vec<(u32, u32)> = pcs.iter().map(|(l, pc)| (off(*l), *pc)).collect();
        let frame = frame.map(|f| f.resolve(&off));
        let size = lb.size();
        let start = lb.code() as usize;
        let _ = lb.finalize_code();
        if let Some(f) = &frame {
            install_unwind(&mut mem, start, size, f);
        }
        if !mem.make_executable() {
            return Err(anyhow!("cannot make code executable"));
        }
        overture_assembler::executable::flush_instruction_cache(start as *const u8, size);
        std::mem::forget(mem);
        Ok(JitCode { start, size, rows })
    }
}

pub struct FrameLabels(Marks);

impl FrameLabels {
    fn resolve(self, off: &dyn Fn(Label) -> u32) -> Frame {
        let m = self.0;
        Frame {
            push_end: off(m.push),
            set_end: off(m.set),
            alloc_end: off(m.alloc),
            size: m.size,
            saves: m.saves.into_iter().map(|(gpr, reg, fp_offset, wide, l)| Save { gpr, reg, fp_offset, wide, end: off(l) }).collect(),
        }
    }
}

#[cfg(windows)]
fn install_unwind(mem: &mut ExecutableMemory, start: usize, size: usize, frame: &Frame) {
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
    let at = (start - base + size).div_ceil(4) * 4;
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
fn install_unwind(_mem: &mut ExecutableMemory, _start: usize, _size: usize, _frame: &Frame) {}
