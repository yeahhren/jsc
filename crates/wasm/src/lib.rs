mod compile;
mod info;
mod module;
mod runtime;
mod types;

pub use module::Module;
pub use runtime::{set_stack_budget, Extern, FuncRef, Global, HostFn, ImportValue, Instance, Memory, MemoryBacking, Table};
pub use types::{CompileError, ExportDesc, ExternType, FuncType, ImportDesc, InstantiateError, Trap, Val, ValType};
