pub mod code;
mod dynamic;
mod eval;
mod link;
mod loader;
mod meta;
pub mod namespace;
mod record;

pub use dynamic::{dynamic_import, Phase};
pub use eval::{evaluate_promise, evaluate};
pub use link::link;
pub use loader::{load, resolve_path};
pub use meta::import_meta;
pub use record::{read_import, read_target, ImportHost, Module, Outcome, Resolved, Status, Target};

use crate::object::Obj;
use crate::value::JsResult;
use crate::vm::Vm;

pub fn run_main(vm: &mut Vm, path: &str, source: &str) -> JsResult<Obj> {
    let key = match std::fs::canonicalize(path) {
        Ok(p) => {
            let text = p.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
            text.strip_prefix("//?/").map(str::to_string).unwrap_or(text)
        }
        Err(_) => path.to_string(),
    };
    let m = loader::load_source(vm, &key, source)?;
    link(vm, &m)?;
    Ok(evaluate_promise(vm, &m))
}
