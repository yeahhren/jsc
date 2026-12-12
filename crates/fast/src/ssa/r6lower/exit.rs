// Ported from JavaScriptCore ftl/FTLOSRExit.h, ftl/FTLOSRExit.cpp, ftl/FTLExitTimeObjectMaterialization.h, ftl/FTLExitTimeObjectMaterialization.cpp, ftl/FTLOSRExitCompiler.cpp and ftl/FTLOperations.cpp, BSD-2-Clause, Copyright Apple Inc.
use crate::r6emit::osr_exit::{read_rep, reboxed, DataFormat, ExitArgument, ExitDest, ExitValue, FPR_AREA, GPR_AREA, SAVE_SIZE};
use crate::ssa::exit_profile::ExitKind;
use overture_air::masm::{Address, MacroAssembler, TrustedImm32, TrustedImmPtr};
use overture_air::reg::{x86, FPRReg, GPRInfo, GPRReg, FRAME_POINTER_REGISTER, NUMBER_OF_FPRS, NUMBER_OF_GPRS, STACK_POINTER_REGISTER};
use overture_r6::stackmap::{StackmapGenerationParams, StackmapGenerator};
use overture_r6::value_rep::ValueRep;
use overture_engine::value::{INT_BASE, UNDEFINED_BITS};
use std::sync::Arc;

pub const MAX_MATERIALIZATIONS: usize = 64;
pub const MAX_MATERIALIZATION_FIELDS: usize = 255;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FtlExitValue {
    Value(ExitValue),
    Materialization(u32),
}

impl FtlExitValue {
    pub fn dead() -> FtlExitValue {
        FtlExitValue::Value(ExitValue::dead())
    }
    pub fn constant(bits: u64) -> FtlExitValue {
        FtlExitValue::Value(ExitValue::constant(bits, DataFormat::JS))
    }
    pub fn exit_argument(argument: ExitArgument) -> FtlExitValue {
        FtlExitValue::Value(ExitValue::exit_argument(argument))
    }
    pub fn materialization(index: u32) -> FtlExitValue {
        FtlExitValue::Materialization(index)
    }
    pub fn is_object_materialization(&self) -> bool {
        matches!(self, FtlExitValue::Materialization(_))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MaterializationKind {
    Object { shape: u64, cap: u32 },
    Array,
    Closure(u32),
}

pub struct ExitTimeObjectMaterialization {
    pub kind: MaterializationKind,
    pub properties: Vec<FtlExitValue>,
}

impl ExitTimeObjectMaterialization {
    pub fn new(kind: MaterializationKind) -> ExitTimeObjectMaterialization {
        ExitTimeObjectMaterialization { kind, properties: Vec::new() }
    }
    pub fn add(&mut self, value: FtlExitValue) {
        self.properties.push(value);
    }
}

pub struct OsrExitDescriptor {
    pub pc: u32,
    pub kind: ExitKind,
    pub exit_index: Option<u32>,
    pub ocb: usize,
    pub values: Vec<(ExitDest, FtlExitValue)>,
    pub materializations: Vec<ExitTimeObjectMaterialization>,
    pub frame: ExitArgument,
    pub env: [ExitArgument; 6],
    pub xfer_offset: u32,
    pub cell: usize,
    pub gen: Option<ExitArgument>,
}

impl OsrExitDescriptor {
    pub fn emit_osr_exit_later(self: &Arc<Self>) -> StackmapGenerator {
        let descriptor = self.clone();
        Arc::new(move |jit: &mut dyn MacroAssembler, params: &mut StackmapGenerationParams<'_>| {
            let handle = descriptor.prepare_osr_exit_handle(params);
            handle.emit(jit, params);
        })
    }

    fn prepare_osr_exit_handle(self: &Arc<Self>, params: &StackmapGenerationParams<'_>) -> OsrExitHandle {
        let exit = Box::new(OsrExit { descriptor: self.clone(), value_reps: params.reps.clone() });
        OsrExitHandle { exit: Box::into_raw(exit) }
    }
}

pub struct OsrExit {
    pub descriptor: Arc<OsrExitDescriptor>,
    pub value_reps: Vec<ValueRep>,
}

pub struct OsrExitHandle {
    pub exit: *const OsrExit,
}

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
        jit.move_imm_ptr(TrustedImmPtr(ov_ftl_osr_exit as *const () as usize), x86::EAX);
        jit.call_reg(x86::EAX);
        jit.add_ptr_imm(TrustedImm32(SAVE_SIZE), sp);
        params.context.code().emit_epilogue(jit);
    }
}

fn unboxed_double(bits: u64, format: DataFormat) -> u64 {
    match format {
        DataFormat::Int52 => (bits as i64 as f64).to_bits(),
        DataFormat::Int32 => (bits as u32 as i32 as f64).to_bits(),
        DataFormat::Boolean => ((bits & 0xff) as f64).to_bits(),
        DataFormat::Double => bits,
        DataFormat::JS => {
            if bits.wrapping_sub(INT_BASE) < (1u64 << 32) {
                (bits as u32 as i32 as f64).to_bits()
            } else {
                bits
            }
        }
    }
}

type Landing = unsafe extern "C" fn(usize, usize, usize, i32, usize, usize, usize, i32) -> i32;

unsafe fn materialize(m: &ExitTimeObjectMaterialization, vm: u64, ctx: u64, buffer: *mut u64) -> u64 {
    let n = m.properties.len() as u32;
    match m.kind {
        MaterializationKind::Object { shape, cap } => overture_engine::fast_ic::ov_f_materialize_object(vm as *mut _, buffer as *mut _, n, shape, cap),
        MaterializationKind::Array => overture_engine::fast_ic::ov_f_materialize_array(vm as *mut _, buffer as *mut _, n),
        MaterializationKind::Closure(idx) => overture_engine::fast::ov_f_closure_plain(vm as *mut _, ctx as *const _, idx, buffer as *mut _),
    }
    std::ptr::read_volatile(buffer)
}

pub unsafe extern "C" fn ov_ftl_osr_exit(exit: *const OsrExit, saved: *const u64, fp: *const u8) -> i32 {
    let exit = &*exit;
    let d = &*exit.descriptor;
    if let (Some(index), true) = (d.exit_index, d.ocb != 0) {
        crate::ssa::reopt::ov_ssa_exit(d.ocb as *mut crate::ssa::reopt::OptimizedCodeBlock, index);
    }
    let arg = |a: ExitArgument| read_rep(exit.value_reps[a.argument() as usize], saved, fp);
    let [vm, ctx0, args, argc, out, ctx] = d.env.map(arg);
    let mut objects = [0u64; MAX_MATERIALIZATIONS];
    let mut buffer = [0u64; MAX_MATERIALIZATION_FIELDS + 1];
    let objects_ptr = objects.as_mut_ptr();
    let js_bits = |value: &FtlExitValue, objects: *const u64| -> Option<u64> {
        match *value {
            FtlExitValue::Materialization(i) => Some(*objects.add(i as usize)),
            FtlExitValue::Value(ExitValue::Dead) => None,
            FtlExitValue::Value(ExitValue::Argument(a)) => Some(reboxed(arg(a), a.format())),
            FtlExitValue::Value(ExitValue::Constant(b, f)) => Some(reboxed(b, f)),
            FtlExitValue::Value(ExitValue::Clone(a)) => Some(*(arg(a) as *const u64)),
        }
    };
    for (i, m) in d.materializations.iter().enumerate() {
        for (k, p) in m.properties.iter().enumerate() {
            buffer[k] = js_bits(p, objects_ptr).unwrap_or(UNDEFINED_BITS);
        }
        let object = materialize(m, vm, ctx, buffer.as_mut_ptr());
        std::ptr::write_volatile(objects_ptr.add(i), object);
    }
    if let Some(g) = d.gen {
        overture_engine::fast::ov_f_gen_drop(arg(g) as *mut overture_engine::fast::GenFrame);
    }
    let frame = arg(d.frame) as *mut u64;
    let xfer = (frame as *mut u8).add(d.xfer_offset as usize) as *mut u64;
    for (dest, value) in &d.values {
        match *dest {
            ExitDest::Frame(i) => {
                if let Some(bits) = js_bits(value, objects_ptr) {
                    *frame.add(i as usize) = bits;
                }
            }
            ExitDest::Xfer(k) => {
                let bits = match *value {
                    FtlExitValue::Value(ExitValue::Argument(a)) => unboxed_double(arg(a), a.format()),
                    FtlExitValue::Value(ExitValue::Constant(b, f)) => unboxed_double(b, f),
                    _ => 0f64.to_bits(),
                };
                *xfer.add(k as usize) = bits;
            }
        }
    }
    let cell = d.cell as *mut crate::ssa::land::Cell;
    if cell.is_null() {
        return 1;
    }
    let mut target = (*cell).addr.load(std::sync::atomic::Ordering::Acquire);
    if target == 0 {
        target = crate::ssa::land::ov_ssa_land(cell);
    }
    let landing: Landing = std::mem::transmute(target);
    let _ = &objects;
    landing(vm as usize, ctx0 as usize, args as usize, argc as i32, out as usize, frame as usize, xfer as usize, d.pc as i32)
}
