use crate::codegen;
use crate::mir::{self, Inst};
use crate::{CompileOptions, Timings};
use anyhow::{anyhow, Result};
use overture_fast::fxmap::HashMap;
use std::hash::{Hash, Hasher};
use std::time::Instant;

const TABLE_SIZE: usize = 16384;
const GLOBALS_SIZE: usize = 4096;

pub struct HotSession {
    table: &'static mut [u64],
    globals: &'static mut [u64],
    global_slots: HashMap<String, (usize, mir::MTy)>,
    slots: HashMap<String, u32>,
    hashes: HashMap<String, u64>,
    layout_sig: String,
    opts: CompileOptions,
    pub generation: u32,
}

#[derive(Debug, Default)]
pub struct ReloadReport {
    pub changed: Vec<String>,
    pub total_functions: usize,
    pub needs_restart: bool,
    pub timings: Timings,
}

fn func_hash(f: &mir::Func, m: &mir::Module) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    f.name.hash(&mut h);
    f.params.iter().map(|p| f.vtys[*p as usize]).collect::<Vec<_>>().hash(&mut h);
    format!("{:?}", f.ret).hash(&mut h);
    format!("{:?}", f.vtys).hash(&mut h);
    for b in &f.blocks {
        for i in &b.insts {
            let s = match i {
                Inst::Call(d, t, args) => {
                    let c = &m.funcs[*t as usize];
                    let sig: Vec<_> = c.params.iter().map(|p| c.vtys[*p as usize]).collect();
                    format!("call {:?} {} {:?} {:?} {:?}", d, c.name, args, sig, c.ret)
                }
                Inst::FuncAddr(d, t) => format!("faddr {d} {}", m.funcs[*t as usize].name),
                Inst::Str(d, id) => format!("str {d} {:?}", m.strings[*id as usize]),
                Inst::GlobalLoad(d, g) => format!("gload {d} {}", m.globals[*g as usize].name),
                Inst::GlobalStore(g, v) => format!("gstore {} {v}", m.globals[*g as usize].name),
                Inst::NullCheck(v, id) => format!("nullcheck {v} {:?}", m.strings[*id as usize]),
                other => format!("{:?}", other),
            };
            s.hash(&mut h);
        }
        format!("{:?}", b.term).hash(&mut h);
    }
    h.finish()
}

impl HotSession {
    pub fn new(opts: CompileOptions) -> Result<Self> {
        let table: &'static mut [u64] = unsafe { &mut *overture_engine::gc::pin_slice(vec![0u64; TABLE_SIZE].into_boxed_slice()) };
        let globals: &'static mut [u64] = unsafe { &mut *overture_engine::gc::pin_slice(vec![0u64; GLOBALS_SIZE].into_boxed_slice()) };
        Ok(HotSession {
            table,
            globals,
            global_slots: HashMap::default(),
            slots: HashMap::default(),
            hashes: HashMap::default(),
            layout_sig: String::new(),
            opts,
            generation: 0,
        })
    }

    pub fn load(&mut self, source: &str, filename: &str) -> Result<ReloadReport> {
        let fe = crate::frontend(source, filename, &self.opts)?;
        let mut rep = ReloadReport { timings: fe.timings.clone(), ..Default::default() };
        let m = fe.module;

        if !self.layout_sig.is_empty() && self.layout_sig != m.layout_sig {
            rep.needs_restart = true;
        }
        self.layout_sig = m.layout_sig.clone();

        let mut abs_globals = vec![];
        for g in &m.globals {
            match self.global_slots.get(&g.name) {
                Some((slot, ty)) if *ty == g.mty => abs_globals.push(&self.globals[*slot] as *const u64 as usize),
                Some(_) => {
                    rep.needs_restart = true;
                    let slot = self.global_slots[&g.name].0;
                    self.global_slots.insert(g.name.clone(), (slot, g.mty));
                    abs_globals.push(&self.globals[slot] as *const u64 as usize);
                }
                None => {
                    let slot = self.global_slots.len();
                    if slot >= GLOBALS_SIZE {
                        return Err(anyhow!("too many globals for hot reload"));
                    }
                    self.global_slots.insert(g.name.clone(), (slot, g.mty));
                    abs_globals.push(&self.globals[slot] as *const u64 as usize);
                }
            }
        }

        let mut slot_of = vec![];
        let mut changed: Vec<mir::Fid> = vec![];
        for (i, f) in m.funcs.iter().enumerate() {
            let next = self.slots.len() as u32;
            let slot = *self.slots.entry(f.name.clone()).or_insert(next);
            if slot as usize >= TABLE_SIZE {
                return Err(anyhow!("too many functions for hot reload"));
            }
            slot_of.push(slot);
            let h = func_hash(f, &m);
            let is_new = self.hashes.get(&f.name) != Some(&h) || rep.needs_restart;
            if is_new {
                changed.push(i as mir::Fid);
            }
            self.hashes.insert(f.name.clone(), h);
        }
        rep.total_functions = m.funcs.len();
        rep.changed = changed.iter().map(|i| m.funcs[*i as usize].name.clone()).collect();

        if !changed.is_empty() {
            let t = Instant::now();
            let env = codegen::env_jit(&m, abs_globals, (self.table.as_ptr() as usize, slot_of.clone()));
            for (fid, c) in codegen::compile_all(&env, Some(&changed), self.opts.parallel)? {
                if let codegen::Compiled::Jit(j) = c {
                    self.table[slot_of[fid as usize] as usize] = j.start as u64;
                }
            }
            rep.timings.codegen = t.elapsed();
        }
        self.generation += 1;
        Ok(rep)
    }

    fn entry(&self, name: &str) -> Option<*const u8> {
        let slot = *self.slots.get(name)?;
        let p = self.table[slot as usize];
        if p == 0 {
            None
        } else {
            Some(p as *const u8)
        }
    }

    pub fn has_function(&self, name: &str) -> bool {
        self.entry(name).is_some()
    }

    pub fn reset_state(&mut self) {
        for g in self.globals.iter_mut() {
            *g = 0;
        }
    }

    pub fn run_main(&self) -> Result<()> {
        let p = self.entry("__main").ok_or_else(|| anyhow!("no entry point"))?;
        unsafe {
            let f: extern "C" fn() = std::mem::transmute(p);
            f();
        }
        Ok(())
    }

    pub fn call0(&self, name: &str) -> bool {
        match self.entry(name) {
            Some(p) => unsafe {
                let f: extern "C" fn() = std::mem::transmute(p);
                f();
                true
            },
            None => false,
        }
    }

    pub fn call_f64(&self, name: &str, x: f64) -> bool {
        match self.entry(name) {
            Some(p) => unsafe {
                let f: extern "C" fn(f64) = std::mem::transmute(p);
                f(x);
                true
            },
            None => false,
        }
    }

    pub fn shutdown(&self) {
        overture_rt::flush_out();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn num_fn(s: &HotSession, name: &str) -> extern "C" fn(f64) -> f64 {
        let p = s.entry(name).unwrap_or_else(|| panic!("{name} missing: {:?}", s.slots.keys().collect::<Vec<_>>()));
        unsafe { std::mem::transmute::<*const u8, extern "C" fn(f64) -> f64>(p) }
    }

    const V1: &str = "export function sq(x: number): number { let t = 0; for (let i = 0; i < x; i++) { t += i * 2; } return t + x * x; }\nlet r = sq(3);\n";
    const V2: &str = "export function sq(x: number): number { return x + 1; }\nlet r = sq(3);\n";

    #[test]
    fn hot_session_compiles_and_reloads_on_b3() {
        let mut opts = CompileOptions::default();
        opts.inline = false;
        let mut s = HotSession::new(opts).unwrap();
        let rep = s.load(V1, "t.ts").unwrap();
        assert!(rep.changed.iter().any(|n| n == "sq"), "{:?}", rep.changed);
        assert_eq!(num_fn(&s, "sq")(4.0), 12.0 + 16.0);
        let rep = s.load(V2, "t.ts").unwrap();
        assert_eq!(rep.changed, vec!["sq".to_string()]);
        assert_eq!(num_fn(&s, "sq")(4.0), 5.0);
    }

    #[test]
    fn typed_object_defines_main_and_functions() {
        let mut opts = CompileOptions::default();
        opts.inline = false;
        let fe = crate::frontend(V1, "t.ts", &opts).unwrap();
        let bytes = crate::compile_object(&fe.module, &opts).unwrap();
        let has = |n: &str| bytes.windows(n.len()).any(|w| w == n.as_bytes());
        assert!(has("js_main") && has("rt_init") && has("rt_shutdown"));
        assert!(fe.module.funcs.iter().enumerate().all(|(i, f)| has(&crate::codegen::func_name(i, f))));
    }
}
