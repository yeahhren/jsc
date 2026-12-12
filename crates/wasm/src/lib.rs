pub mod info;
mod module;
pub mod runtime;
pub mod types;

#[cfg(test)]
mod unit_tests;

pub use module::Module;
pub use runtime::{set_stack_budget, Extern, FuncRef, Global, HostFn, ImportValue, Instance, Memory, MemoryBacking, Table};
pub use types::{CompileError, ExportDesc, ExternType, FuncType, ImportDesc, InstantiateError, Trap, Val, ValType};
pub use wasmparser;

pub struct Compiled {
    pub defined: Vec<*const u8>,
    pub tramps: Vec<*const u8>,
    pub arrays: Vec<*const u8>,
}

pub type CompileFn = fn(&info::ModuleInfo, &[wasmparser::FunctionBody<'_>], bool) -> Result<Compiled, CompileError>;

static COMPILER: std::sync::OnceLock<CompileFn> = std::sync::OnceLock::new();

pub fn set_compiler(f: CompileFn) {
    let _ = COMPILER.set(f);
}

pub(crate) fn compile(info: &info::ModuleInfo, bodies: &[wasmparser::FunctionBody<'_>], verify: bool) -> Result<Compiled, CompileError> {
    match COMPILER.get() {
        Some(f) => f(info, bodies, verify),
        None => Err(CompileError("WebAssembly needs the jit feature linked into this build".into())),
    }
}
