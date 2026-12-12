// Ported from JavaScriptCore ftl/FTLExitValue.h, ftl/FTLExitArgument.h, ftl/FTLOSRExit.cpp, ftl/FTLOSRExitHandle.cpp, ftl/FTLOSRExitCompiler.cpp, dfg/DFGOSRExitBase.cpp and dfg/DFGOSRExitCompilerCommon.cpp, BSD-2-Clause, Copyright Apple Inc.
use crate::ssa::exit_profile::{ExitKind, ExitProfile, ExitingInlineKind, ExitingJitType, FrequentExitSite};
use overture_air::masm::{Address, MacroAssembler, TrustedImm32, TrustedImmPtr};
use overture_air::reg::{x86, FPRReg, GPRInfo, GPRReg, FRAME_POINTER_REGISTER, NUMBER_OF_FPRS, NUMBER_OF_GPRS, STACK_POINTER_REGISTER};
use overture_r6::stackmap::{StackmapGenerationParams, StackmapGenerator};
use overture_r6::value_rep::{ValueRep, ValueRepKind};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DataFormat {
    JS,
    Int32,
    Int52,
    Double,
    Boolean,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ExitArgument {
    format: DataFormat,
    argument: u32,
}

impl ExitArgument {
    pub fn new(format: DataFormat, argument: u32) -> ExitArgument {
        ExitArgument { format, argument }
    }
    pub fn format(&self) -> DataFormat {
        self.format
    }
    pub fn argument(&self) -> u32 {
        self.argument
    }
    pub fn with_format(&self, format: DataFormat) -> ExitArgument {
        ExitArgument { format, argument: self.argument }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExitValue {
    Dead,
    Argument(ExitArgument),
    Constant(u64, DataFormat),
    Clone(ExitArgument),
}

impl ExitValue {
    pub fn dead() -> ExitValue {
        ExitValue::Dead
    }
    pub fn constant(bits: u64, format: DataFormat) -> ExitValue {
        ExitValue::Constant(bits, format)
    }
    pub fn exit_argument(argument: ExitArgument) -> ExitValue {
        ExitValue::Argument(argument)
    }
    pub fn is_dead(&self) -> bool {
        matches!(self, ExitValue::Dead)
    }
    pub fn is_argument(&self) -> bool {
        matches!(self, ExitValue::Argument(_))
    }
    pub fn is_constant(&self) -> bool {
        matches!(self, ExitValue::Constant(..))
    }
    pub fn data_format(&self) -> DataFormat {
        match self {
            ExitValue::Dead => DataFormat::JS,
            ExitValue::Argument(a) => a.format(),
            ExitValue::Constant(_, f) => *f,
            ExitValue::Clone(_) => DataFormat::JS,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExitDest {
    Frame(u32),
    Xfer(u32),
}

pub struct OsrExitDescriptor {
    pub pc: u32,
    pub kind: ExitKind,
    pub owner: usize,
    pub values: Vec<(ExitDest, ExitValue)>,
    pub frame: ExitArgument,
    pub env: [ExitArgument; 5],
    pub gen: Option<ExitArgument>,
    pub xfer_offset: u32,
    pub cell: Arc<AtomicUsize>,
    pub flag: usize,
    pub set_flag: bool,
    pub count: AtomicU32,
    pub extra: std::sync::Mutex<Vec<(u32, u32)>>,
}

impl OsrExitDescriptor {
    pub fn generator(self: &Arc<Self>) -> StackmapGenerator {
        let desc = self.clone();
        Arc::new(move |jit: &mut dyn MacroAssembler, params: &mut StackmapGenerationParams<'_>| {
            let handle = prepare_osr_exit_handle(&desc, params);
            handle.emit(jit, params);
        })
    }
}

pub struct OsrExit {
    pub descriptor: Arc<OsrExitDescriptor>,
    pub value_reps: Vec<ValueRep>,
}

pub struct OsrExitHandle {
    pub exit: *const OsrExit,
}

pub fn prepare_osr_exit_handle(descriptor: &Arc<OsrExitDescriptor>, params: &StackmapGenerationParams<'_>) -> OsrExitHandle {
    let exit = Box::new(OsrExit { descriptor: descriptor.clone(), value_reps: params.reps.clone() });
    OsrExitHandle { exit: Box::into_raw(exit) }
}

pub(crate) const SHADOW: i32 = 32;
pub(crate) const GPR_AREA: i32 = SHADOW;
pub(crate) const FPR_AREA: i32 = GPR_AREA + NUMBER_OF_GPRS as i32 * 8;
pub(crate) const SAVE_SIZE: i32 = FPR_AREA + NUMBER_OF_FPRS as i32 * 8;

impl OsrExitHandle {
    pub fn emit(&self, jit: &mut dyn MacroAssembler, params: &mut StackmapGenerationParams<'_>) {
        let sp = STACK_POINTER_REGISTER;
        jit.sub_ptr_imm(TrustedImm32(SAVE_SIZE), sp);
        for i in 0..NUMBER_OF_GPRS {
            let r = GPRReg(i);
            if r == sp {
                continue;
            }
            jit.store_ptr(r, Address::new(sp, GPR_AREA + i as i32 * 8));
        }
        for i in 0..NUMBER_OF_FPRS {
            jit.store_double_f_a(FPRReg(i), Address::new(sp, FPR_AREA + i as i32 * 8));
        }
        let args = GPRInfo::ARGUMENT_GPRS;
        jit.move_imm_ptr(TrustedImmPtr(self.exit as usize), args[0]);
        jit.add_ptr_imm_rr(TrustedImm32(GPR_AREA), sp, args[1]);
        jit.move_reg(FRAME_POINTER_REGISTER, args[2]);
        jit.move_imm_ptr(TrustedImmPtr(ov_b3_osr_exit as *const () as usize), x86::EAX);
        jit.call_reg(x86::EAX);
        jit.add_ptr_imm(TrustedImm32(SAVE_SIZE), sp);
        params.context.code().emit_epilogue(jit);
    }
}

pub(crate) unsafe fn read_rep(rep: ValueRep, saved: *const u64, fp: *const u8) -> u64 {
    match rep.kind() {
        ValueRepKind::Register | ValueRepKind::LateRegister => {
            let reg = rep.get_reg();
            if reg.is_gpr() {
                *saved.add(reg.gpr_index() as usize)
            } else {
                *saved.add(NUMBER_OF_GPRS as usize + reg.fpr_index() as usize)
            }
        }
        ValueRepKind::Stack => *(fp.offset(rep.offset_from_fp() as isize) as *const u64),
        ValueRepKind::Constant => rep.value() as u64,
        _ => 0,
    }
}

pub(crate) fn box_int(x: i64) -> u64 {
    if x >= i32::MIN as i64 && x <= i32::MAX as i64 {
        (x as u64 & 0xFFFF_FFFF) | overture_engine::value::INT_BASE
    } else {
        (x as f64).to_bits()
    }
}

pub(crate) fn reboxed(bits: u64, format: DataFormat) -> u64 {
    match format {
        DataFormat::JS | DataFormat::Double => bits,
        DataFormat::Int52 => box_int(bits as i64),
        DataFormat::Int32 => box_int(bits as u32 as i32 as i64),
        DataFormat::Boolean => (bits & 0xff) | (overture_engine::value::T_BOOL << overture_engine::value::TAG_SHIFT),
    }
}

fn unboxed_double(bits: u64, format: DataFormat) -> u64 {
    match format {
        DataFormat::Int52 => (bits as i64 as f64).to_bits(),
        DataFormat::Int32 => (bits as u32 as i32 as f64).to_bits(),
        DataFormat::Boolean => ((bits & 0xff) as f64).to_bits(),
        DataFormat::JS | DataFormat::Double => bits,
    }
}

fn handle_exit_counts(d: &OsrExitDescriptor) {
    let n = d.count.fetch_add(1, Ordering::Relaxed) + 1;
    let threshold = overture_base::options().r6_exit_count_for_flag.max(1) as u32;
    if n == threshold {
        if crate::ssa::exit_profile::exit_kind_may_jettison(d.kind) {
            ExitProfile::add(d.owner, FrequentExitSite::new(d.pc, d.kind, ExitingJitType::ExitFromDfg, ExitingInlineKind::ExitFromNotInlined));
        }
        if d.flag != 0 {
            unsafe { *(d.flag as *mut u8) = 1 };
        }
    }
}

type Landing = unsafe extern "C" fn(usize, usize, usize, i32, usize, usize, usize, i32) -> i32;

pub unsafe extern "C" fn ov_b3_osr_exit(exit: *const OsrExit, saved: *const u64, fp: *const u8) -> i32 {
    let exit = &*exit;
    let d = &*exit.descriptor;
    handle_exit_counts(d);
    if d.set_flag && d.flag != 0 {
        *(d.flag as *mut u8) = 1;
    }
    let arg = |a: ExitArgument| read_rep(exit.value_reps[a.argument() as usize], saved, fp);
    let frame = arg(d.frame) as *mut u64;
    let xfer = (frame as *mut u8).add(d.xfer_offset as usize) as *mut u64;
    if let Ok(ex) = d.extra.lock() {
        for &(cell, a) in ex.iter() {
            *frame.add(cell as usize) = read_rep(exit.value_reps[a as usize], saved, fp);
        }
    }
    for (dest, value) in &d.values {
        let (bits, format) = match *value {
            ExitValue::Dead => continue,
            ExitValue::Clone(a) => {
                if let ExitDest::Frame(i) = *dest {
                    *frame.add(i as usize) = *(arg(a) as *const u64);
                }
                continue;
            }
            ExitValue::Argument(a) => (arg(a), a.format()),
            ExitValue::Constant(b, f) => (b, f),
        };
        match *dest {
            ExitDest::Frame(i) => *frame.add(i as usize) = reboxed(bits, format),
            ExitDest::Xfer(k) => *xfer.add(k as usize) = unboxed_double(bits, format),
        }
    }
    if let Some(g) = d.gen {
        let gf = arg(g) as *mut u8;
        if *gf != 0 {
            overture_engine::fast::ov_f_gen_drop(gf as *mut overture_engine::fast::GenFrame);
        }
    }
    let [vm, ctx, args, argc, out] = d.env.map(|a| arg(a));
    let cell = d.cell.load(Ordering::Acquire) as *mut crate::ssa::land::Cell;
    if cell.is_null() {
        return 1;
    }
    let mut target = (*cell).addr.load(Ordering::Acquire);
    if target == 0 {
        target = crate::ssa::land::ov_ssa_land(cell);
    }
    let landing: Landing = std::mem::transmute(target);
    landing(vm as usize, ctx as usize, args as usize, argc as i32, out as usize, frame as usize, xfer as usize, d.pc as i32)
}
