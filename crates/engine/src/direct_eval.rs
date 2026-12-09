use crate::value::View;
use crate::bytecode::FuncCode;
use crate::features::compile_eval;
use crate::env::{Env, EnvKind};
use crate::interp::{run, Delegate, Frame};
use crate::property::{Prop, PropKey, CONFIGURABLE, ENUMERABLE, WRITABLE};
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::{ErrorKind, Vm};
use std::rc::Rc;

enum VarHome {
    Function(Env),
    Global,
}

impl Vm {
    pub fn eval_code(&mut self, source: &JsStr, env: Option<Env>, flags: u32) -> JsResult<Value> {
        let privates = private_names_in(&env);
        let code = self.compile_eval_with(source, flags, &privates)?;
        self.run_eval_code(code, env)
    }

    pub fn compile_eval_source(&mut self, source: &JsStr, flags: u32) -> JsResult<Rc<FuncCode>> {
        self.compile_eval_with(source, flags, &[])
    }

    fn compile_eval_with(&mut self, source: &JsStr, flags: u32, privates: &[String]) -> JsResult<Rc<FuncCode>> {
        match compile_eval(&source.to_rust(), self.script_origin.clone(), flags, privates) {
            Ok(c) => Ok(c),
            Err(e) => {
                if let Some(m) = e.0.strip_prefix("EvalError: ") {
                    return self.throw(ErrorKind::Eval, m);
                }
                let msg = e.0.strip_prefix("SyntaxError: ").unwrap_or(&e.0).to_string();
                self.throw(ErrorKind::Syntax, &msg)
            }
        }
    }

    pub fn run_eval_code(&mut self, code: Rc<FuncCode>, env: Option<Env>) -> JsResult<Value> {
        let mut frame = Frame {
            code,
            pc: 0,
            stack: Vec::new(),
            env,
            fn_env: None,
            handlers: Vec::new(),
            args: Vec::new(),
            retval: Value::Undefined,
            func: None,
            delegate: Delegate::Idle,
        };
        run(self, &mut frame)?;
        Ok(std::mem::replace(&mut frame.retval, Value::Undefined))
    }

    fn eval_var_home(&mut self, env: &Option<Env>, name: &JsStr) -> JsResult<VarHome> {
        let mut cursor = env.clone();
        while let Some(e) = cursor {
            let (is_var, declared, parent) = {
                let d = e.borrow();
                let declared = d.layout.names.iter().any(|n| n == name);
                (d.layout.var_scope && matches!(d.kind, EnvKind::Declarative), declared, d.parent.clone())
            };
            if is_var {
                return Ok(VarHome::Function(e));
            }
            if declared {
                return self.syntax_error(&format!("Identifier '{name}' has already been declared"));
            }
            cursor = parent;
        }
        if self.global_lex.contains_key(name) {
            return self.syntax_error(&format!("Identifier '{name}' has already been declared"));
        }
        Ok(VarHome::Global)
    }

    fn append_var(env: &Env, name: &JsStr) -> usize {
        let mut d = env.borrow_mut();
        if let Some(i) = d.layout.names.iter().position(|n| n == name) {
            return i;
        }
        let mut names = d.layout.names.clone();
        let mut tdz = d.layout.tdz.clone();
        let mut konst = d.layout.konst.clone();
        konst.resize(names.len(), 0);
        names.push(name.clone());
        tdz.push(false);
        konst.push(3);
        d.layout = crate::bytecode::ScopeLayout::function(names, tdz, konst);
        d.vars.push(Value::Undefined);
        d.vars.len() - 1
    }

    pub fn check_eval_decl(&mut self, env: &Option<Env>, name: &JsStr, is_func: bool) -> JsResult<()> {
        match self.eval_var_home(env, name)? {
            VarHome::Function(e) => {
                let lexical = {
                    let d = e.borrow();
                    d.layout.names.iter().position(|n| n == name).is_some_and(|i| d.layout.tdz[i])
                };
                if lexical {
                    return self.syntax_error(&format!("Identifier '{name}' has already been declared"));
                }
                Ok(())
            }
            VarHome::Global if is_func => self.check_global_func(name),
            VarHome::Global => self.check_global_var(name),
        }
    }

    pub fn declare_eval_var(&mut self, env: &Option<Env>, name: &JsStr) -> JsResult<()> {
        match self.eval_var_home(env, name)? {
            VarHome::Function(e) => {
                let lexical = {
                    let d = e.borrow();
                    d.layout.names.iter().position(|n| n == name).is_some_and(|i| d.layout.tdz[i])
                };
                if lexical {
                    return self.syntax_error(&format!("Identifier '{name}' has already been declared"));
                }
                Self::append_var(&e, name);
            }
            VarHome::Global => {
                let key = PropKey::from_jsstr(name.clone());
                let g = self.global.clone();
                if g.get_own(&key).is_none() {
                    if !g.borrow().props.extensible {
                        return self.type_error("Cannot define global variable on a non-extensible global object");
                    }
                    g.borrow_mut().props.insert(key, Prop::data(Value::Undefined, WRITABLE | ENUMERABLE | CONFIGURABLE));
                }
            }
        }
        Ok(())
    }

    pub fn declare_eval_hoist(&mut self, env: &Option<Env>, name: &JsStr) {
        if let Ok(VarHome::Function(e)) = self.eval_var_home(env, name) {
            let blocked = {
                let d = e.borrow();
                d.layout.names.iter().position(|n| n == name).is_some_and(|i| d.layout.tdz[i])
            };
            if !blocked {
                Self::append_var(&e, name);
            }
            return;
        }
        let _ = self.declare_eval_var(env, name);
    }

    pub fn assign_eval_var(&mut self, env: &Option<Env>, name: &JsStr, value: Value) -> JsResult<()> {
        let mut cursor = env.clone();
        while let Some(e) = cursor {
            let (is_var, parent) = {
                let d = e.borrow();
                (d.layout.var_scope && matches!(d.kind, EnvKind::Declarative), d.parent.clone())
            };
            if is_var {
                let slot = e.borrow().layout.names.iter().position(|n| n == name);
                if let Some(i) = slot {
                    e.set(i, value);
                }
                return Ok(());
            }
            cursor = parent;
        }
        let key = PropKey::from_jsstr(name.clone());
        let g = self.global.clone();
        if g.get_own(&key).is_some() {
            let recv = Value::Obj(g.clone());
            self.set(&g, &key, value, &recv)?;
        }
        Ok(())
    }

    pub fn declare_eval_func(&mut self, env: &Option<Env>, name: &JsStr, value: Value) -> JsResult<()> {
        match self.eval_var_home(env, name)? {
            VarHome::Function(e) => {
                let slot = Self::append_var(&e, name);
                e.set(slot, value);
            }
            VarHome::Global => {
                let key = PropKey::from_jsstr(name.clone());
                let g = self.global.clone();
                match g.get_own(&key) {
                    Some(p) if !p.configurable() => {
                        let recv = Value::Obj(g.clone());
                        if !self.set(&g, &key, value, &recv)? {
                            return self.type_error(&format!("Cannot redefine global function '{name}'"));
                        }
                    }
                    Some(_) => {
                        g.borrow_mut().props.insert(key, Prop::data(value, WRITABLE | ENUMERABLE | CONFIGURABLE));
                    }
                    None => {
                        if !g.borrow().props.extensible {
                            return self.type_error("Cannot define global function on a non-extensible global object");
                        }
                        g.borrow_mut().props.insert(key, Prop::data(value, WRITABLE | ENUMERABLE | CONFIGURABLE));
                    }
                }
            }
        }
        Ok(())
    }
}

pub fn is_direct_eval(vm: &Vm, func: &Value) -> bool {
    match (func.view(), vm.intr.protos.get("eval")) {
        (View::Obj(o), Some(e)) => o.ptr_eq(e),
        _ => false,
    }
}

fn private_names_in(env: &Option<Env>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut cursor = env.clone();
    while let Some(e) = cursor {
        {
            let d = e.borrow();
            for n in d.layout.names.iter() {
                if n.units().first() == Some(&(b'#' as u16)) {
                    let s = n.to_rust();
                    if !names.contains(&s) {
                        names.push(s);
                    }
                }
            }
        }
        cursor = e.parent();
    }
    names
}
