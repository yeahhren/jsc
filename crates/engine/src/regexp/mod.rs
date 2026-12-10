mod analyze;
mod casefold;
mod charset;
mod classset;
mod compile;
mod exec;
mod props;
pub mod program;

pub use compile::compile;
pub use exec::{find_text, UNSET};
pub use charset::ClassTable;
pub use program::{Flags, Program};

use crate::string::JsStr;
use rustc_hash::FxHashMap;
use std::cell::{Cell, RefCell};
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
    static DIRTY: Cell<bool> = const { Cell::new(false) };
    static CACHE: RefCell<FxHashMap<(Box<[u16]>, u8), Rc<Program>>> = RefCell::new(FxHashMap::default());
}

pub type JitFn = unsafe extern "C" fn(*const u16, usize, usize, *mut usize, *mut usize, *mut usize, usize) -> usize;
pub type JitHook = fn(&Program) -> Option<JitFn>;

static JIT_HOOK: AtomicUsize = AtomicUsize::new(0);

pub fn set_jit_hook(f: JitHook) {
    JIT_HOOK.store(f as usize, Ordering::Release);
}

pub(crate) fn jit_compile(p: &Program) -> Option<JitFn> {
    let h = JIT_HOOK.load(Ordering::Acquire);
    if h == 0 || !overture_base::options().regex_jit {
        return None;
    }
    let f: JitHook = unsafe { std::mem::transmute::<usize, JitHook>(h) };
    f(p)
}

pub fn touch() {
    DIRTY.with(|d| d.set(true));
}

pub fn pristine_protos() -> bool {
    !DIRTY.with(|d| d.get())
}

fn flag_bits(f: &Flags) -> u8 {
    [f.ignore_case, f.multiline, f.dot_all, f.unicode, f.unicode_sets]
        .iter()
        .enumerate()
        .fold(0, |acc, (i, on)| acc | (u8::from(*on) << i))
}

const CACHE_LIMIT: usize = 512;

pub fn compile_cached(source: &JsStr, flags: &Flags) -> Result<Rc<Program>, String> {
    let key = (Box::<[u16]>::from(source.units()), flag_bits(flags));
    if let Some(p) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return Ok(p);
    }
    let text = String::from_utf16_lossy(source.units());
    let program = Rc::new(compile(&text, flags)?);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= CACHE_LIMIT {
            c.clear();
        }
        c.insert(key, program.clone());
    });
    Ok(program)
}
