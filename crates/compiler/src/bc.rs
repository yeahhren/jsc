use crate::codegen::{self, Isa, IsaOptions};
use anyhow::{anyhow, Result};
use cranelift_codegen::ir::{types, AbiParam, InstBuilder, Signature, TrapCode};
use cranelift_codegen::isa::CallConv;
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Switch};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{default_libcall_names, FuncId, Linkage, Module};
use overture_engine::aot;
use overture_engine::bytecode::{FuncCode, NativeFn};
use std::cell::RefCell;
use std::rc::Rc;

pub fn native_sig(cc: CallConv) -> Signature {
    let mut s = Signature::new(cc);
    s.params.push(AbiParam::new(types::I64));
    s.params.push(AbiParam::new(types::I64));
    s.params.push(AbiParam::new(types::I32));
    s.returns.push(AbiParam::new(types::I32));
    s
}

pub fn declare_helpers<M: Module>(module: &mut M, cc: CallConv) -> Result<FuncId> {
    Ok(module.declare_function("ov_step", Linkage::Import, &native_sig(cc))?)
}

pub fn define_function<M: Module>(
    module: &mut M,
    ctx: &mut Context,
    fbc: &mut FunctionBuilderContext,
    id: FuncId,
    step: FuncId,
    code: &FuncCode,
    cc: CallConv,
    frontend: cranelift_codegen::isa::TargetFrontendConfig,
) -> Result<()> {
    ctx.clear();
    ctx.func.signature = native_sig(cc);
    let n = code.ops.len();
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, fbc);
        let step_ref = module.declare_func_in_func(step, b.func);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        let dispatch = b.create_block();
        b.append_block_param(dispatch, types::I32);
        let ret0 = b.create_block();
        let bad = b.create_block();
        let blocks: Vec<_> = (0..n).map(|_| b.create_block()).collect();

        b.switch_to_block(entry);
        let (vm, f, pc) = {
            let p = b.block_params(entry);
            (p[0], p[1], p[2])
        };
        b.ins().jump(dispatch, &[pc.into()]);

        b.switch_to_block(dispatch);
        let dpc = b.block_params(dispatch)[0];
        let mut sw = Switch::new();
        for (i, blk) in blocks.iter().enumerate() {
            sw.set_entry(i as u128, *blk);
        }
        sw.emit(&mut b, dpc, bad);

        b.switch_to_block(bad);
        b.ins().trap(TrapCode::unwrap_user(2));

        b.switch_to_block(ret0);
        let z = b.ins().iconst(types::I32, 0);
        b.ins().return_(&[z]);

        for i in 0..n {
            b.switch_to_block(blocks[i]);
            let iv = b.ins().iconst(types::I32, i as i64);
            let call = b.ins().call(step_ref, &[vm, f, iv]);
            let r = b.inst_results(call)[0];
            let cont = b.create_block();
            let sp = b.ins().icmp_imm(cranelift_codegen::ir::condcodes::IntCC::Equal, r, -1);
            b.ins().brif(sp, ret0, &[], cont, &[]);
            b.switch_to_block(cont);
            if i + 1 < n {
                let is_next = b.ins().icmp_imm(cranelift_codegen::ir::condcodes::IntCC::Equal, r, (i + 1) as i64);
                b.ins().brif(is_next, blocks[i + 1], &[], dispatch, &[r.into()]);
            } else {
                b.ins().jump(dispatch, &[r.into()]);
            }
        }
        b.seal_all_blocks();
        b.finalize(frontend);
    }
    crate::fast::absolute_symbols(module.isa(), &mut ctx.func);
    if crate::fast::defer_push(id, ctx) {
        return Ok(());
    }
    module.define_function(id, ctx).map_err(|e| anyhow!("native codegen failed: {e:?}"))?;
    module.clear_context(ctx);
    Ok(())
}

pub struct NativeJit {
    module: JITModule,
    step: FuncId,
    helpers: overture_fast::fxmap::HashMap<&'static str, FuncId>,
    cc: CallConv,
    frontend: cranelift_codegen::isa::TargetFrontendConfig,
    counter: usize,
    _isa: Isa,
}

impl NativeJit {
    pub fn new(optimize: bool) -> Result<Self> {
        let isa = codegen::make_isa(&IsaOptions {
            triple: None,
            opt_speed: optimize,
            pic: false,
            verify: overture_base::options().debug_verify,
            native_cpu: true,
            fast_regalloc: !optimize,
            frame_pointers: overture_base::options().stack_frames,
        })?;
        let mut jb = JITBuilder::with_isa(isa.clone(), default_libcall_names());
        for (name, addr) in aot::helper_symbols() {
            jb.symbol(name, addr as *const u8);
        }
        let mut module = JITModule::new(jb);
        let cc = isa.default_call_conv();
        let frontend = isa.frontend_config();
        let step = declare_helpers(&mut module, cc)?;
        let helpers = crate::fast::declare_helpers(&mut module, cc)?;
        Ok(NativeJit { module, step, helpers, cc, frontend, counter: 0, _isa: isa })
    }

    pub fn compile_tree(&mut self, root: &Rc<FuncCode>) -> Result<()> {
        let all = aot::flatten(root);
        let mut ids = Vec::with_capacity(all.len());
        let mut fast_ids: Vec<Option<FuncId>> = Vec::with_capacity(all.len());
        let mut ctx = self.module.make_context();
        let mut fbc = FunctionBuilderContext::new();
        let use_fast = overture_base::options().opt_fast;
        let max_fast: usize = overture_base::options().opt_fast_max;
        for (fi, code) in all.iter().enumerate() {
            self.counter += 1;
            let id = self.module.declare_function(&format!("ov_native_{}", self.counter), Linkage::Local, &native_sig(self.cc))?;
            define_function(&mut self.module, &mut ctx, &mut fbc, id, self.step, code, self.cc, self.frontend)?;
            ids.push(id);
            let mut fid = None;
            if overture_base::log::enabled(overture_base::log::Level::Debug, "tier") {
                overture_base::log::debug("tier", format_args!("fn {fi} {} kind={:?} ops={} eligible={}", code.name.to_string(), code.kind, code.ops.len(), crate::fast::eligible(code)));
            }
            let skip = overture_base::options().opt_fast_skip.iter().any(|n| *n == code.name.to_string());
            if use_fast && !skip && fi < max_fast && crate::fast::eligible(code) {
                let f = self.module.declare_function(&format!("overture_fast_{}", self.counter), Linkage::Local, &crate::fast::emit::fast_sig(self.cc))?;
                let attempt = overture_base::crash::guarded(std::panic::AssertUnwindSafe(|| {
                    crate::fast::define(&mut self.module, &mut ctx, &mut fbc, f, &self.helpers, code, self.cc, self.frontend, None, &[], crate::fast::Mode::Fast)
                }));
                match attempt {
                    Ok(r) => {
                        if r? {
                            fid = Some(f);
                        }
                    }
                    Err(_) => {
                        ctx.clear();
                        fbc = FunctionBuilderContext::new();
                        if overture_base::log::enabled(overture_base::log::Level::Debug, "tier") {
                            overture_base::log::debug("tier", format_args!("fast codegen panicked for {} ({} ops), using the bytecode stepper", code.name.to_string(), code.ops.len()));
                        }
                    }
                }
            }
            if fid.is_none() {
                crate::fast::report_fallback(code, "jit");
            }
            fast_ids.push(fid);
        }
        self.module.finalize_definitions()?;
        let natives: Vec<Option<NativeFn>> = ids
            .iter()
            .map(|id| {
                let p = self.module.get_finalized_function(*id);
                Some(unsafe { std::mem::transmute::<*const u8, NativeFn>(p) })
            })
            .collect();
        let fasts: Vec<Option<overture_engine::fast::FastFn>> = fast_ids
            .iter()
            .map(|id| {
                id.map(|id| {
                    let p = self.module.get_finalized_function(id);
                    unsafe { std::mem::transmute::<*const u8, overture_engine::fast::FastFn>(p) }
                })
            })
            .collect();
        for (code, id) in all.iter().zip(&fast_ids) {
            let Some(id) = id else { continue };
            if let Some(unit) = crate::fast::pcmap::take(*id) {
                let start = self.module.get_finalized_function(*id) as usize;
                overture_engine::stackmap::register(start, unit.size, Rc::as_ptr(code), false, overture_engine::stackmap::Table::Owned(unit.rows));
            }
        }
        aot::attach(root, &natives);
        overture_engine::fast::attach_fast(root, &fasts);
        Ok(())
    }
}

thread_local! {
    static JIT: RefCell<Option<NativeJit>> = const { RefCell::new(None) };
}

fn hook(root: &Rc<FuncCode>) {
    JIT.with(|j| {
        if let Some(jit) = j.borrow_mut().as_mut() {
            if let Err(e) = jit.compile_tree(root) {
                overture_base::log::debug("tier", format_args!("native compile failed, using interpreter: {e}"));
            }
        }
    });
}

pub fn release_native_jit() {
    JIT.with(|j| {
        if let Some(jit) = j.borrow_mut().take() {
            unsafe { jit.module.free_memory() };
        }
    });
}

pub fn enable_native_jit(optimize: bool) -> Result<()> {
    let jit = NativeJit::new(optimize)?;
    JIT.with(|j| *j.borrow_mut() = Some(jit));
    aot::set_compile_hook(hook);
    Ok(())
}
