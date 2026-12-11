mod analyze;
mod casefold;
mod charset;
mod classset;
mod compile;
mod exec;
mod props;
mod scan;
pub mod program;

pub use compile::compile;
pub use exec::{find_text, Text, UNSET};
pub use charset::ClassTable;
pub use program::{Flags, Program};

use crate::string::JsStr;
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct RegExpData {
    pub source: JsStr,
    pub flags: Flags,
    pub program: Rc<Program>,
    pub legacy: bool,
    pub realm: u32,
}

thread_local! {
    static CACHE: RefCell<FxHashMap<u64, Vec<(Box<[u16]>, u8, Rc<Program>)>>> = RefCell::new(FxHashMap::default());
}

pub type JitFn = unsafe extern "C" fn(*const u8, usize, usize, *mut usize, *mut usize, *mut usize, usize, usize) -> usize;
pub type JitHook = fn(&Program, bool) -> Option<JitFn>;

static JIT_HOOK: AtomicUsize = AtomicUsize::new(0);

pub fn set_jit_hook(f: JitHook) {
    JIT_HOOK.store(f as usize, Ordering::Release);
}

pub(crate) fn jit_compile(p: &Program, wide: bool) -> Option<JitFn> {
    let h = JIT_HOOK.load(Ordering::Acquire);
    if h == 0 || !overture_base::options().regex_jit {
        return None;
    }
    let f: JitHook = unsafe { std::mem::transmute::<usize, JitHook>(h) };
    f(p, wide)
}

pub fn pristine_protos() -> bool {
    crate::watch::protected(crate::watch::P_REGEXP)
}

fn flag_bits(f: &Flags) -> u8 {
    [f.ignore_case, f.multiline, f.dot_all, f.unicode, f.unicode_sets]
        .iter()
        .enumerate()
        .fold(0, |acc, (i, on)| acc | (u8::from(*on) << i))
}

const CACHE_LIMIT: usize = 4096;

fn cache_key(r: crate::string::Repr<'_>, bits: u8) -> u64 {
    use std::hash::Hasher;
    let mut h = rustc_hash::FxHasher::default();
    h.write_usize(r.len());
    for u in r.iter() {
        h.write_u16(u);
    }
    h.write_u8(bits);
    h.finish()
}

pub fn compile_cached(source: &JsStr, flags: &Flags) -> Result<Rc<Program>, String> {
    let r = source.repr();
    let bits = flag_bits(flags);
    let key = cache_key(r, bits);
    let hit = CACHE.with(|c| {
        c.borrow().get(&key).and_then(|e| e.iter().find(|(s, b, _)| *b == bits && r.eq_units(s)).map(|e| e.2.clone()))
    });
    if let Some(p) = hit {
        return Ok(p);
    }
    let text = r.to_rust();
    let program = Rc::new(compile(&text, flags)?);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= CACHE_LIMIT {
            c.clear();
        }
        c.entry(key).or_default().push((r.to_vec().into_boxed_slice(), bits, program.clone()));
    });
    Ok(program)
}
