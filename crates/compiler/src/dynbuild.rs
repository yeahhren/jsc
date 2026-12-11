use crate::link::{self, Runtime};
use crate::obj::Object;
use crate::{BuildReport, CompileOptions, Timings};
use anyhow::{anyhow, bail, Result};
use overture_engine::bytecode::FuncCode;
use std::path::Path;
use std::rc::Rc;
use std::str::FromStr;
use std::time::Instant;

fn le64(v: u64) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

pub fn native_object(root: &Rc<FuncCode>, image: &[u8], inline_targets: &[Vec<usize>], cold: &[bool], split: &[bool], opts: &CompileOptions) -> Result<(Vec<u8>, Vec<Vec<u8>>)> {
    let _memo = crate::fast::plan::CaptureMemo::enter();
    let triple = match &opts.target {
        Some(t) => target_lexicon::Triple::from_str(t).map_err(|e| anyhow!("bad target triple {t}: {e}"))?,
        None => target_lexicon::Triple::host(),
    };
    let (format, arch) = crate::obj::format_for(&triple)?;
    let mut obj = Object::new(arch);
    let all = overture_engine::aot::flatten(root);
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
    let have_shapes = !prediction.shapes.is_empty();
    phase("hints", &mut tp);
    let definable: Vec<bool> = all.iter().map(|c| crate::fast::definable(c)).collect();
    phase("definable", &mut tp);
    for (i, ok) in definable.iter().enumerate() {
        if !*ok {
            crate::fast::report_fallback(&all[i], "aot");
            if overture_base::log::enabled(overture_base::log::Level::Debug, "aot") {
                explain_undefinable(i, &all[i]);
            }
        }
    }
    let mut arities: Vec<Option<usize>> = Vec::with_capacity(all.len());
    for (i, ok) in definable.iter().enumerate() {
        arities.push(if *ok && !cold.get(i).copied().unwrap_or(false) { crate::fast::numeric_arity(&all[i]) } else { None });
    }
    if overture_base::options().dumps("names") {
        for (i, c) in all.iter().enumerate() {
            eprintln!("fn#{i} {} kind={:?} ops={}", c.name.to_string(), c.kind, c.ops.len());
        }
    }
    let sizes = overture_base::options().dumps("sizes");
    phase("arity", &mut tp);
    let mut jobs: Vec<Job> = Vec::new();
    let mut job_of: Vec<Option<usize>> = vec![None; all.len()];
    let mut site_rows: Vec<[Option<String>; crate::fast::SITE_COLS]> = Vec::with_capacity(all.len());
    overture_base::progress::phase("compile", "functions", all.len() as u64);
    for (i, code) in all.iter().enumerate() {
        overture_base::progress::advance(1);
        if !definable[i] {
            site_rows.push(Default::default());
            continue;
        }
        if let Some(t) = inline_targets[i].iter().find(|t| !definable[**t]) {
            bail!("inline target {t} of fn#{i} is not definable");
        }
        let (calls, globals, props) = crate::fast::site_counts(code);
        let mut site = |kind: &str, n: usize, size: usize| site_data(&mut obj, kind, i, n, size);
        let calls = site("call", calls, crate::fast::CALL_STRIDE);
        let globals = site("global", globals, crate::fast::GLOBAL_STRIDE);
        let props = site("prop", props, crate::fast::PROP_STRIDE);
        let flag = site("flag", 1, 8);
        let hot = site("hot", 1, overture_engine::tier::HOT_SIZE);
        let prof = site("prof", code.ops.len() * 2, 1);
        site_rows.push([calls.clone(), globals.clone(), props.clone(), hot.clone(), prof.clone()]);
        let compact = cold.get(i).copied().unwrap_or(false);
        let mut pure = None;
        let mut num = None;
        if let Some(k) = arities[i].filter(|_| !compact) {
            if crate::fast::pure_arity(code) == Some(k) {
                pure = Some(k);
            }
            num = Some(k);
        }
        job_of[i] = Some(jobs.len());
        jobs.push(Job { i, sites: [calls, globals, props, flag, hot, prof], pure, num, compact, split: split.get(i).copied().unwrap_or(false) });
    }
    if have_shapes {
        obj.add_zeroed("ov_shape_table", true, prediction.shapes.len() * 8, 8);
    }
    phase("declare", &mut tp);
    let preds: Vec<Option<crate::fast::predict::FnPred>> = (0..all.len()).map(|i| prediction.funcs.get(i).map(|p| (**p).clone())).collect();
    let par = opts.parallel && !overture_base::options().dumps("asm") && !overture_base::options().dumps("ir") && !overture_base::options().dumps("ops");
    let t_ir = Instant::now();
    overture_base::progress::phase("codegen", "functions", jobs.len() as u64);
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
    let ir_time = t_ir.elapsed();
    let t_cg = Instant::now();
    let mut per: Vec<[usize; 4]> = if sizes { vec![[0; 4]; all.len()] } else { Vec::new() };
    let keep_rows = crate::fast::pcmap::enabled();
    let mut stackmaps: Vec<(usize, String, usize, Vec<overture_engine::stackmap::Row>)> = Vec::new();
    let mut entries: Vec<[Option<String>; 3]> = vec![Default::default(); all.len()];
    for (k, (ok, funcs)) in done.into_iter().enumerate() {
        let job = &jobs[k];
        for (kind, name, code) in funcs {
            let usable = ok[kind as usize - 1];
            if sizes {
                per[job.i][kind as usize] += code.bytes.len();
            }
            if usable && keep_rows {
                let rows = code.rows.iter().map(|(off, pc)| overture_engine::stackmap::Row { off: *off, pc: *pc }).collect();
                stackmaps.push((job.i, name.clone(), code.bytes.len(), rows));
            }
            if usable && kind != 2 {
                entries[job.i][kind.min(2) as usize] = Some(name.clone());
            }
            obj.add_b3(&name, code)?;
        }
    }
    for (i, code) in all.iter().enumerate() {
        let fast_ok = entries[i][1].is_some();
        if definable[i] && !fast_ok {
            crate::fast::report_fallback(code, "aot-emit");
        }
        if !fast_ok {
            entries[i][0] = Some("ov_step_loop".to_string());
        }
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
    define_stackmap(&mut obj, &stackmaps);
    let mut relocs = Vec::new();
    for (i, row) in site_rows.iter().enumerate() {
        for (k, name) in row.iter().enumerate() {
            if let Some(n) = name {
                relocs.push((((i * crate::fast::SITE_COLS + k) * 8) as u32, n.clone(), 0));
            }
        }
    }
    obj.add_table("ov_site_table", true, vec![0u8; (site_rows.len() * crate::fast::SITE_COLS * 8).max(8)], 8, relocs);
    let mut blob: Vec<u8> = Vec::new();
    for t in inline_targets {
        blob.extend_from_slice(&(t.len() as u32).to_le_bytes());
        for x in t {
            blob.extend_from_slice(&(*x as u32).to_le_bytes());
        }
    }
    let blob_len = blob.len() as u64;
    obj.add_data("ov_target_table", true, blob, 8);
    obj.add_data("ov_target_table_len", true, le64(blob_len), 8);
    let mut relocs = Vec::new();
    for (i, row) in entries.iter().enumerate() {
        for (k, name) in row.iter().enumerate() {
            if let Some(n) = name {
                relocs.push(((i * 24 + k * 8) as u32, n.clone(), 0));
            }
        }
    }
    obj.add_table("ov_native_table", true, vec![0u8; (entries.len() * 24).max(8)], 8, relocs);
    obj.add_data("ov_native_count", true, le64(entries.len() as u64), 8);
    let relocs = opts.modules.iter().enumerate().map(|(i, name)| ((i * 8) as u32, format!("ov_feature_{name}"), 0)).collect();
    obj.add_table("ov_feature_table", true, vec![0u8; opts.modules.len().max(1) * 8], 8, relocs);
    obj.add_data("ov_feature_count", true, le64(opts.modules.len() as u64), 8);
    if !have_shapes {
        obj.add_zeroed("ov_shape_table", true, 8, 8);
    }
    let keys = crate::fast::predict::encode_shapes(&prediction);
    let prime = crate::fast::predict::encode_prime(&prediction, &all);
    let fb = facts.encode();
    let pb = prelude_image(!opts.modules.iter().any(|m| m == "compile"))?;
    let baked = overture_base::options().baked().into_bytes();
    let layout = crate::fast::layout().map(|l| l.to_bytes()).unwrap_or_default();
    let layout_len = crate::fast::layout().map(|_| overture_engine::layout::SIZE).unwrap_or(0) as u64;
    if sizes {
        eprintln!("data: image={} keys={} prime={} facts={} prelude={} options={}", image.len(), keys.len(), prime.len(), fb.len(), pb.len(), baked.len());
    }
    for (name, bytes) in [("ov_shape_keys", keys), ("ov_prime", prime), ("ov_facts", fb), ("ov_prelude", pb), ("ov_options", baked)] {
        let n = bytes.len() as u64;
        obj.add_data(name, true, bytes, 8);
        obj.add_data(&format!("{name}_len"), true, le64(n), 8);
    }
    emit_builtins(&mut obj, opts);
    obj.add_data("ov_layout", true, layout, 8);
    obj.add_data("ov_layout_len", true, le64(layout_len), 8);
    obj.add_data("ov_image", true, image.to_vec(), 8);
    obj.add_data("ov_image_len", true, le64(image.len() as u64), 8);
    Ok((obj.write(format)?, Vec::new()))
}

fn explain_undefinable(i: usize, c: &FuncCode) {
    overture_base::log::debug("aot", format_args!("fn#{i} {} is not natively definable (interpreted)", c.name.to_string()));
    let mut why: Vec<String> = Vec::new();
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
    for (pc, o) in c.ops.iter().enumerate() {
        overture_base::log::debug("aot", format_args!("  {pc}: {o:?}"));
    }
}

type B3Done = ([bool; 3], Vec<(u8, String, crate::fast::b3emit::backend::ObjCode)>);

fn b3_job(code: &FuncCode, job: &Job, targets: &[usize], pred: Option<Rc<crate::fast::predict::FnPred>>, have_shapes: bool) -> Result<B3Done> {
    let mut out = Vec::new();
    use crate::fast::b3emit::backend::Target;
    use crate::fast::b3emit::define as b3;
    let i = job.i;
    let [calls, globals, props, flag, hot, prof] = job.sites.clone();
    let sd = b3::Packed { calls, globals, props, flag, hot, prof, shapes: have_shapes.then(|| "ov_shape_table".to_string()), pred, compact: job.compact, split: job.split, root: i == 0 };
    let sites = b3::Sites::Packed(&sd);
    let targets: Vec<String> = targets.iter().map(|t| format!("overture_fast_{t}")).collect();
    let cc = crate::fast::b3emit::cl::isa::CallConv::host();
    let mut emit = |kind: u8, fname: String, built: b3::Built| -> Result<bool> {
        let ok = built.ok;
        let code = b3::compile_object(built)?;
        out.push((kind, fname, code));
        Ok(ok)
    };
    let fast = match b3::define(Target::Object, code, Some(&sites), &targets, b3::Mode::Fast)? {
        Some(b) => emit(1, format!("overture_fast_{i}"), b)?,
        None => {
            let sig = b3::signature(&b3::Mode::Fast, cc);
            emit(1, format!("overture_fast_{i}"), b3::Built { session: b3::trap_stub(Target::Object, sig), ok: false })?
        }
    };
    let mut pure = false;
    let mut num = false;
    if let Some(k) = job.pure {
        let fname = format!("ov_pure_{i}");
        let built = if fast { b3::define(Target::Object, code, Some(&sites), &targets, b3::Mode::Pure { arity: k, this: fname.clone() })? } else { None };
        pure = match built {
            Some(b) => emit(2, fname, b)?,
            None => {
                let sig = b3::signature(&b3::Mode::Pure { arity: k, this: String::new() }, cc);
                emit(2, fname, b3::Built { session: b3::trap_stub(Target::Object, sig), ok: false })?
            }
        };
    }
    if let Some(k) = job.num {
        let fname = format!("ov_num_{i}");
        let pure_target = pure.then(|| format!("ov_pure_{i}"));
        let built = if fast { b3::define(Target::Object, code, Some(&sites), &targets, b3::Mode::Num { arity: k, pure_target })? } else { None };
        num = match built {
            Some(b) => emit(3, fname, b)?,
            None => {
                let sig = b3::signature(&b3::Mode::Num { arity: k, pure_target: None }, cc);
                emit(3, fname, b3::Built { session: b3::trap_stub(Target::Object, sig), ok: false })?
            }
        };
    }
    drop(emit);
    Ok(([fast, pure, num], out))
}

struct Job {
    i: usize,
    sites: [Option<String>; 6],
    pure: Option<usize>,
    num: Option<usize>,
    compact: bool,
    split: bool,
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

fn emit_builtins(obj: &mut Object, opts: &CompileOptions) {
    let all: Vec<String> = overture_engine::strip::KEYS.iter().map(|k| k.to_string()).collect();
    let keys = opts.builtins.as_ref().unwrap_or(&all);
    let mut entries: Vec<(u64, &String)> = keys.iter().map(|k| (overture_engine::strip::key_hash(k), k)).collect();
    entries.sort_by_key(|e| e.0);
    let mut bytes = vec![0u8; entries.len().max(1) * 16];
    let mut relocs = Vec::with_capacity(entries.len());
    for (i, (h, k)) in entries.iter().enumerate() {
        bytes[i * 16..i * 16 + 8].copy_from_slice(&h.to_le_bytes());
        relocs.push(((i * 16 + 8) as u32, format!("ov_bi_{k}"), 0));
    }
    obj.add_table("ov_bi_table", true, bytes, 8, relocs);
    obj.add_data("ov_bi_count", true, le64(entries.len() as u64), 8);
    let mut blob = opts.removed_builtins.as_bytes().to_vec();
    blob.push(0);
    obj.add_data("ov_bi_removed", true, blob, 1);
    obj.add_data("ov_bi_removed_len", true, le64(opts.removed_builtins.len() as u64), 8);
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

fn define_stackmap(obj: &mut Object, units: &[(usize, String, usize, Vec<overture_engine::stackmap::Row>)]) {
    const ENTRY: usize = 24;
    let mut rows: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; (units.len() * ENTRY).max(8)];
    let mut relocs = Vec::with_capacity(units.len());
    let mut at = 0u32;
    for (n, (fidx, name, size, unit_rows)) in units.iter().enumerate() {
        let base = n * ENTRY + 8;
        buf[base..base + 4].copy_from_slice(&(*size as u32).to_le_bytes());
        buf[base + 4..base + 8].copy_from_slice(&(*fidx as u32).to_le_bytes());
        buf[base + 8..base + 12].copy_from_slice(&at.to_le_bytes());
        overture_engine::stackmap::pack(unit_rows, &mut rows);
        buf[base + 12..base + 16].copy_from_slice(&(rows.len() as u32 - at).to_le_bytes());
        at = rows.len() as u32;
        relocs.push(((n * ENTRY) as u32, name.clone(), 0));
    }
    if overture_base::options().dumps("sizes") {
        eprintln!("data: stackmap entries={} rows_bytes={}", units.len(), rows.len());
    }
    obj.add_table("ov_stackmap", true, buf, 8, relocs);
    rows.resize(rows.len().max(8), 0);
    obj.add_data("ov_stackmap_tab", true, rows, 1);
    obj.add_data("ov_stackmap_count", true, le64(units.len() as u64), 8);
}

fn site_data(obj: &mut Object, kind: &str, func: usize, n: usize, size: usize) -> Option<String> {
    if n == 0 {
        return None;
    }
    let name = format!("ov_{kind}_cache_{func}");
    obj.add_zeroed(&name, true, n * size, 8);
    Some(name)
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
