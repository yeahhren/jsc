use crate::fast::r6emit::backend::{JitCode, ObjCode, Session, Target};
use crate::fast::r6emit::cl::frontend::{FunctionBuilder, Variable};
use crate::fast::r6emit::cl::ir::condcodes::{FloatCC, IntCC};
use crate::fast::r6emit::cl::ir::{self, types, AbiParam, InstBuilder, MemFlagsData, Signature, TrapCode, Type, Value};
use crate::fast::r6emit::cl::isa::{CallConv, TargetFrontendConfig};
use crate::fast::r6emit::define::{compile_jit, compile_object, Built};
use crate::mir::*;
use crate::obj::Object;
use crate::rtabi;
use anyhow::{anyhow, Result};
use overture_fast::fxmap::HashMap;
use rayon::prelude::*;

pub use crate::mir::Module as Module_;
mod tr;

pub struct Env<'m> {
    pub m: &'m Module_,
    pub target: Target,
    pub funcs: Vec<String>,
    pub strings: Vec<String>,
    pub string_addrs: Option<Vec<usize>>,
    pub globals: Vec<String>,
    pub abs_globals: Option<Vec<usize>>,
    pub fn_table: Option<(usize, Vec<u32>)>,
    pub rt_addrs: Option<HashMap<&'static str, usize>>,
    pub call_conv: CallConv,
}

pub enum Compiled {
    Object(ObjCode),
    Jit(JitCode),
}

fn clif_ty(m: MTy) -> Type {
    match m {
        MTy::F64 => types::F64,
        MTy::I8 => types::I8,
        MTy::I32 => types::I32,
        MTy::I64 | MTy::Ptr | MTy::Rc => types::I64,
    }
}

fn make_sig(cc: CallConv, params: &[MTy], ret: Option<MTy>) -> Signature {
    let mut s = Signature::new(cc);
    for p in params {
        s.params.push(AbiParam::new(clif_ty(*p)));
    }
    if let Some(r) = ret {
        s.returns.push(AbiParam::new(clif_ty(r)));
    }
    s
}

fn func_sig(cc: CallConv, f: &Func) -> Signature {
    let ps: Vec<MTy> = f.params.iter().map(|p| f.vtys[*p as usize]).collect();
    make_sig(cc, &ps, f.ret)
}

fn sanitize(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect()
}

pub fn func_name(i: usize, f: &Func) -> String {
    if f.name == "__main" {
        "js_main".to_string()
    } else {
        format!("f{}_{}", i, sanitize(&f.name))
    }
}

pub fn string_bytes(s: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(24 + s.len());
    bytes.extend_from_slice(&overture_rt::STATIC_RC.to_le_bytes());
    bytes.push(overture_rt::KIND_STR);
    bytes.push(if s.is_ascii() { overture_rt::FLAG_ASCII } else { 0 });
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes());
    bytes.extend_from_slice(&(s.len() as u64).to_le_bytes());
    bytes.extend_from_slice(s.as_bytes());
    bytes
}

pub fn env_object<'m>(m: &'m Module_, obj: &mut Object) -> Env<'m> {
    let funcs = m.funcs.iter().enumerate().map(|(i, f)| func_name(i, f)).collect();
    let mut strings = Vec::with_capacity(m.strings.len());
    for (i, s) in m.strings.iter().enumerate() {
        let name = format!("__ov_str{i}");
        obj.add_table(&name, false, string_bytes(s), 8, Vec::new());
        strings.push(name);
    }
    let mut globals = Vec::with_capacity(m.globals.len());
    for i in 0..m.globals.len() {
        let name = format!("__ov_g{i}");
        obj.add_zeroed(&name, false, 8, 8);
        globals.push(name);
    }
    Env { m, target: Target::Object, funcs, strings, string_addrs: None, globals, abs_globals: None, fn_table: None, rt_addrs: None, call_conv: CallConv::host() }
}

pub fn env_jit<'m>(m: &'m Module_, abs_globals: Vec<usize>, fn_table: (usize, Vec<u32>)) -> Env<'m> {
    let funcs = m.funcs.iter().enumerate().map(|(i, f)| func_name(i, f)).collect();
    let string_addrs = m
        .strings
        .iter()
        .map(|s| {
            let bytes = string_bytes(s);
            let mut words = vec![0u64; bytes.len().div_ceil(8)];
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), words.as_mut_ptr() as *mut u8, bytes.len()) };
            Box::leak(words.into_boxed_slice()).as_ptr() as usize
        })
        .collect();
    let rt_addrs = overture_rt::symbols().into_iter().map(|(n, p)| (n, p as usize)).collect();
    Env {
        m,
        target: Target::Jit,
        funcs,
        strings: Vec::new(),
        string_addrs: Some(string_addrs),
        globals: Vec::new(),
        abs_globals: Some(abs_globals),
        fn_table: Some(fn_table),
        rt_addrs: Some(rt_addrs),
        call_conv: CallConv::host(),
    }
}

fn finish(target: Target, session: Session) -> Result<Compiled> {
    let built = Built { session, ok: true };
    Ok(match target {
        Target::Object => Compiled::Object(compile_object(built)?),
        Target::Jit => Compiled::Jit(compile_jit(built)?),
    })
}

pub fn compile_one(env: &Env, fid: Fid) -> Result<Compiled> {
    let f = &env.m.funcs[fid as usize];
    let mut s = Session::new(env.target);
    {
        let b = FunctionBuilder::new(&mut s.proc, func_sig(env.call_conv, f), s.syms.clone());
        let tr = Tr { env, b, f, vars: vec![], blocks: vec![], fn_refs: HashMap::default(), rt_refs: HashMap::default() };
        tr.run(&reachable(f));
    }
    finish(env.target, s).map_err(|e| anyhow!("codegen of `{}` failed: {e}", f.name))
}

pub fn compile_all(env: &Env, only: Option<&[Fid]>, parallel: bool) -> Result<Vec<(Fid, Compiled)>> {
    let ids: Vec<Fid> = match only {
        Some(o) => o.to_vec(),
        None => (0..env.m.funcs.len() as Fid).collect(),
    };
    let work = |fid: &Fid| compile_one(env, *fid).map(|c| (*fid, c));
    if parallel {
        ids.par_iter().map(work).collect()
    } else {
        ids.iter().map(work).collect()
    }
}

pub fn emit_c_main(env: &Env) -> Result<ObjCode> {
    let cc = env.call_conv;
    let mut sig = Signature::new(cc);
    sig.params.push(AbiParam::new(types::I32));
    sig.params.push(AbiParam::new(types::I64));
    sig.returns.push(AbiParam::new(types::I32));
    let mut s = Session::new(Target::Object);
    {
        let mut b = FunctionBuilder::new(&mut s.proc, sig, s.syms.clone());
        let blk = b.create_block();
        b.append_block_params_for_function_params(blk);
        b.switch_to_block(blk);
        let init = b.declare_func("rt_init", Signature::new(cc));
        let mut shut_sig = Signature::new(cc);
        shut_sig.returns.push(AbiParam::new(types::I32));
        let shut = b.declare_func("rt_shutdown", shut_sig);
        let run = b.declare_func("js_main", Signature::new(cc));
        b.ins().call(init, &[]);
        b.ins().call(run, &[]);
        let c = b.ins().call(shut, &[]);
        let r = b.inst_results(c)[0];
        b.ins().return_(&[r]);
        b.seal_all_blocks();
        b.finalize(TargetFrontendConfig::host());
    }
    compile_object(Built { session: s, ok: true })
}

struct Tr<'a, 'b> {
    env: &'a Env<'a>,
    b: FunctionBuilder<'b>,
    f: &'a Func,
    vars: Vec<Variable>,
    blocks: Vec<Option<ir::Block>>,
    fn_refs: HashMap<Fid, ir::FuncRef>,
    rt_refs: HashMap<&'static str, ir::FuncRef>,
}

fn reachable(f: &Func) -> Vec<bool> {
    let mut seen = vec![false; f.blocks.len()];
    let mut st = vec![0usize];
    while let Some(b) = st.pop() {
        if seen[b] {
            continue;
        }
        seen[b] = true;
        for s in f.blocks[b].term.succs() {
            st.push(s as usize);
        }
    }
    seen
}
