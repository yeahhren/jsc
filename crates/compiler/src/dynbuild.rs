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

pub fn native_object(root: &Rc<FuncCode>, image: &[u8], inline_targets: &[Vec<usize>], opts: &CompileOptions) -> Result<Vec<u8>> {
    let isa = make_isa(&IsaOptions {
        triple: opts.target.clone(),
        opt_speed: opts.optimize,
        pic: true,
        verify: opts.verify,
        native_cpu: opts.native_cpu,
        fast_regalloc: !opts.optimize,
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
    let predict_on = overture_base::options().opt_predict;
    let mut prediction = if predict_on { crate::fast::predict::run(&all) } else { crate::fast::predict::Prediction::default() };
    let facts = crate::fast::facts::analyze(&all);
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
    let definable: Vec<bool> = all.iter().map(|c| crate::fast::definable(c)).collect();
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
        fids.push(if *ok { Some(module.declare_function(&format!("overture_fast_{i}"), Linkage::Local, &crate::fast::emit::fast_sig(cc))?) } else { None });
        arities.push(if *ok { crate::fast::numeric_arity(&all[i]) } else { None });
    }
    if overture_base::options().dumps("names") {
        for (i, c) in all.iter().enumerate() {
            eprintln!("fn#{i} {} kind={:?} ops={}", c.name.to_string(), c.kind, c.ops.len());
        }
    }
    overture_base::progress::phase("compile", "functions", all.len() as u64);
    for (i, code) in all.iter().enumerate() {
        overture_base::progress::advance(1);
        let id = module.declare_function(&format!("ov_native_{i}"), Linkage::Local, &crate::bc::native_sig(cc))?;
        crate::bc::define_function(&mut module, &mut ctx, &mut fbc, id, step, code, cc, frontend)?;
        let mut fast = None;
        let mut num = None;
        if let Some(fid) = fids[i] {
            let targets: Vec<_> = inline_targets[i].iter().map(|t| fids[*t].ok_or_else(|| anyhow!("inline target not definable"))).collect::<Result<_>>()?;
            let (calls, globals, props) = crate::fast::site_counts(code);
            let calls = site_data(&mut module, "call", i, calls, crate::fast::CALL_STRIDE)?;
            let globals = site_data(&mut module, "global", i, globals, crate::fast::GLOBAL_STRIDE)?;
            let props = site_data(&mut module, "prop", i, props, crate::fast::PROP_STRIDE)?;
            let flag = site_data(&mut module, "flag", i, 1, 8)?;
            let hot = site_data(&mut module, "hot", i, 1, overture_engine::tier::HOT_SIZE)?;
            let prof = site_data(&mut module, "prof", i, code.ops.len() * 2, 1)?;
            site_rows.push([calls, globals, props, hot, prof]);
            let sd = crate::fast::SiteData { calls, globals, props, flag, hot, prof, shapes: if have_shapes { Some(shape_tab) } else { None }, pred: prediction.funcs.get(i).cloned() };
            let sites = crate::fast::Sites::Packed(&sd);
            let done = crate::fast::define(&mut module, &mut ctx, &mut fbc, fid, &helpers, code, cc, frontend, Some(&sites), &targets, crate::fast::Mode::Fast)?;
            if !done {
                crate::fast::report_fallback(code, "aot-emit");
            }
            if done {
                fast = Some(fid);
                variants.push((i, fid));
                if let Some(k) = arities[i] {
                    let mut pure_id = None;
                    if crate::fast::pure_arity(code) == Some(k) {
                        let pid = module.declare_function(&format!("ov_pure_{i}"), Linkage::Local, &crate::fast::emit::pure_sig(cc, k))?;
                        if crate::fast::define(&mut module, &mut ctx, &mut fbc, pid, &helpers, code, cc, frontend, Some(&sites), &targets, crate::fast::Mode::Pure { arity: k, this_id: pid })? {
                            pure_id = Some(pid);
                            variants.push((i, pid));
                        }
                    }
                    let nid = module.declare_function(&format!("ov_num_{i}"), Linkage::Local, &crate::fast::emit::num_sig(cc, k))?;
                    if crate::fast::define(&mut module, &mut ctx, &mut fbc, nid, &helpers, code, cc, frontend, Some(&sites), &targets, crate::fast::Mode::Num { arity: k, pure_target: pure_id })? {
                        num = Some(nid);
                        variants.push((i, nid));
                    }
                }
            }
        }
        if fids[i].is_none() {
            site_rows.push([None; crate::fast::SITE_COLS]);
        }
        entries.push((id, fast, num));
    }
    let jobs = crate::fast::defer_take();
    if !jobs.is_empty() {
        use rayon::prelude::*;
        let align = module.isa().function_alignment().minimum as u64;
        let isa = module.isa();
        overture_base::progress::phase("codegen", "functions", jobs.len() as u64);
        let compiled: Vec<Result<(cranelift_module::FuncId, Vec<u8>, Vec<cranelift_module::ModuleReloc>, Option<crate::fast::pcmap::Unit>)>> = jobs
            .into_par_iter()
            .map(|(id, func)| {
                let mut c = Context::for_function(func);
                if let Err(e) = c.compile(isa, &mut cranelift_codegen::control::ControlPlane::default()) {
                    return Err(anyhow!("codegen failed: {:?}", e.inner));
                }
                let code = c.compiled_code().ok_or_else(|| anyhow!("no compiled code"))?;
                let relocs = code.buffer.relocs().iter().map(|r| cranelift_module::ModuleReloc::from_mach_reloc(r, &c.func, id)).collect();
                let unit = crate::fast::pcmap::enabled().then(|| crate::fast::pcmap::unit_of(&c.func, code));
                overture_base::progress::advance(1);
                Ok((id, code.code_buffer().to_vec(), relocs, unit))
            })
            .collect();
        for r in compiled {
            let (id, bytes, relocs, unit) = r?;
            module.define_function_bytes(id, align.max(16), &bytes, &relocs)?;
            if let Some(u) = unit {
                crate::fast::pcmap::record(id, u);
            }
        }
    }
    define_stackmap(&mut module, &variants)?;
    let mut d = DataDescription::new();
    d.define(vec![0u8; site_rows.len() * crate::fast::SITE_COLS * 8].into_boxed_slice());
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
        let r = module.declare_func_in_data(*id, &mut d);
        d.write_function_addr((i * 24) as u32, r);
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
    let pb = prelude_image()?;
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
    module.finish().emit().map_err(|e| anyhow!("object emission failed: {e}"))
}

fn prelude_image() -> Result<Vec<u8>> {
    let o = overture_base::options();
    let mut out = vec![0u8; 8];
    if o.runtime_eval && !o.build_aot {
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

fn devirtualize(tree: crate::fast::inline::Tree) -> Result<crate::fast::inline::Tree> {
    let o = overture_base::options();
    let fb = o.opt_inline && o.tier_fb_inline;
    let mut tree = tree;
    if o.opt_facts && fb {
        let all = overture_engine::aot::flatten(&tree.root);
        let facts = crate::fast::facts::speculate(&all);
        let definable: Vec<bool> = all.iter().map(|c| crate::fast::definable(c)).collect();
        let chosen: Vec<Vec<(usize, usize)>> = (0..all.len())
            .map(|i| {
                if !definable[i] {
                    return Vec::new();
                }
                let Some(ff) = facts.func(i) else { return Vec::new() };
                let mut v: Vec<(usize, usize)> = ff.callee.iter().map(|(pc, t)| (*pc as usize, *t as usize)).filter(|(_, t)| *t != i && definable[*t]).collect();
                v.sort();
                v
            })
            .collect();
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
        buf[base + 12..base + 16].copy_from_slice(&(unit.rows.len() as u32).to_le_bytes());
        for r in &unit.rows {
            rows.extend_from_slice(&r.off.to_le_bytes());
            rows.extend_from_slice(&r.pc.to_le_bytes());
        }
        at += unit.rows.len() as u32;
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
    let mut d = DataDescription::new();
    rows.resize(rows.len().max(8), 0);
    d.define(rows.into_boxed_slice());
    d.set_align(4);
    module.define_data(tab, &d)?;
    let count = module.declare_data("ov_stackmap_count", Linkage::Export, false, false)?;
    let mut d = DataDescription::new();
    d.define((entries.len() as u64).to_le_bytes().to_vec().into_boxed_slice());
    module.define_data(count, &d)?;
    Ok(())
}

fn site_data<M: Module>(module: &mut M, kind: &str, func: usize, n: usize, size: usize) -> Result<Option<cranelift_module::DataId>> {
    if n == 0 {
        return Ok(None);
    }
    let id = module.declare_data(&format!("ov_{kind}_cache_{func}"), Linkage::Local, true, false)?;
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

pub fn required_modules(code: &FuncCode, force_intl: bool) -> Result<Vec<String>> {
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
    if o.runtime_eval && !o.build_aot {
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
    overture_base::progress::phase("bundle", "", 0);
    let text = prepare(src)?.text;
    overture_base::progress::phase("parse", "", 0);
    let t0 = Instant::now();
    let origin: Rc<str> = Rc::from(std::path::absolute(src).unwrap_or_else(|_| src.to_path_buf()).to_string_lossy().as_ref());
    let selfhost = overture_base::options().opt_selfhost;
    let mut code = overture_engine::compiler::compile_script_with(&text, origin, selfhost).map_err(|e| anyhow!("{}", e.0))?;
    drop_completion_value(&mut code);
    crate::fast::inline::set_lto(opts.lto);
    let tree = crate::fast::inline::expand_tree(&code);
    let tree = devirtualize(tree)?;
    let code = tree.root;
    let image = overture_engine::image::encode(&code).map_err(|e| anyhow!(e))?;
    let mut t = Timings::default();
    t.parse = t0.elapsed();
    let t1 = Instant::now();
    let modules = required_modules(&code, force_intl)?;
    let mut opts = opts.clone();
    opts.modules = modules.clone();
    let obj = native_object(&code, &image, &tree.targets, &opts)?;
    t.codegen = t1.elapsed();
    let t2 = Instant::now();
    overture_base::progress::phase("link", "", 0);
    let exe = link::link_with(&obj, out, opts.target.as_deref(), Runtime::Dynamic, &modules)?;
    t.link = t2.elapsed();
    Ok(BuildReport { timings: t, object_bytes: obj.len(), exe })
}
