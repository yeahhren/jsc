use crate::bytecode::FuncCode;
use crate::host::OpFn;
use crate::module::code::ModuleCode;
use crate::object::Obj;
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::RwLock;

pub type OpTable = &'static [(&'static str, OpFn)];

#[derive(Clone, Copy)]
pub enum DateStyle {
    DateTime,
    Date,
    Time,
}

pub struct LocaleTable {
    pub number_to_locale_string: fn(&mut Vm, f64, &[Value]) -> JsResult<Value>,
    pub bigint_to_locale_string: fn(&mut Vm, &str, &[Value]) -> JsResult<Value>,
    pub locale_compare: fn(&mut Vm, &JsStr, &JsStr, &[Value]) -> JsResult<f64>,
    pub to_locale_case: fn(&mut Vm, &JsStr, &Value, bool) -> JsResult<JsStr>,
    pub date_to_locale_string: fn(&mut Vm, f64, &[Value], DateStyle) -> JsResult<Value>,
}

#[derive(Debug)]
pub struct CompileError(pub String);

impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

pub struct CompileTable {
    pub script: fn(&str, Rc<str>) -> Result<Rc<FuncCode>, CompileError>,
    pub module: fn(&str, Rc<str>) -> Result<ModuleCode, CompileError>,
    pub eval: fn(&str, Rc<str>, u32, &[String]) -> Result<Rc<FuncCode>, CompileError>,
}

#[derive(Default)]
struct Registry {
    ops: Vec<OpTable>,
    builtin_inits: Vec<fn(&mut Vm)>,
    host_inits: Vec<fn(&mut Vm, &Obj)>,
    names: Vec<&'static str>,
}

static REGISTRY: RwLock<Registry> = RwLock::new(Registry { ops: Vec::new(), builtin_inits: Vec::new(), host_inits: Vec::new(), names: Vec::new() });
static LOCALE: AtomicPtr<LocaleTable> = AtomicPtr::new(std::ptr::null_mut());
static TIER: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());

pub type TierStart = fn(&Rc<FuncCode>, *const usize, &[u8]);

pub fn register_tier(name: &'static str, start: TierStart) {
    if once(name) {
        TIER.store(start as *mut (), Ordering::Release);
    }
}

pub fn start_tier(code: &Rc<FuncCode>, sites: *const usize, targets: &[u8]) {
    let p = TIER.load(Ordering::Acquire);
    if !p.is_null() {
        let f: TierStart = unsafe { std::mem::transmute::<*mut (), TierStart>(p) };
        f(code, sites, targets);
    }
}
static COMPILE: AtomicPtr<CompileTable> = AtomicPtr::new(std::ptr::null_mut());

fn once(name: &'static str) -> bool {
    let mut r = REGISTRY.write().unwrap();
    if r.names.contains(&name) {
        return false;
    }
    r.names.push(name);
    true
}

pub fn is_registered(name: &str) -> bool {
    REGISTRY.read().unwrap().names.iter().any(|n| *n == name)
}

pub fn registered() -> Vec<&'static str> {
    REGISTRY.read().unwrap().names.clone()
}

pub fn register_ops(name: &'static str, table: OpTable) {
    if once(name) {
        REGISTRY.write().unwrap().ops.push(table);
    }
}

pub fn register_builtin_init(name: &'static str, f: fn(&mut Vm)) {
    if once(name) {
        REGISTRY.write().unwrap().builtin_inits.push(f);
    }
}

pub fn register_host_init(name: &'static str, f: fn(&mut Vm, &Obj)) {
    if once(name) {
        REGISTRY.write().unwrap().host_inits.push(f);
    }
}

pub fn register_locale(name: &'static str, table: &'static LocaleTable, init: fn(&mut Vm)) {
    if once(name) {
        LOCALE.store(table as *const LocaleTable as *mut LocaleTable, Ordering::Release);
        REGISTRY.write().unwrap().builtin_inits.push(init);
    }
}

pub fn register_compile(name: &'static str, table: &'static CompileTable) {
    if once(name) {
        COMPILE.store(table as *const CompileTable as *mut CompileTable, Ordering::Release);
    }
}

pub fn op(name: &str) -> Option<OpFn> {
    let r = REGISTRY.read().unwrap();
    r.ops.iter().find_map(|t| t.iter().find(|(n, _)| *n == name).map(|(_, f)| *f))
}

pub fn run_builtin_inits(vm: &mut Vm) {
    let list: Vec<fn(&mut Vm)> = REGISTRY.read().unwrap().builtin_inits.clone();
    for f in list {
        f(vm);
    }
}

pub fn run_host_inits(vm: &mut Vm, host: &Obj) {
    let list: Vec<fn(&mut Vm, &Obj)> = REGISTRY.read().unwrap().host_inits.clone();
    for f in list {
        f(vm, host);
    }
}

pub fn module_for_op(name: &str) -> &'static str {
    let prefix = name.split('.').next().unwrap_or(name);
    match (prefix, name) {
        ("sqlite", _) => "sqlite",
        ("zlib", _) => "compress",
        ("password", _) => "password",
        ("bundler", _) => "bundler",
        (_, "net.tlsConnect" | "net.tlsServer") => "tls",
        ("crypto", "crypto.aes" | "crypto.ec" | "crypto.ed25519" | "crypto.rsa") => "pubcrypto",
        _ => "",
    }
}

pub fn locale() -> Option<&'static LocaleTable> {
    let p = LOCALE.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        Some(unsafe { &*p })
    }
}

pub fn compiler() -> Option<&'static CompileTable> {
    let p = COMPILE.load(Ordering::Acquire);
    if p.is_null() {
        None
    } else {
        Some(unsafe { &*p })
    }
}

const NO_COMPILER: &str = "code generation from strings is not linked into this build";

static PRECOMPILED: std::sync::OnceLock<Vec<(&'static str, &'static [u8])>> = std::sync::OnceLock::new();

pub fn install_precompiled(scripts: Vec<(&'static str, &'static [u8])>) {
    let _ = PRECOMPILED.set(scripts);
}

fn precompiled(source: &str) -> Option<Rc<FuncCode>> {
    let (_, img) = PRECOMPILED.get()?.iter().find(|(s, _)| std::ptr::eq(s.as_ptr(), source.as_ptr()) && s.len() == source.len())?;
    crate::image::decode(img).ok()
}

pub fn compile_script(source: &str, origin: Rc<str>) -> Result<Rc<FuncCode>, CompileError> {
    match compiler() {
        Some(t) => (t.script)(source, origin),
        None => match precompiled(source) {
            Some(c) => Ok(c),
            None => Err(CompileError(format!("EvalError: {NO_COMPILER}"))),
        },
    }
}

pub fn compile_module(source: &str, origin: Rc<str>) -> Result<ModuleCode, CompileError> {
    match compiler() {
        Some(t) => (t.module)(source, origin),
        None => Err(CompileError(format!("EvalError: {NO_COMPILER}"))),
    }
}

pub fn compile_eval(source: &str, origin: Rc<str>, flags: u32, privates: &[String]) -> Result<Rc<FuncCode>, CompileError> {
    match compiler() {
        Some(t) => (t.eval)(source, origin, flags, privates),
        None => Err(CompileError(format!("EvalError: {NO_COMPILER}"))),
    }
}

pub mod locale_fns {
    use super::*;
    use crate::builtins::lean::hooks as lean;

    pub fn number_to_locale_string(vm: &mut Vm, x: f64, args: &[Value]) -> JsResult<Value> {
        match locale() {
            Some(t) => (t.number_to_locale_string)(vm, x, args),
            None => lean::number_to_locale_string(vm, x, args),
        }
    }

    pub fn bigint_to_locale_string(vm: &mut Vm, text: &str, args: &[Value]) -> JsResult<Value> {
        match locale() {
            Some(t) => (t.bigint_to_locale_string)(vm, text, args),
            None => lean::bigint_to_locale_string(vm, text, args),
        }
    }

    pub fn locale_compare(vm: &mut Vm, a: &JsStr, b: &JsStr, args: &[Value]) -> JsResult<f64> {
        match locale() {
            Some(t) => (t.locale_compare)(vm, a, b, args),
            None => lean::locale_compare(vm, a, b, args),
        }
    }

    pub fn to_locale_case(vm: &mut Vm, s: &JsStr, locales: &Value, upper: bool) -> JsResult<JsStr> {
        match locale() {
            Some(t) => (t.to_locale_case)(vm, s, locales, upper),
            None => lean::to_locale_case(vm, s, locales, upper),
        }
    }

    pub fn date_to_locale_string(vm: &mut Vm, ms: f64, args: &[Value], style: DateStyle) -> JsResult<Value> {
        match locale() {
            Some(t) => (t.date_to_locale_string)(vm, ms, args, style),
            None => lean::date_to_locale_string(vm, ms, args, style),
        }
    }
}

pub fn register_all() {
    #[cfg(feature = "tls")]
    crate::host::register_tls();
    #[cfg(feature = "sqlite")]
    crate::host::register_sqlite();
    #[cfg(feature = "compress")]
    crate::host::register_compress();
    #[cfg(feature = "password")]
    crate::host::register_password();
    #[cfg(feature = "pubcrypto")]
    crate::host::register_pubcrypto();
    #[cfg(feature = "bundler")]
    crate::host::register_bundler();
    #[cfg(feature = "ffi")]
    crate::host::register_ffi();
    #[cfg(feature = "wasm")]
    crate::host::register_wasm();
    #[cfg(feature = "intl")]
    crate::builtins::register_intl();
    #[cfg(feature = "compile")]
    crate::compiler::register();
}
