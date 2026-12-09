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

fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn load_typed(vm: &mut Vm, key: &str, ty: Option<&str>) -> JsResult<Rc<Module>> {
    let Some(ty) = ty else {
        return load(vm, key);
    };
    let registered = format!("{key}#type={ty}");
    if let Some(m) = vm.modules.get(registered.as_str()) {
        return Ok(m.clone());
    }
    if ty != "json" && ty != "text" {
        return vm.syntax_error(&format!("Unsupported module type '{ty}'"));
    }
    let text = match std::fs::read_to_string(key) {
        Ok(s) => s,
        Err(_) => return vm.throw(ErrorKind::Error, &format!("Cannot find module '{key}'")),
    };
    let body = quote(text.strip_prefix('\u{feff}').unwrap_or(&text));
    let source = if ty == "json" {
        format!("const value = JSON.parse({body});\nexport default value;\n")
    } else {
        format!("export default {body};\n")
    };
    load_source(vm, &registered, &source)
}

pub fn load_source(vm: &mut Vm, key: &str, source: &str) -> JsResult<Rc<Module>> {
    let origin: Rc<str> = Rc::from(key);
    let code = match crate::features::compile_module(source, origin.clone()) {
        Ok(c) => c,
        Err(e) => {
            if let Some(m) = e.0.strip_prefix("EvalError: ") {
                return Err(vm.make_error(ErrorKind::Eval, m));
            }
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
    let ty = m.code.request_type[request].as_ref().map(|t| t.to_rust());
    match resolve_path(&m.key, &spec) {
        Ok(key) => load_typed(vm, &key, ty.as_deref()),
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
