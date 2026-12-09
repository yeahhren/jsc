use overture_engine::value::View;
use crate::meta::{self, Meta};
use overture_engine::{Value, Vm};
use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    Fail(String),
    Skip(&'static str),
}

pub struct Harness {
    root: std::path::PathBuf,
    cache: RefCell<HashMap<String, String>>,
}

impl Harness {
    pub fn new(root: &Path) -> Harness {
        Harness { root: root.join("harness"), cache: RefCell::new(HashMap::new()) }
    }

    fn load(&self, name: &str) -> String {
        if let Some(s) = self.cache.borrow().get(name) {
            return s.clone();
        }
        let text = std::fs::read_to_string(self.root.join(name)).unwrap_or_default();
        self.cache.borrow_mut().insert(name.to_string(), text.clone());
        text
    }
}

const TIMEOUT: Duration = Duration::from_secs(40);

fn error_name(vm: &mut Vm, e: &Value) -> String {
    if let View::Obj(o) = e.view() {
        if let Some(s) = vm.get_str(o, "name").ok().and_then(|v| v.as_str().map(|s| s.to_rust())) {
            return s;
        }
        if let Some(c) = vm.get_str(o, "constructor").ok().and_then(|v| v.as_object().cloned()) {
            if let Some(s) = vm.get_str(&c, "name").ok().and_then(|v| v.as_str().map(|s| s.to_rust())) {
                return s;
            }
        }
    }
    "Error".into()
}

fn describe(vm: &mut Vm, e: &Value) -> String {
    let name = error_name(vm, e);
    let message = match e.view() {
        View::Obj(o) => match vm.get_str(o, "message") {
            Ok(v) if v.is_str() => v.as_str().unwrap().to_rust(),
            _ => String::new(),
        },
        _ => overture_engine::builtins::inspect(vm, e),
    };
    format!("{name}: {message}")
}

fn install_host(vm: &mut Vm, output: &Rc<RefCell<String>>) -> overture_engine::object::Obj {
    let sink = output.clone();
    let print = vm.native_fn("print", 1, move |vm, _, args, _| {
        let line: Vec<String> = args
            .iter()
            .map(|a| match vm.to_string(a) {
                Ok(s) => s.to_rust(),
                Err(_) => "?".into(),
            })
            .collect();
        sink.borrow_mut().push_str(&line.join(" "));
        sink.borrow_mut().push('\n');
        Ok(Value::Undefined)
    });
    vm.global.set_raw("print", Value::Obj(print), overture_engine::property::HIDDEN);
    let host = vm.new_object();
    host.set_raw("global", Value::Obj(vm.global.clone()), overture_engine::property::HIDDEN);
    vm.def_fn(&host, "gc", 0, |_, _, _, _| Ok(Value::Undefined));
    vm.def_fn(&host, "detachArrayBuffer", 1, |vm, _, args, _| {
        overture_engine::builtins::detach_array_buffer(vm, &args.first().cloned().unwrap_or(Value::Undefined))?;
        Ok(Value::Null)
    });
    vm.def_fn(&host, "evalScript", 1, |vm, _, args, _| {
        let src = vm.to_string(&args.first().cloned().unwrap_or(Value::Undefined))?;
        vm.run_script(&src.to_rust())
    });
    let dda = vm.native_html_dda(|_, _, _, _| Ok(Value::Null));
    host.set_raw("AbstractModuleSource", vm.intr_ctor("AbstractModuleSource"), overture_engine::property::HIDDEN);
    host.set_raw("IsHTMLDDA", Value::Obj(dda), overture_engine::property::HIDDEN);
    let realm_output = output.clone();
    vm.def_fn(&host, "createRealm", 0, move |vm, _, _, _| {
        let id = vm.new_realm();
        let created = vm.in_realm(id, |vm| install_host(vm, &realm_output));
        Ok(Value::Obj(created))
    });
    vm.global.set_raw("$262", Value::Obj(host.clone()), overture_engine::property::HIDDEN);
    host
}

pub static JIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct JitGuard(bool);

impl JitGuard {
    fn new() -> JitGuard {
        let on = JIT.load(std::sync::atomic::Ordering::Relaxed);
        if on {
            let _ = overture_compiler::bc::enable_native_jit(true);
        }
        JitGuard(on)
    }
}

impl Drop for JitGuard {
    fn drop(&mut self) {
        if self.0 {
            overture_compiler::bc::release_native_jit();
        }
    }
}

fn canonical(path: &Path) -> String {
    let p = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = p.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
    text.strip_prefix("//?/").map(str::to_string).unwrap_or(text)
}

fn run_module_once(prelude: &str, source: &str, path: &Path, meta: &Meta) -> Outcome {
    let output = Rc::new(RefCell::new(String::new()));
    let _jit = JitGuard::new();
    overture_engine::features::register_all();
    let mut vm = Vm::new();
    vm.deadline = Some(Instant::now() + TIMEOUT);
    vm.script_origin = Rc::from(canonical(path).as_str());
    install_host(&mut vm, &output);
    let result = vm.run_script(prelude).and_then(|_| {
        let promise = overture_engine::module::run_main(&mut vm, &canonical(path), source)?;
        vm.run_event_loop()?;
        match overture_engine::promise::promise_state(&promise) {
            Some(overture_engine::promise::State::Rejected(e)) => Err(e),
            _ => Ok(()),
        }
    });
    let outcome = judge(&mut vm, result, meta.negative_type.as_deref(), meta, &output);
    vm.teardown();
    outcome
}

fn run_once(source: &str, path: &Path, meta: &Meta) -> Outcome {
    let output = Rc::new(RefCell::new(String::new()));
    let _jit = JitGuard::new();
    overture_engine::features::register_all();
    let mut vm = Vm::new();
    vm.deadline = Some(Instant::now() + TIMEOUT);
    vm.script_origin = Rc::from(canonical(path).as_str());
    install_host(&mut vm, &output);
    let result = vm.run_script(source).and_then(|_| vm.run_event_loop());
    let negative = meta.negative_type.as_deref();
    let outcome = judge(&mut vm, result, negative, meta, &output);
    vm.teardown();
    outcome
}

fn judge(
    vm: &mut Vm,
    result: Result<(), Value>,
    negative: Option<&str>,
    meta: &Meta,
    output: &Rc<RefCell<String>>,
) -> Outcome {
    match (result, negative) {
        (Ok(()), None) => {
            if meta.has_flag("async") {
                let out = output.borrow();
                if out.contains("Test262:AsyncTestFailure") {
                    return Outcome::Fail(out.lines().find(|l| l.contains("AsyncTestFailure")).unwrap_or("").into());
                }
                if !out.contains("Test262:AsyncTestComplete") {
                    return Outcome::Fail("async test did not complete".into());
                }
            }
            Outcome::Pass
        }
        (Ok(()), Some(t)) => Outcome::Fail(format!("expected {t} but no error was thrown")),
        (Err(e), Some(t)) => {
            let name = error_name(vm, &e);
            if name == t {
                Outcome::Pass
            } else {
                Outcome::Fail(format!("expected {t} but got {}", describe(vm, &e)))
            }
        }
        (Err(e), None) => Outcome::Fail(describe(vm, &e)),
    }
}

pub fn run_test(path: &Path, harness: &Harness) -> Outcome {
    let Ok(source) = std::fs::read_to_string(path) else {
        return Outcome::Skip("unreadable");
    };
    let meta = meta::parse(&source);
    if meta.includes.iter().any(|i| i == "atomicsHelper.js") {
        return Outcome::Skip("agent");
    }
    if meta.has_flag("CanBlockIsFalse") {
        return Outcome::Skip("cannot block");
    }
    let raw = meta.has_flag("raw");
    let mut prelude = String::new();
    if !raw {
        prelude.push_str(&harness.load("assert.js"));
        prelude.push('\n');
        prelude.push_str(&harness.load("sta.js"));
        prelude.push('\n');
        if meta.has_flag("async") {
            prelude.push_str(&harness.load("doneprintHandle.js"));
            prelude.push('\n');
        }
        for inc in &meta.includes {
            prelude.push_str(&harness.load(inc));
            prelude.push('\n');
        }
    }
    if meta.has_flag("module") {
        let run = || run_module_once(&prelude, &source, path, &meta);
        return match catch_unwind(AssertUnwindSafe(run)) {
            Ok(o) => o,
            Err(_) => Outcome::Fail("panic".into()),
        };
    }
    let modes: Vec<bool> = if raw || meta.has_flag("noStrict") {
        vec![false]
    } else if meta.has_flag("onlyStrict") {
        vec![true]
    } else {
        vec![false, true]
    };
    for strict in modes {
        let full = if strict { format!("\"use strict\";\n{prelude}{source}") } else { format!("{prelude}{source}") };
        let outcome = match catch_unwind(AssertUnwindSafe(|| run_once(&full, path, &meta))) {
            Ok(o) => o,
            Err(p) => {
                let msg = p
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                Outcome::Fail(format!("panic: {msg}"))
            }
        };
        if let Outcome::Fail(m) = outcome {
            return Outcome::Fail(if strict { format!("[strict] {m}") } else { m });
        }
    }
    Outcome::Pass
}
