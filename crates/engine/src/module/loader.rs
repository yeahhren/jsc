use super::record::Module;
use crate::value::{JsResult, Value};
use crate::vm::{ErrorKind, Vm};
use std::path::Path;
use std::rc::Rc;

pub fn resolve_path(referrer: &str, spec: &str) -> Result<String, String> {
    let relative = spec.starts_with("./") || spec.starts_with("../");
    let absolute = Path::new(spec).is_absolute() || spec.starts_with('/');
    if !relative && !absolute {
        return Err(format!("Cannot find module '{spec}'"));
    }
    let joined = if absolute {
        Path::new(spec).to_path_buf()
    } else {
        Path::new(referrer).parent().unwrap_or_else(|| Path::new(".")).join(spec)
    };
    let canon = std::fs::canonicalize(&joined).map_err(|_| format!("Cannot find module '{spec}'"))?;
    let text = canon.to_string_lossy().replace('\\', "/");
    Ok(text.strip_prefix("//?/").map(str::to_string).unwrap_or(text))
}

pub fn load(vm: &mut Vm, key: &str) -> JsResult<Rc<Module>> {
    if let Some(m) = vm.modules.get(key) {
        return Ok(m.clone());
    }
    let source = match std::fs::read_to_string(key) {
        Ok(s) => s,
        Err(_) => return vm.throw(ErrorKind::Error, &format!("Cannot find module '{key}'")),
    };
    load_source(vm, key, &source)
}

pub fn load_source(vm: &mut Vm, key: &str, source: &str) -> JsResult<Rc<Module>> {
    let origin: Rc<str> = Rc::from(key);
    let code = match crate::compiler::compile_module(source, origin.clone()) {
        Ok(c) => c,
        Err(e) => {
            let msg = e.0.strip_prefix("SyntaxError: ").unwrap_or(&e.0).to_string();
            return Err(vm.make_error(ErrorKind::Syntax, &msg));
        }
    };
    let m = Module::new(origin.clone(), code);
    vm.modules.insert(origin, m.clone());
    Ok(m)
}

pub fn resolve_request(vm: &mut Vm, m: &Rc<Module>, request: usize) -> JsResult<Rc<Module>> {
    let spec = m.code.requests[request].to_rust();
    match resolve_path(&m.key, &spec) {
        Ok(key) => load(vm, &key),
        Err(msg) => Err(vm.make_error(ErrorKind::Error, &msg)),
    }
}

pub fn referrer_or_script(vm: &Vm, origin: &Rc<str>) -> Rc<str> {
    if origin.is_empty() {
        vm.script_origin.clone()
    } else {
        origin.clone()
    }
}

pub fn error_value(vm: &mut Vm, msg: &str) -> Value {
    vm.make_error(ErrorKind::Error, msg)
}
