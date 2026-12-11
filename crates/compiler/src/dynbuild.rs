use crate::codegen::{make_isa, IsaOptions};
use crate::link::{self, Runtime};
use crate::{BuildReport, CompileOptions, Timings};
use anyhow::{anyhow, bail, Result};
use cranelift_codegen::Context;
use cranelift_frontend::FunctionBuilderContext;
use cranelift_module::{DataDescription, Linkage, Module};
use overture_engine::bytecode::FuncCode;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

pub fn native_object(root: &Rc<FuncCode>, image: &[u8], inline_targets: &[Vec<usize>], cold: &[bool], split: &[bool], opts: &CompileOptions) -> Result<(Vec<u8>, Vec<Vec<u8>>)> {
    let _memo = crate::fast::plan::CaptureMemo::enter();
    let b3 = overture_base::options().build_backend == "b3";
    let flink = if b3 { Linkage::Import } else { Linkage::Local };
    let isa = make_isa(&IsaOptions {
        triple: opts.target.clone(),
        opt_speed: opts.optimize,
        pic: true,
        verify: opts.verify,
        native_cpu: opts.native_cpu,
        fast_regalloc: !opts.optimize,
        frame_pointers: overture_base::options().stack_frames,
    })?;
    let cold_isa = make_isa(&IsaOptions {
        triple: opts.target.clone(),
        opt_speed: opts.optimize && overture_base::options().build_compact_opt,
        pic: true,
        verify: opts.verify,
        native_cpu: opts.native_cpu,
        fast_regalloc: false,
        frame_pointers: overture_base::options().stack_frames,
    })?;
    let cc = isa.default_call_conv();
    let frontend = isa.frontend_config();
    let builder = cranelift_object::ObjectBuilder::new(isa, "ov_image", cranelift_module::default_libcall_names())?;
    let mut module = cranelift_object::ObjectModule::new(builder);
    if opts.parallel {
        crate::fast::defer_begin();
    }
    let step = crate::bc::declare_helpers(&mut module, cc)?;
    let helpers = crate::fast::declare_helpers(&mut module, cc)?;
    let all = overture_engine::aot::flatten(root);
    let mut ctx = Context::new();
    let mut fbc = FunctionBuilderContext::new();
    let mut entries = Vec::with_capacity(all.len());
    let mut variants: Vec<(usize, cranelift_module::FuncId)> = Vec::new();
    let mut site_rows: Vec<[Option<cranelift_module::DataId>; crate::fast::SITE_COLS]> = Vec::with_capacity(all.len());
    let mut tp = Instant::now();
    let predict_on = overture_base::options().opt_predict;
    let mut prediction = if predict_on { crate::fast::predict::run(&all) } else { crate::fast::predict::Prediction::default() };
    phase("predict", &mut tp);
    let facts = crate::fast::facts::analyze(&all);
    phase("facts", &mut tp);
    let fact_hints = if overture_base::options().build_aot { facts.merge_hints(&mut prediction, &all) } else { crate::fast::facts::speculate(&all).merge_hints(&mut prediction, &all) };
    if overture_base::log::enabled(overture_base::log::Level::Debug, "facts") {
        overture_base::log::debug("facts", format_args!("{} spec_hints={fact_hints}", facts.summary()));
    }
    if overture_base::log::enabled(overture_base::log::Level::Debug, "predict") {
        overture_base::log::debug("predict", format_args!("predict: {} shapes {:?}", prediction.shapes.len(), prediction.shapes));
        for (i, f) in prediction.funcs.iter().enumerate() {
            let h = f.hints.iter().filter(|x| **x != 0).count();
            if h > 0 || !f.props.is_empty() {
                overture_base::log::debug("predict", format_args!("predict: fn#{i} {} hints={h} props={:?}", all[i].name.to_string(), f.props));
            }
        }
    }
    let shape_tab = module.declare_data("ov_shape_table", Linkage::Export, true, false)?;
    let have_shapes = !prediction.shapes.is_empty();
    phase("hints", &mut tp);
    let definable: Vec<bool> = all.iter().map(|c| crate::fast::definable(c)).collect();
    phase("definable", &mut tp);
    for (i, ok) in definable.iter().enumerate() {
        if !*ok {
            crate::fast::report_fallback(&all[i], "aot");
            overture_base::log::debug("aot", format_args!("fn#{i} {} is not natively definable (interpreted)", all[i].name.to_string()));
            let mut why: Vec<String> = Vec::new();
            let c = &all[i];
            if c.args_slot.is_some() {
                why.push("args_slot".into());
            }
            if c.has_fields && c.kind != overture_engine::object::ClosureKind::ClassConstructor {
                why.push("has_fields".into());
            }
            if !matches!(c.kind, overture_engine::object::ClosureKind::Normal | overture_engine::object::ClosureKind::Arrow | overture_engine::object::ClosureKind::Method | overture_engine::object::ClosureKind::ClassConstructor | overture_engine::object::ClosureKind::DerivedConstructor) {
                why.push(format!("kind={:?}", c.kind));
            }
            for o in c.ops.iter() {
                if crate::fast::plan::effect(o).is_none() {
                    let n = format!("{o:?}");
                    let n = n.split('(').next().unwrap_or("").to_string();
                    if !why.contains(&n) {
                        why.push(n);
                    }
                }
            }
            overture_base::log::debug("aot", format_args!("  blockers: {why:?}"));
            for (pc, o) in all[i].ops.iter().enumerate() {
                overture_base::log::debug("aot", format_args!("  {pc}: {o:?}"));
            }
        }
    }
    let mut fids = Vec::with_capacity(all.len());
    let mut arities: Vec<Option<usize>> = Vec::with_capacity(all.len());
    for (i, ok) in definable.iter().enumerate() {
        fids.push(if *ok { Some(module.declare_function(&format!("overture_fast_{i}"), flink, &crate::fast::emit::fast_sig(cc))?) } else { None });
        arities.push(if *ok && !cold.get(i).copied().unwrap_or(false) { crate::fast::numeric_arity(&all[i]) } else { None });
    }
    if overture_base::options().dumps("names") {
        for (i, c) in all.iter().enumerate() {
            eprintln!("fn#{i} {} kind={:?} ops={}", c.name.to_string(), c.kind, c.ops.len());
        }
    }
    let sizes = overture_base::options().dumps("sizes");
    let mut kinds: overture_fast::fxmap::HashMap<cranelift_module::FuncId, (usize, u8)> = overture_fast::fxmap::HashMap::default();
    phase("arity", &mut tp);
    let compact: Vec<bool> = (0..all.len()).map(|i| cold.get(i).copied().unwrap_or(false)).collect();
    let _ = module.declare_data(overture_engine::inline_alloc::SYMBOL, Linkage::Import, true, false);
    let shapes = if have_shapes { Some(shape_tab) } else { None };
    let mut jobs: Vec<Job> = Vec::new();
    let mut job_of: Vec<Option<usize>> = vec![None; all.len()];
    overture_base::progress::phase("compile", "functions", all.len() as u64);
    for (i, code) in all.iter().enumerate() {
        overture_base::progress::advance(1);
        let Some(fid) = fids[i] else {
            site_rows.push([None; crate::fast::SITE_COLS]);
            continue;
        };
        let targets: Vec<_> = inline_targets[i].iter().map(|t| fids[*t].ok_or_else(|| anyhow!("inline target not definable"))).collect::<Result<_>>()?;
        let (calls, globals, props) = crate::fast::site_counts(code);
        let calls = site_data(&mut module, b3, "call", i, calls, crate::fast::CALL_STRIDE)?;
        let globals = site_data(&mut module, b3, "global", i, globals, crate::fast::GLOBAL_STRIDE)?;
        let props = site_data(&mut module, b3, "prop", i, props, crate::fast::PROP_STRIDE)?;
        let flag = site_data(&mut module, b3, "flag", i, 1, 8)?;
        let hot = site_data(&mut module, b3, "hot", i, 1, overture_engine::tier::HOT_SIZE)?;
        let prof = site_data(&mut module, b3, "prof", i, code.ops.len() * 2, 1)?;
        site_rows.push([calls, globals, props, hot, prof]);
        let mut pure = None;
        let mut num = None;
        if let Some(k) = arities[i].filter(|_| !compact[i]) {
            if crate::fast::pure_arity(code) == Some(k) {
                pure = Some((k, module.declare_function(&format!("ov_pure_{i}"), flink, &crate::fast::emit::pure_sig(cc, k))?));
            }
            num = Some((k, module.declare_function(&format!("ov_num_{i}"), flink, &crate::fast::emit::num_sig(cc, k))?));
        }
        if sizes {
            kinds.insert(fid, (i, 1));
            if let Some((_, p)) = pure {
                kinds.insert(p, (i, 2));
            }
            if let Some((_, n)) = num {
                kinds.insert(n, (i, 3));
            }
        }
        job_of[i] = Some(jobs.len());
        jobs.push(Job { i, fid, targets, sites: [calls, globals, props, flag, hot, prof], pure, num, compact: compact[i], split: split.get(i).copied().unwrap_or(false) });
    }
    phase("declare", &mut tp);
    let preds: Vec<Option<crate::fast::predict::FnPred>> = (0..all.len()).map(|i| prediction.funcs.get(i).map(|p| (**p).clone())).collect();
    let asm = overture_base::options().dumps("asm");
    let par = opts.parallel && !asm && !overture_base::options().dumps("ir") && !overture_base::options().dumps("ops");
    let near = near_calls(module.isa());
    let align = module.isa().function_alignment().minimum as u64;
    let t_ir = Instant::now();
    overture_base::progress::phase("codegen", "functions", jobs.len() as u64);
    let b3fmt = if b3 { Some(crate::obj::format_for(module.isa().triple())?) } else { None };
    let mut b3obj = crate::obj::Object::new(b3fmt.map_or(crate::obj::Arch::X64, |f| f.1));
    let results: Vec<JobDone> = if b3 {
        let done: Vec<B3Done> = if par {
            let image: &'static [u8] = Box::leak(image.to_vec().into_boxed_slice());
            let next = std::sync::atomic::AtomicUsize::new(0);
            let workers = rayon::current_num_threads().max(1).min(jobs.len().max(1));
            let (jobs_r, preds_r, next_r) = (&jobs, &preds, &next);
            let outs: Vec<Result<Vec<(usize, B3Done)>>> = std::thread::scope(|s| {
                let hs: Vec<_> = (0..workers)
                    .map(|_| {
                        std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, move || -> Result<Vec<(usize, B3Done)>> {
                            let root = overture_engine::image::decode(image).map_err(|e| anyhow!(e))?;
                            let codes = overture_engine::aot::flatten(&root);
                            let _memo = crate::fast::plan::CaptureMemo::enter();
                            let mut out = Vec::new();
                            loop {
                                let k = next_r.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                let Some(job) = jobs_r.get(k) else { break };
                                let code = codes.get(job.i).ok_or_else(|| anyhow!("image function {} missing", job.i))?;
                                let pred = preds_r[job.i].clone().map(Rc::new);
                                out.push((k, b3_job(code, job, &inline_targets[job.i], pred, have_shapes)?));
                                overture_base::progress::advance(1);
                            }
                            Ok(out)
                        })
                    })
                    .collect::<std::io::Result<Vec<_>>>()
                    .map(|v| v.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(anyhow!("codegen thread panicked")))).collect())
                    .unwrap_or_else(|e| vec![Err(anyhow!("cannot start codegen thread: {e}"))]);
                hs
            });
            let mut all_out: Vec<Option<B3Done>> = (0..jobs.len()).map(|_| None).collect();
            for o in outs {
                for (k, d) in o? {
                    all_out[k] = Some(d);
                }
            }
            all_out.into_iter().map(|d| d.ok_or_else(|| anyhow!("codegen job lost"))).collect::<Result<_>>()?
        } else {
            let mut v = Vec::with_capacity(jobs.len());
            for job in &jobs {
                let pred = preds[job.i].clone().map(Rc::new);
                v.push(b3_job(&all[job.i], job, &inline_targets[job.i], pred, have_shapes)?);
                overture_base::progress::advance(1);
            }
            v
        };
        let mut res = Vec::with_capacity(done.len());
        for (ok, funcs) in done {
            for (name, fid, code) in funcs {
                if crate::fast::pcmap::enabled() {
                    let rows = code.rows.iter().map(|(off, pc)| overture_engine::stackmap::Row { off: *off, pc: *pc }).collect();
                    crate::fast::pcmap::record(fid, crate::fast::pcmap::Unit { size: code.bytes.len(), rows });
                }
                b3obj.add_b3(&name, code)?;
            }
            res.push(JobDone { ok, compiled: Vec::new() });
        }
        res
    } else if par {
        let image: &'static [u8] = Box::leak(image.to_vec().into_boxed_slice());
        let decls = module.declarations();
        let isa = module.isa();
        let cold_isa: &dyn cranelift_codegen::isa::TargetIsa = &*cold_isa;
        let next = std::sync::atomic::AtomicUsize::new(0);
        let workers = rayon::current_num_threads().max(1).min(jobs.len().max(1));
        let (jobs_r, helpers_r, preds_r, next_r) = (&jobs, &helpers, &preds, &next);
        let outs: Vec<Result<Vec<(usize, JobDone)>>> = std::thread::scope(|s| {
            let hs: Vec<_> = (0..workers)
                .map(|_| {
                    std::thread::Builder::new()
                        .stack_size(64 << 20)
                        .spawn_scoped(s, move || -> Result<Vec<(usize, JobDone)>> {
                            let root = overture_engine::image::decode(image).map_err(|e| anyhow!(e))?;
                            let codes = overture_engine::aot::flatten(&root);
                            let _memo = crate::fast::plan::CaptureMemo::enter();
                            let mut proxy = Proxy { isa, decls };
                            let mut ctx = Context::new();
                            let mut fbc = FunctionBuilderContext::new();
                            crate::fast::defer_begin();
                            let mut out = Vec::new();
                            loop {
                                let k = next_r.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                let Some(job) = jobs_r.get(k) else { break };
                                let code = codes.get(job.i).ok_or_else(|| anyhow!("image function {} missing", job.i))?;
                                let pred = preds_r[job.i].clone().map(Rc::new);
                                let ok = emit_job(&mut proxy, &mut ctx, &mut fbc, helpers_r, code, job, pred, shapes, cc, frontend)?;
                                let funcs = take_jobs(job, frontend);
                                let mut compiled = Vec::with_capacity(funcs.len());
                                for (id, f) in funcs {
                                    compiled.push(compile_one(isa, cold_isa, near, job.compact && id == job.fid, id, f)?);
                                }
                                out.push((k, JobDone { ok, compiled }));
                                overture_base::progress::advance(1);
                            }
                            crate::fast::defer_take();
                            Ok(out)
                        })
                        .map_err(|e| anyhow!("cannot start codegen thread: {e}"))
                })
                .collect::<Result<Vec<_>>>()
                .map(|v| v.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(anyhow!("codegen thread panicked")))).collect())
                .unwrap_or_else(|e| vec![Err(e)]);
            hs
        });
        let mut all_out: Vec<Option<JobDone>> = (0..jobs.len()).map(|_| None).collect();
        for o in outs {
            for (k, d) in o? {
                all_out[k] = Some(d);
            }
        }
        all_out.into_iter().map(|d| d.ok_or_else(|| anyhow!("codegen job lost"))).collect::<Result<_>>()?
    } else {
        let mut res = Vec::with_capacity(jobs.len());
        for job in &jobs {
            crate::fast::defer_begin();
            let pred = preds[job.i].clone().map(Rc::new);
            let ok = emit_job(&mut module, &mut ctx, &mut fbc, &helpers, &all[job.i], job, pred, shapes, cc, frontend)?;
            let funcs = if asm { crate::fast::defer_take() } else { take_jobs(job, frontend) };
            let mut compiled = Vec::with_capacity(funcs.len());
            for (id, f) in funcs {
                compiled.push(compile_one(module.isa(), &*cold_isa, near, job.compact && id == job.fid, id, f)?);
            }
            res.push(JobDone { ok, compiled });
            overture_base::progress::advance(1);
        }
        res
    };
    let ir_time = t_ir.elapsed();
    let t_cg = Instant::now();
    let mut per: Vec<[usize; 4]> = if sizes { vec![[0; 4]; all.len()] } else { Vec::new() };
    let mut steppers: Vec<(usize, cranelift_module::FuncId)> = Vec::new();
    crate::fast::defer_begin();
    for (i, code) in all.iter().enumerate() {
        let fast_ok = job_of[i].is_some_and(|k| results[k].ok[0]);
        if fids[i].is_some() && !fast_ok {
            crate::fast::report_fallback(code, "aot-emit");
        }
        if !fast_ok {
            let id = module.declare_function(&format!("ov_native_{i}"), Linkage::Local, &crate::bc::native_sig(cc))?;
            crate::bc::define_function(&mut module, &mut ctx, &mut fbc, id, step, code, cc, frontend)?;
            if sizes {
                kinds.insert(id, (i, 0));
            }
            steppers.push((i, id));
        }
    }
    let step_jobs = crate::fast::defer_take();
    let step_compiled: Vec<Result<Compiled>> = {
        use rayon::prelude::*;
        let isa = module.isa();
        let cold_isa: &dyn cranelift_codegen::isa::TargetIsa = &*cold_isa;
        step_jobs.into_par_iter().map(|(id, f)| compile_one(isa, cold_isa, near, true, id, f)).collect()
    };
    let mut define = |module: &mut cranelift_object::ObjectModule, c: Compiled| -> Result<()> {
        let (id, bytes, relocs, unit) = c;
        if let Some((i, k)) = kinds.get(&id).filter(|_| sizes) {
            per[*i][*k as usize] += bytes.len();
        }
        module.define_function_bytes(id, align.max(16), &bytes, &relocs)?;
        if let Some(u) = unit {
            crate::fast::pcmap::record(id, u);
        }
        Ok(())
    };
    let mut step_of: Vec<Option<cranelift_module::FuncId>> = vec![None; all.len()];
    for (i, id) in &steppers {
        step_of[*i] = Some(*id);
    }
    let mut fast_of: Vec<Option<cranelift_module::FuncId>> = vec![None; all.len()];
    let mut num_of: Vec<Option<cranelift_module::FuncId>> = vec![None; all.len()];
    for (k, done) in results.into_iter().enumerate() {
        let job = &jobs[k];
        if done.ok[0] {
            variants.push((job.i, job.fid));
            fast_of[job.i] = Some(job.fid);
            if let (true, Some((_, p))) = (done.ok[1], job.pure) {
                variants.push((job.i, p));
            }
            if let (true, Some((_, n))) = (done.ok[2], job.num) {
                variants.push((job.i, n));
                num_of[job.i] = Some(n);
            }
        }
        for c in done.compiled {
            define(&mut module, c)?;
        }
    }
    for c in step_compiled {
        define(&mut module, c?)?;
    }
    for i in 0..all.len() {
        entries.push((step_of[i], fast_of[i], num_of[i]));
    }
    if sizes {
        let mut tot = [0usize; 4];
        for (i, p) in per.iter().enumerate() {
            let c = &all[i];
            let src = c.span.1.saturating_sub(c.span.0);
            eprintln!("size\t{i}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}", c.ops.len(), src, p[0], p[1], p[2], p[3], c.origin, c.name.to_string());
            for k in 0..4 {
                tot[k] += p[k];
            }
        }
        eprintln!("sizes: fns={} stepper={} fast={} pure={} num={} ir+cg={:?} rest={:?}", all.len(), tot[0], tot[1], tot[2], tot[3], ir_time, t_cg.elapsed());
    }
    define_stackmap(&mut module, &variants)?;
    let mut d = DataDescription::new();
    d.define(vec![0u8; site_rows.len() * crate::fast::SITE_COLS * 8].into_boxed_slice());
    d.set_align(8);
    for (i, row) in site_rows.iter().enumerate() {
        for (k, id) in row.iter().enumerate() {
            if let Some(id) = id {
                let r = module.declare_data_in_data(*id, &mut d);
                d.write_data_addr(((i * crate::fast::SITE_COLS + k) * 8) as u32, r, 0);
            }
        }
    }
    let st = module.declare_data("ov_site_table", Linkage::Export, false, false)?;
    module.define_data(st, &d)?;
    let mut blob: Vec<u8> = Vec::new();
    for t in inline_targets {
        blob.extend_from_slice(&(t.len() as u32).to_le_bytes());
        for x in t {
            blob.extend_from_slice(&(*x as u32).to_le_bytes());
        }
    }
    let tt = module.declare_data("ov_target_table", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define(blob.clone().into_boxed_slice());
    d.set_align(8);
    module.define_data(tt, &d)?;
    let ttl = module.declare_data("ov_target_table_len", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define((blob.len() as u64).to_le_bytes().to_vec().into_boxed_slice());
    d.set_align(8);
    module.define_data(ttl, &d)?;
    let mut d = DataDescription::new();
    d.define(vec![0u8; entries.len() * 24].into_boxed_slice());
    d.set_align(8);
    for (i, (id, fast, num)) in entries.iter().enumerate() {
        if let Some(id) = id {
            let r = module.declare_func_in_data(*id, &mut d);
            d.write_function_addr((i * 24) as u32, r);
        }
        if let Some(f) = fast {
            let r = module.declare_func_in_data(*f, &mut d);
            d.write_function_addr((i * 24 + 8) as u32, r);
        }
        if let Some(n) = num {
            let r = module.declare_func_in_data(*n, &mut d);
            d.write_function_addr((i * 24 + 16) as u32, r);
        }
    }
    let table = module.declare_data("ov_native_table", Linkage::Export, false, false)?;
    module.define_data(table, &d)?;
    let count = module.declare_data("ov_native_count", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define((entries.len() as u64).to_le_bytes().to_vec().into_boxed_slice());
    d.set_align(8);
    module.define_data(count, &d)?;
    let mut d = DataDescription::new();
    d.define(vec![0u8; opts.modules.len().max(1) * 8].into_boxed_slice());
    d.set_align(8);
    for (i, name) in opts.modules.iter().enumerate() {
        let sig = module.make_signature();
        let fid = module.declare_function(&format!("ov_feature_{name}"), Linkage::Import, &sig)?;
        let r = module.declare_func_in_data(fid, &mut d);
        d.write_function_addr((i * 8) as u32, r);
    }
    let ft = module.declare_data("ov_feature_table", Linkage::Export, false, false)?;
    module.define_data(ft, &d)?;
    let fc = module.declare_data("ov_feature_count", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define((opts.modules.len() as u64).to_le_bytes().to_vec().into_boxed_slice());
    d.set_align(8);
    module.define_data(fc, &d)?;
    let mut d = DataDescription::new();
    d.define(vec![0u8; prediction.shapes.len().max(1) * 8].into_boxed_slice());
    d.set_align(8);
    module.define_data(shape_tab, &d)?;
    let keys = crate::fast::predict::encode_shapes(&prediction);
    let sk = module.declare_data("ov_shape_keys", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define(keys.clone().into_boxed_slice());
    d.set_align(8);
    module.define_data(sk, &d)?;
    let skl = module.declare_data("ov_shape_keys_len", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define((keys.len() as u64).to_le_bytes().to_vec().into_boxed_slice());
    d.set_align(8);
    module.define_data(skl, &d)?;
    let prime = crate::fast::predict::encode_prime(&prediction, &all);
    let pr = module.declare_data("ov_prime", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define(prime.clone().into_boxed_slice());
    d.set_align(8);
    module.define_data(pr, &d)?;
    let prl = module.declare_data("ov_prime_len", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define((prime.len() as u64).to_le_bytes().to_vec().into_boxed_slice());
    d.set_align(8);
    module.define_data(prl, &d)?;
    let fb = facts.encode();
    let fd = module.declare_data("ov_facts", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define(fb.clone().into_boxed_slice());
    d.set_align(8);
    module.define_data(fd, &d)?;
    let fdl = module.declare_data("ov_facts_len", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define((fb.len() as u64).to_le_bytes().to_vec().into_boxed_slice());
    d.set_align(8);
    module.define_data(fdl, &d)?;
    emit_builtins(&mut module, opts)?;
    let pb = prelude_image(!opts.modules.iter().any(|m| m == "compile"))?;
    let pd = module.declare_data("ov_prelude", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define(pb.clone().into_boxed_slice());
    d.set_align(8);
    module.define_data(pd, &d)?;
    let pdl = module.declare_data("ov_prelude_len", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define((pb.len() as u64).to_le_bytes().to_vec().into_boxed_slice());
    d.set_align(8);
    module.define_data(pdl, &d)?;
    let baked = overture_base::options().baked();
    let ob = module.declare_data("ov_options", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define(baked.clone().into_bytes().into_boxed_slice());
    d.set_align(8);
    module.define_data(ob, &d)?;
    let obl = module.declare_data("ov_options_len", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define((baked.len() as u64).to_le_bytes().to_vec().into_boxed_slice());
    d.set_align(8);
    module.define_data(obl, &d)?;
    let lay = module.declare_data("ov_layout", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    let bytes = crate::fast::layout().map(|l| l.to_bytes()).unwrap_or_default();
    d.define(bytes.into_boxed_slice());
    d.set_align(8);
    module.define_data(lay, &d)?;
    let laylen = module.declare_data("ov_layout_len", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define((crate::fast::layout().map(|_| overture_engine::layout::SIZE).unwrap_or(0) as u64).to_le_bytes().to_vec().into_boxed_slice());
    d.set_align(8);
    module.define_data(laylen, &d)?;
    let data = module.declare_data("ov_image", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define(image.to_vec().into_boxed_slice());
    d.set_align(8);
    module.define_data(data, &d)?;
    let len = module.declare_data("ov_image_len", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define((image.len() as u64).to_le_bytes().to_vec().into_boxed_slice());
    d.set_align(8);
    module.define_data(len, &d)?;
    if sizes {
        eprintln!("data: image={} keys={} prime={} facts={} prelude={} options={}", image.len(), keys.len(), prime.len(), fb.len(), pb.len(), baked.len());
    }
    let main = module.finish().emit().map_err(|e| anyhow!("object emission failed: {e}"))?;
    let mut extra = Vec::new();
    if let (false, Some((format, _))) = (b3obj.is_empty(), b3fmt) {
        extra.push(b3obj.write(format)?);
    }
    Ok((main, extra))
}

type B3Done = ([bool; 3], Vec<(String, cranelift_module::FuncId, crate::fast::b3emit::backend::ObjCode)>);

fn b3_job(code: &FuncCode, job: &Job, targets: &[usize], pred: Option<Rc<crate::fast::predict::FnPred>>, have_shapes: bool) -> Result<B3Done> {
    let mut out = Vec::new();
    use crate::fast::b3emit::backend::Target;
    use crate::fast::b3emit::define as b3;
    let i = job.i;
    let name = |k: &str, d: Option<cranelift_module::DataId>| d.map(|_| format!("ov_{k}_cache_{i}"));
    let [calls, globals, props, flag, hot, prof] = job.sites;
    let sd = b3::Packed {
        calls: name("call", calls),
        globals: name("global", globals),
        props: name("prop", props),
        flag: name("flag", flag),
        hot: name("hot", hot),
        prof: name("prof", prof),
        shapes: have_shapes.then(|| "ov_shape_table".to_string()),
        pred,
        compact: job.compact,
        split: job.split,
        root: i == 0,
    };
    let sites = b3::Sites::Packed(&sd);
    let targets: Vec<String> = targets.iter().map(|t| format!("overture_fast_{t}")).collect();
    let cc = crate::fast::b3emit::cl::isa::CallConv::host();
    let mut emit = |fname: String, fid: cranelift_module::FuncId, built: b3::Built| -> Result<bool> {
        let ok = built.ok;
        let code = b3::compile_object(built)?;
        out.push((fname, fid, code));
        Ok(ok)
    };
    let fast = match b3::define(Target::Object, code, Some(&sites), &targets, b3::Mode::Fast)? {
        Some(b) => emit(format!("overture_fast_{i}"), job.fid, b)?,
        None => false,
    };
    let mut pure = false;
    let mut num = false;
    if let Some((k, pid)) = job.pure {
        let fname = format!("ov_pure_{i}");
        let built = if fast { b3::define(Target::Object, code, Some(&sites), &targets, b3::Mode::Pure { arity: k, this: fname.clone() })? } else { None };
        pure = match built {
            Some(b) => emit(fname, pid, b)?,
            None => {
                let sig = b3::signature(&b3::Mode::Pure { arity: k, this: String::new() }, cc);
                emit(fname, pid, b3::Built { session: b3::trap_stub(Target::Object, sig), ok: false })?
            }
        };
    }
    if let Some((k, nid)) = job.num {
        let fname = format!("ov_num_{i}");
        let pure_target = pure.then(|| format!("ov_pure_{i}"));
        let built = if fast { b3::define(Target::Object, code, Some(&sites), &targets, b3::Mode::Num { arity: k, pure_target })? } else { None };
        num = match built {
            Some(b) => emit(fname, nid, b)?,
            None => {
                let sig = b3::signature(&b3::Mode::Num { arity: k, pure_target: None }, cc);
                emit(fname, nid, b3::Built { session: b3::trap_stub(Target::Object, sig), ok: false })?
            }
        };
    }
    drop(emit);
    Ok(([fast, pure, num], out))
}

type Compiled = (cranelift_module::FuncId, Vec<u8>, Vec<cranelift_module::ModuleReloc>, Option<crate::fast::pcmap::Unit>);

struct Job {
    i: usize,
    fid: cranelift_module::FuncId,
    targets: Vec<cranelift_module::FuncId>,
    sites: [Option<cranelift_module::DataId>; 6],
    pure: Option<(usize, cranelift_module::FuncId)>,
    num: Option<(usize, cranelift_module::FuncId)>,
    compact: bool,
    split: bool,
}

struct JobDone {
    ok: [bool; 3],
    compiled: Vec<Compiled>,
}

struct Proxy<'a> {
    isa: &'a dyn cranelift_codegen::isa::TargetIsa,
    decls: &'a cranelift_module::ModuleDeclarations,
}

impl Module for Proxy<'_> {
    fn isa(&self) -> &dyn cranelift_codegen::isa::TargetIsa {
        self.isa
    }

    fn declarations(&self) -> &cranelift_module::ModuleDeclarations {
        self.decls
    }

    fn declare_function(&mut self, name: &str, _linkage: Linkage, _signature: &cranelift_codegen::ir::Signature) -> cranelift_module::ModuleResult<cranelift_module::FuncId> {
        match self.decls.get_name(name) {
            Some(cranelift_module::FuncOrDataId::Func(id)) => Ok(id),
            _ => Err(cranelift_module::ModuleError::Undeclared(name.to_string())),
        }
    }

    fn declare_anonymous_function(&mut self, _signature: &cranelift_codegen::ir::Signature) -> cranelift_module::ModuleResult<cranelift_module::FuncId> {
        Err(cranelift_module::ModuleError::Undeclared("anonymous function".into()))
    }

    fn declare_data(&mut self, name: &str, _linkage: Linkage, _writable: bool, _tls: bool) -> cranelift_module::ModuleResult<cranelift_module::DataId> {
        match self.decls.get_name(name) {
            Some(cranelift_module::FuncOrDataId::Data(id)) => Ok(id),
            _ => Err(cranelift_module::ModuleError::Undeclared(name.to_string())),
        }
    }

    fn declare_anonymous_data(&mut self, _writable: bool, _tls: bool) -> cranelift_module::ModuleResult<cranelift_module::DataId> {
        Err(cranelift_module::ModuleError::Undeclared("anonymous data".into()))
    }

    fn define_function_with_control_plane(&mut self, _func: cranelift_module::FuncId, _ctx: &mut Context, _ctrl_plane: &mut cranelift_codegen::control::ControlPlane) -> cranelift_module::ModuleResult<()> {
        Err(cranelift_module::ModuleError::Undeclared("direct definition in a codegen worker".into()))
    }

    fn define_function_bytes(&mut self, _func_id: cranelift_module::FuncId, _alignment: u64, _bytes: &[u8], _relocs: &[cranelift_module::ModuleReloc]) -> cranelift_module::ModuleResult<()> {
        Err(cranelift_module::ModuleError::Undeclared("direct definition in a codegen worker".into()))
    }

    fn define_data(&mut self, _data_id: cranelift_module::DataId, _data: &DataDescription) -> cranelift_module::ModuleResult<()> {
        Err(cranelift_module::ModuleError::Undeclared("direct definition in a codegen worker".into()))
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_job<M: Module>(
    module: &mut M,
    ctx: &mut Context,
    fbc: &mut FunctionBuilderContext,
    helpers: &overture_fast::fxmap::HashMap<&'static str, cranelift_module::FuncId>,
    code: &FuncCode,
    job: &Job,
    pred: Option<Rc<crate::fast::predict::FnPred>>,
    shapes: Option<cranelift_module::DataId>,
    cc: cranelift_codegen::isa::CallConv,
    frontend: cranelift_codegen::isa::TargetFrontendConfig,
) -> Result<[bool; 3]> {
    let [calls, globals, props, flag, hot, prof] = job.sites;
    let sd = crate::fast::SiteData { calls, globals, props, flag, hot, prof, shapes, pred, compact: job.compact, split: job.split };
    let sites = crate::fast::Sites::Packed(&sd);
    let fast = crate::fast::define(module, ctx, fbc, job.fid, helpers, code, cc, frontend, Some(&sites), &job.targets, crate::fast::Mode::Fast)?;
    let mut pure = false;
    let mut num = false;
    if fast {
        if let Some((k, pid)) = job.pure {
            pure = crate::fast::define(module, ctx, fbc, pid, helpers, code, cc, frontend, Some(&sites), &job.targets, crate::fast::Mode::Pure { arity: k, this_id: pid })?;
        }
        if let Some((k, nid)) = job.num {
            let pure_target = if pure { job.pure.map(|p| p.1) } else { None };
            num = crate::fast::define(module, ctx, fbc, nid, helpers, code, cc, frontend, Some(&sites), &job.targets, crate::fast::Mode::Num { arity: k, pure_target })?;
        }
    }
    Ok([fast, pure, num])
}

fn trap_stub(sig: cranelift_codegen::ir::Signature, frontend: cranelift_codegen::isa::TargetFrontendConfig) -> cranelift_codegen::ir::Function {
    use cranelift_codegen::ir::InstBuilder;
    let mut f = cranelift_codegen::ir::Function::with_name_signature(cranelift_codegen::ir::UserFuncName::default(), sig);
    let mut fbc = FunctionBuilderContext::new();
    {
        let mut b = cranelift_frontend::FunctionBuilder::new(&mut f, &mut fbc);
        let blk = b.create_block();
        b.append_block_params_for_function_params(blk);
        b.switch_to_block(blk);
        b.ins().trap(cranelift_codegen::ir::TrapCode::unwrap_user(7));
        b.seal_all_blocks();
        b.finalize(frontend);
    }
    f
}

fn take_jobs(job: &Job, frontend: cranelift_codegen::isa::TargetFrontendConfig) -> Vec<(cranelift_module::FuncId, cranelift_codegen::ir::Function)> {
    let mut funcs = crate::fast::defer_take();
    crate::fast::defer_begin();
    let cc = frontend.default_call_conv;
    let want = [job.pure.map(|(k, id)| (id, crate::fast::emit::pure_sig(cc, k))), job.num.map(|(k, id)| (id, crate::fast::emit::num_sig(cc, k)))];
    for (id, sig) in want.into_iter().flatten() {
        if !funcs.iter().any(|(f, _)| *f == id) {
            funcs.push((id, trap_stub(sig, frontend)));
        }
    }
    funcs
}

fn merge_returns(func: &mut cranelift_codegen::ir::Function) {
    use cranelift_codegen::cursor::{Cursor, FuncCursor};
    use cranelift_codegen::ir::{BlockArg, InstBuilder, Opcode};
    let mut rets = Vec::new();
    for b in func.layout.blocks() {
        if let Some(i) = func.layout.last_inst(b) {
            if func.dfg.insts[i].opcode() == Opcode::Return {
                rets.push(i);
            }
        }
    }
    if rets.len() < 2 {
        return;
    }
    let rb = func.dfg.make_block();
    let tys: Vec<_> = func.signature.returns.iter().map(|r| r.value_type).collect();
    let params: Vec<cranelift_codegen::ir::Value> = tys.iter().map(|t| func.dfg.append_block_param(rb, *t)).collect();
    for i in rets {
        let args: Vec<BlockArg> = func.dfg.inst_args(i).iter().map(|v| BlockArg::Value(*v)).collect();
        func.replace(i).jump(rb, &args);
    }
    func.layout.append_block(rb);
    let mut cur = FuncCursor::new(func).at_bottom(rb);
    cur.ins().return_(&params);
}

fn compile_one(isa: &dyn cranelift_codegen::isa::TargetIsa, cold_isa: &dyn cranelift_codegen::isa::TargetIsa, near: bool, cold: bool, id: cranelift_module::FuncId, mut func: cranelift_codegen::ir::Function) -> Result<Compiled> {
    if near {
        for (_, f) in func.dfg.ext_funcs.iter_mut() {
            f.colocated = true;
        }
    }
    if cold && overture_base::options().build_merge_returns {
        merge_returns(&mut func);
    }
    let mut c = Context::for_function(func);
    let casm = overture_base::options().dumps("casm");
    if casm {
        c.set_disasm(true);
    }
    let target = if cold { cold_isa } else { isa };
    if let Err(e) = c.compile(target, &mut cranelift_codegen::control::ControlPlane::default()) {
        return Err(anyhow!("codegen failed: {:?}", e.inner));
    }
    let code = c.compiled_code().ok_or_else(|| anyhow!("no compiled code"))?;
    if casm {
        if let Some(v) = &code.vcode {
            eprintln!("== fn {} cold={cold} bytes={}\n{v}", id.as_u32(), code.code_buffer().len());
        }
    }
    let relocs = code.buffer.relocs().iter().map(|r| cranelift_module::ModuleReloc::from_mach_reloc(r, &c.func, id)).collect();
    let unit = crate::fast::pcmap::enabled().then(|| crate::fast::pcmap::unit_of(&c.func, code));
    Ok((id, code.code_buffer().to_vec(), relocs, unit))
}

fn near_calls(isa: &dyn cranelift_codegen::isa::TargetIsa) -> bool {
    let t = isa.triple();
    matches!(t.architecture, target_lexicon::Architecture::X86_64) && t.operating_system == target_lexicon::OperatingSystem::Windows && overture_base::options().build_near_calls
}

fn phase(name: &str, t: &mut Instant) {
    if overture_base::options().dumps("phases") {
        eprintln!("phase {name} {:?}", t.elapsed());
    }
    *t = Instant::now();
}

fn dep_bounds(src: &str) -> Vec<(u32, bool)> {
    let mut bounds: Vec<(u32, bool)> = Vec::new();
    let pat = "\n__def(";
    let mut at = 0;
    while let Some(k) = src[at..].find(pat) {
        let start = at + k + 1;
        at = start + pat.len() - 1;
        let rest = &src[at..];
        let Some(q) = rest.find('"') else { continue };
        let tail = &rest[q + 1..];
        let Some(e) = tail.find('"') else { continue };
        let path = &tail[..e];
        let dep = path.contains("/node_modules/") || path.contains("\\node_modules\\") || path.starts_with("std:") || path.starts_with("missing:");
        bounds.push((start as u32, dep));
    }
    bounds
}

fn compact_set(all: &[Rc<FuncCode>]) -> (Vec<bool>, Vec<bool>) {
    let n = all.len();
    let o = overture_base::options();
    let none = || (vec![false; n], vec![false; n]);
    match o.build_compact.as_str() {
        "all" => return (vec![true; n], vec![false; n]),
        "deps" => {}
        _ => return none(),
    }
    let Some(root) = all.first() else { return none() };
    let bounds = dep_bounds(&root.source);
    if bounds.is_empty() {
        return none();
    }
    let own = |c: &FuncCode| Rc::ptr_eq(&c.source, &root.source) || c.source.len() == root.source.len();
    let mut region: Vec<Option<usize>> = vec![None; n];
    let mut wrapper = vec![false; n];
    let mut first: overture_fast::fxmap::HashMap<usize, usize> = overture_fast::fxmap::HashMap::default();
    for (i, c) in all.iter().enumerate() {
        if !own(c) {
            continue;
        }
        let k = bounds.partition_point(|b| b.0 <= c.span.0);
        if bounds.get(k).is_some_and(|b| b.0 < c.span.1) {
            wrapper[i] = true;
            continue;
        }
        if k == 0 {
            continue;
        }
        region[i] = Some(k - 1);
        let e = first.entry(k - 1).or_insert(i);
        let cur = &all[*e];
        if c.span.0 < cur.span.0 || (c.span.0 == cur.span.0 && c.span.1 > cur.span.1) {
            *e = i;
        }
    }
    let dep = |i: usize| region[i].is_some_and(|r| bounds[r].1);
    if !(o.build_aot || !o.tier_enabled) {
        let cold = (0..n).map(|i| wrapper[i] || dep(i)).collect();
        return (cold, vec![false; n]);
    }
    let mut cold = vec![false; n];
    let mut split = vec![false; n];
    for i in 0..n {
        let init = wrapper[i] || (dep(i) && region[i].and_then(|r| first.get(&r)) == Some(&i));
        if !init {
            continue;
        }
        if crate::fast::outside_loops(&all[i]).iter().all(|x| *x) {
            cold[i] = true;
        } else {
            split[i] = true;
        }
    }
    (cold, split)
}

fn emit_builtins<M: Module>(module: &mut M, opts: &CompileOptions) -> Result<()> {
    let all: Vec<String> = overture_engine::strip::KEYS.iter().map(|k| k.to_string()).collect();
    let keys = opts.builtins.as_ref().unwrap_or(&all);
    let mut entries: Vec<(u64, &String)> = keys.iter().map(|k| (overture_engine::strip::key_hash(k), k)).collect();
    entries.sort_by_key(|e| e.0);
    let mut d = DataDescription::new();
    let mut bytes = vec![0u8; entries.len().max(1) * 16];
    for (i, (h, _)) in entries.iter().enumerate() {
        bytes[i * 16..i * 16 + 8].copy_from_slice(&h.to_le_bytes());
    }
    d.define(bytes.into_boxed_slice());
    d.set_align(8);
    for (i, (_, k)) in entries.iter().enumerate() {
        let sig = module.make_signature();
        let fid = module.declare_function(&format!("ov_bi_{k}"), Linkage::Import, &sig)?;
        let r = module.declare_func_in_data(fid, &mut d);
        d.write_function_addr((i * 16 + 8) as u32, r);
    }
    let t = module.declare_data("ov_bi_table", Linkage::Export, false, false)?;
    module.define_data(t, &d)?;
    let c = module.declare_data("ov_bi_count", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define((entries.len() as u64).to_le_bytes().to_vec().into_boxed_slice());
    d.set_align(8);
    module.define_data(c, &d)?;
    let r = module.declare_data("ov_bi_removed", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    let mut blob = opts.removed_builtins.as_bytes().to_vec();
    blob.push(0);
    d.define(blob.into_boxed_slice());
    module.define_data(r, &d)?;
    let rl = module.declare_data("ov_bi_removed_len", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define((opts.removed_builtins.len() as u64).to_le_bytes().to_vec().into_boxed_slice());
    d.set_align(8);
    module.define_data(rl, &d)?;
    Ok(())
}

fn prelude_image(precompile: bool) -> Result<Vec<u8>> {
    let mut out = vec![0u8; 8];
    if !precompile {
        return Ok(out);
    }
    let srcs = overture_engine::builtins::prelude::named_sources();
    out[..4].copy_from_slice(&(srcs.len() as u32).to_le_bytes());
    for (name, s) in srcs {
        let code = overture_engine::compiler::compile_script_in(s, Rc::from(overture_engine::builtins::prelude::ORIGIN)).map_err(|e| anyhow!("prelude {name}: {}", e.0))?;
        let img = overture_engine::image::encode(&code).map_err(|e| anyhow!(e))?;
        out.extend_from_slice(&(img.len() as u32).to_le_bytes());
        out.extend_from_slice(&img);
    }
    Ok(out)
}

fn devirtualize(tree: crate::fast::inline::Tree, cold: &[bool]) -> Result<crate::fast::inline::Tree> {
    let o = overture_base::options();
    let fb = o.opt_inline && o.tier_fb_inline;
    let mut tree = tree;
    if o.opt_facts && fb {
        let all = overture_engine::aot::flatten(&tree.root);
        let memo = crate::fast::plan::CaptureMemo::enter();
        let facts = crate::fast::facts::speculate(&all);
        let definable: Vec<bool> = all.iter().map(|c| crate::fast::definable(c)).collect();
        let chosen: Vec<Vec<(usize, usize)>> = (0..all.len())
            .map(|i| {
                if !definable[i] || cold.get(i).copied().unwrap_or(false) {
                    return Vec::new();
                }
                let Some(ff) = facts.func(i) else { return Vec::new() };
                let mut v: Vec<(usize, usize)> = ff.callee.iter().map(|(pc, t)| (*pc as usize, *t as usize)).filter(|(_, t)| *t != i && definable[*t]).collect();
                v.sort();
                v
            })
            .collect();
        drop(memo);
        let (t2, n, _) = crate::fast::inline::expand_chosen(&tree.root, &tree.targets, &chosen);
        overture_base::log::debug("facts", format_args!("facts: devirtualized_sites={n} spec {}", facts.summary()));
        tree = t2;
    }
    Ok(tree)
}

fn define_stackmap<M: Module>(module: &mut M, variants: &[(usize, cranelift_module::FuncId)]) -> Result<()> {
    const ENTRY: usize = 24;
    let mut entries: Vec<(usize, cranelift_module::FuncId, crate::fast::pcmap::Unit)> = Vec::new();
    for (i, id) in variants {
        if let Some(u) = crate::fast::pcmap::take(*id) {
            entries.push((*i, *id, u));
        }
    }
    let mut rows: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; (entries.len() * ENTRY).max(8)];
    let mut at = 0u32;
    for (n, (fidx, _, unit)) in entries.iter().enumerate() {
        let base = n * ENTRY + 8;
        buf[base..base + 4].copy_from_slice(&(unit.size as u32).to_le_bytes());
        buf[base + 4..base + 8].copy_from_slice(&(*fidx as u32).to_le_bytes());
        buf[base + 8..base + 12].copy_from_slice(&at.to_le_bytes());
        let rs: Vec<overture_engine::stackmap::Row> = unit.rows.iter().map(|r| overture_engine::stackmap::Row { off: r.off, pc: r.pc }).collect();
        overture_engine::stackmap::pack(&rs, &mut rows);
        buf[base + 12..base + 16].copy_from_slice(&(rows.len() as u32 - at).to_le_bytes());
        at = rows.len() as u32;
    }
    let mut d = DataDescription::new();
    d.define(buf.into_boxed_slice());
    d.set_align(8);
    for (n, (_, id, _)) in entries.iter().enumerate() {
        let r = module.declare_func_in_data(*id, &mut d);
        d.write_function_addr((n * ENTRY) as u32, r);
    }
    let table = module.declare_data("ov_stackmap", Linkage::Export, false, false)?;
    module.define_data(table, &d)?;
    let tab = module.declare_data("ov_stackmap_tab", Linkage::Export, false, false)?;
    if overture_base::options().dumps("sizes") {
        eprintln!("data: stackmap entries={} rows_bytes={}", entries.len(), rows.len());
    }
    let mut d = DataDescription::new();
    rows.resize(rows.len().max(8), 0);
    d.define(rows.into_boxed_slice());
    d.set_align(1);
    module.define_data(tab, &d)?;
    let count = module.declare_data("ov_stackmap_count", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define((entries.len() as u64).to_le_bytes().to_vec().into_boxed_slice());
    module.define_data(count, &d)?;
    Ok(())
}

fn site_data<M: Module>(module: &mut M, export: bool, kind: &str, func: usize, n: usize, size: usize) -> Result<Option<cranelift_module::DataId>> {
    if n == 0 {
        return Ok(None);
    }
    let id = module.declare_data(&format!("ov_{kind}_cache_{func}"), if export { Linkage::Export } else { Linkage::Local }, true, false)?;
    let mut d = DataDescription::new();
    d.define_zeroinit(n * size);
    d.set_align(8);
    module.define_data(id, &d)?;
    Ok(Some(id))
}

fn drop_completion_value(root: &mut Rc<FuncCode>) {
    if let Some(c) = Rc::get_mut(root) {
        for op in c.ops.iter_mut() {
            match op {
                overture_engine::bytecode::Op::StashRet => *op = overture_engine::bytecode::Op::Pop,
                overture_engine::bytecode::Op::UnstashRet => *op = overture_engine::bytecode::Op::Undefined,
                _ => {}
            }
        }
    }
}

pub const MODULES: [&str; 12] = ["tls", "sqlite", "compress", "password", "pubcrypto", "ffi", "wasm", "bundler", "intl", "ui", "compile", "jit"];

fn module_of(t: &str) -> Option<&'static str> {
    Some(match t {
        "ffi" => "ffi",
        "wasm" => "wasm",
        "overture:ui" => "ui",
        "Intl" | "Temporal" => "intl",
        _ if t.starts_with("sqlite.") => "sqlite",
        _ if t.starts_with("zlib.") => "compress",
        _ if t.starts_with("password.") => "password",
        _ if t.starts_with("net.tls") => "tls",
        _ if t.starts_with("crypto.aes") || t.starts_with("crypto.ec") || t.starts_with("crypto.ed25519") || t.starts_with("crypto.rsa") => "pubcrypto",
        _ if t.starts_with("bundler.") => "bundler",
        _ => return None,
    })
}

fn collect_modules(code: &FuncCode, out: &mut std::collections::BTreeSet<&'static str>) {
    for s in &code.strs {
        if let Some(m) = module_of(&s.to_rust()) {
            out.insert(m);
        }
    }
    for f in &code.funcs {
        collect_modules(f, out);
    }
}

pub fn ui_linked() -> bool {
    crate::link::module_available("ui")
}

pub fn required_modules(code: &FuncCode, force_intl: bool, eval: bool) -> Result<Vec<String>> {
    let o = overture_base::options();
    let mut set = std::collections::BTreeSet::new();
    collect_modules(code, &mut set);
    if force_intl {
        set.insert("intl");
    }
    for m in &o.runtime_features {
        match MODULES.iter().find(|k| **k == m.as_str()) {
            Some(k) => {
                set.insert(*k);
            }
            None => bail!("unknown runtime module `{m}` (known: {})", MODULES.join(", ")),
        }
    }
    if set.contains("ui") && !crate::link::module_available("ui") {
        set.remove("ui");
    }
    if set.contains("ui") {
        set.insert("ffi");
    }
    if o.runtime_eval && !o.build_aot && eval {
        set.insert("compile");
    }
    if o.runtime_jit && !o.build_aot {
        set.insert("jit");
    }
    Ok(set.into_iter().map(String::from).collect())
}

pub struct Prepared {
    pub text: String,
    pub modules: usize,
    pub builtins: Vec<String>,
}

pub fn prepare(src: &Path) -> Result<Prepared> {
    let text = std::fs::read_to_string(src).map_err(|e| anyhow!("cannot read {}: {e}", src.display()))?;
    if crate::bundler::is_script_only(src, &text) {
        return Ok(Prepared { text, modules: 1, builtins: Vec::new() });
    }
    let b = {
        let o = overture_base::options();
        let mut bo = crate::bundler::BundleOptions::default();
        bo.dce = o.opt_dce;
        bo.adce = o.opt_adce || o.build_aot;
        crate::bundler::bundle(src, &bo)?
    };
    Ok(Prepared { text: b.code, modules: b.modules, builtins: b.builtins })
}

pub fn build_executable(src: &Path, out: &Path, opts: &CompileOptions, force_intl: bool) -> Result<BuildReport> {
    let mut tp = Instant::now();
    overture_base::progress::phase("bundle", "", 0);
    let text = prepare(src)?.text;
    overture_base::progress::phase("parse", "", 0);
    phase("bundle", &mut tp);
    let t0 = Instant::now();
    let origin: Rc<str> = Rc::from(std::path::absolute(src).unwrap_or_else(|_| src.to_path_buf()).to_string_lossy().as_ref());
    let selfhost = overture_base::options().opt_selfhost;
    let mut code = overture_engine::compiler::compile_script_with(&text, origin, selfhost).map_err(|e| anyhow!("{}", e.0))?;
    phase("compile", &mut tp);
    drop_completion_value(&mut code);
    crate::fast::inline::set_lto(opts.lto);
    let (cold, split) = compact_set(&overture_engine::aot::flatten(&code));
    let tree = crate::fast::inline::expand_tree_cold(&code, &cold);
    phase("inline", &mut tp);
    let tree = devirtualize(tree, &cold)?;
    phase("devirtualize", &mut tp);
    let code = tree.root;
    let image = overture_engine::image::encode(&code).map_err(|e| anyhow!(e))?;
    phase("image", &mut tp);
    let mut t = Timings::default();
    t.parse = t0.elapsed();
    let t1 = Instant::now();
    let facts = crate::strip::analyze(&code);
    let strip = crate::strip::enabled(&facts);
    let modules = required_modules(&code, force_intl, !strip || facts.eval)?;
    if overture_base::options().dumps("phases") {
        eprintln!("modules {modules:?}");
    }
    let mut opts = opts.clone();
    opts.modules = modules.clone();
    if strip {
        let p = crate::strip::plan(Some(&facts));
        if overture_base::options().dumps("phases") {
            eprintln!("builtins kept {} of {}", p.kept.len(), overture_engine::strip::KEYS.len());
        }
        opts.builtins = Some(p.kept.iter().map(|k| k.to_string()).collect());
        opts.removed_builtins = p.removed;
    }
    let (obj, extra) = native_object(&code, &image, &tree.targets, &cold, &split, &opts)?;
    t.codegen = t1.elapsed();
    let t2 = Instant::now();
    overture_base::progress::phase("link", "", 0);
    let exe = link::link_with_extra(&obj, &extra, out, opts.target.as_deref(), Runtime::Dynamic, &modules)?;
    t.link = t2.elapsed();
    Ok(BuildReport { timings: t, object_bytes: obj.len() + extra.iter().map(|e| e.len()).sum::<usize>(), exe })
}
