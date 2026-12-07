use crate::value::View;
use crate::env::{Env, EnvKind};
use crate::object::Obj;
use crate::property::{Prop, PropKey, ENUMERABLE, WRITABLE};
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::{LexBinding, Vm};

pub enum Binding {
    Slot(Env, usize),
    Object(Obj),
}

impl Vm {
    pub fn tdz_error<T>(&mut self, name: &JsStr) -> JsResult<T> {
        self.reference_error(&format!("Cannot access '{name}' before initialization"))
    }

    pub fn get_global(&mut self, name: &JsStr, or_undefined: bool) -> JsResult<Value> {
        if let Some(b) = self.global_lex.get(name) {
            if b.value.is_empty() {
                return self.tdz_error(name);
            }
            return Ok(b.value.clone());
        }
        let key = PropKey::from_jsstr(name.clone());
        let g = self.global.clone();
        if self.has_property(&g, &key)? {
            return self.get(&g, &key);
        }
        if or_undefined {
            return Ok(Value::Undefined);
        }
        self.reference_error(&format!("{name} is not defined"))
    }

    pub fn set_global(&mut self, name: &JsStr, v: Value, strict: bool) -> JsResult<()> {
        if let Some(b) = self.global_lex.get_mut(name) {
            if b.value.is_empty() {
                return self.tdz_error(name);
            }
            if !b.mutable {
                return self.type_error("Assignment to constant variable.");
            }
            b.value = v;
            return Ok(());
        }
        let key = PropKey::from_jsstr(name.clone());
        let g = self.global.clone();
        if strict && !self.has_property(&g, &key)? {
            return self.reference_error(&format!("{name} is not defined"));
        }
        let recv = Value::Obj(g.clone());
        let ok = self.set(&g, &key, v, &recv)?;
        if !ok && strict {
            return self.type_error(&format!("Cannot assign to read only property '{name}'"));
        }
        Ok(())
    }

    pub fn global_binding_exists(&mut self, name: &JsStr) -> JsResult<bool> {
        if self.global_lex.contains_key(name) {
            return Ok(true);
        }
        let g = self.global.clone();
        self.has_property(&g, &PropKey::from_jsstr(name.clone()))
    }

    pub fn check_global_lex(&mut self, name: &JsStr) -> JsResult<()> {
        let key = PropKey::from_jsstr(name.clone());
        let clash = self.global_lex.contains_key(name) || self.global.get_own(&key).is_some_and(|p| !p.configurable());
        if clash {
            return self.syntax_error(&format!("Identifier '{name}' has already been declared"));
        }
        Ok(())
    }

    pub fn check_global_var(&mut self, name: &JsStr) -> JsResult<()> {
        if self.global_lex.contains_key(name) {
            return self.syntax_error(&format!("Identifier '{name}' has already been declared"));
        }
        let key = PropKey::from_jsstr(name.clone());
        if self.global.get_own(&key).is_none() && !self.global.borrow().props.extensible {
            return self.type_error("Cannot define global variable on a non-extensible global object");
        }
        Ok(())
    }

    pub fn check_global_func(&mut self, name: &JsStr) -> JsResult<()> {
        if self.global_lex.contains_key(name) {
            return self.syntax_error(&format!("Identifier '{name}' has already been declared"));
        }
        let key = PropKey::from_jsstr(name.clone());
        let ok = match self.global.get_own(&key) {
            Some(p) if p.configurable() => true,
            Some(p) => !p.is_accessor() && p.writable() && p.enumerable(),
            None => self.global.borrow().props.extensible,
        };
        if !ok {
            return self.type_error(&format!("Cannot define global function '{name}'"));
        }
        Ok(())
    }

    pub fn declare_global_lex(&mut self, name: &JsStr, mutable: bool) -> JsResult<()> {
        let key = PropKey::from_jsstr(name.clone());
        let already =
            self.global_lex.contains_key(name) || self.global.get_own(&key).is_some_and(|p| !p.configurable());
        if already {
            return self.syntax_error(&format!("Identifier '{name}' has already been declared"));
        }
        self.global_lex.insert(name.clone(), LexBinding { value: Value::Empty, mutable });
        self.lex_epoch = self.lex_epoch.wrapping_add(1);
        Ok(())
    }

    pub fn declare_global_var(&mut self, name: &JsStr) -> JsResult<()> {
        if self.global_lex.contains_key(name) {
            return self.syntax_error(&format!("Identifier '{name}' has already been declared"));
        }
        let key = PropKey::from_jsstr(name.clone());
        let g = self.global.clone();
        if g.get_own(&key).is_none() {
            g.borrow_mut().props.insert(key, Prop::data(Value::Undefined, WRITABLE | ENUMERABLE));
        }
        Ok(())
    }

    pub fn declare_global_func(&mut self, name: &JsStr, f: Value) -> JsResult<()> {
        if self.global_lex.contains_key(name) {
            return self.syntax_error(&format!("Identifier '{name}' has already been declared"));
        }
        let key = PropKey::from_jsstr(name.clone());
        let g = self.global.clone();
        match g.get_own(&key) {
            Some(p) if !p.configurable() => {
                let recv = Value::Obj(g.clone());
                self.set(&g, &key, f, &recv)?;
            }
            _ => {
                g.borrow_mut().props.insert(key, Prop::data(f, WRITABLE | ENUMERABLE));
            }
        }
        Ok(())
    }

    pub fn lookup_binding(&mut self, env: &Option<Env>, name: &JsStr) -> JsResult<Option<Binding>> {
        let mut cur = env.clone();
        while let Some(e) = cur {
            let (obj, slot, parent) = {
                let d = e.borrow();
                match &d.kind {
                    EnvKind::Object(o) => (Some(o.clone()), None, d.parent.clone()),
                    EnvKind::Declarative => (None, d.layout.names.iter().rposition(|n| n == name), d.parent.clone()),
                }
            };
            if let Some(o) = obj {
                let key = PropKey::from_jsstr(name.clone());
                if self.has_property(&o, &key)? {
                    let uk = PropKey::Sym(self.sym.unscopables.clone());
                    let blocked = match self.get(&o, &uk)?.view() {
                        View::Obj(u) => self.get(&u, &key)?.to_boolean(),
                        _ => false,
                    };
                    if !blocked {
                        return Ok(Some(Binding::Object(o)));
                    }
                }
            }
            if let Some(s) = slot {
                return Ok(Some(Binding::Slot(e, s)));
            }
            cur = parent;
        }
        Ok(None)
    }

    pub fn get_object_binding(&mut self, o: &Obj, name: &JsStr, strict: bool) -> JsResult<Value> {
        let key = PropKey::from_jsstr(name.clone());
        if !self.has_property(o, &key)? {
            if strict {
                return self.reference_error(&format!("{name} is not defined"));
            }
            return Ok(Value::Undefined);
        }
        self.get(o, &key)
    }

    pub fn get_name(&mut self, env: &Option<Env>, name: &JsStr, or_undefined: bool, strict: bool) -> JsResult<Value> {
        match self.lookup_binding(env, name)? {
            Some(Binding::Slot(e, s)) => {
                let v = e.get(s);
                if v.is_empty() {
                    return self.tdz_error(name);
                }
                Ok(v)
            }
            Some(Binding::Object(o)) => self.get_object_binding(&o, name, strict),
            None => {
                let special = name.units().first() == Some(&(b'%' as u16));
                if special {
                    return Ok(if name.to_rust() == "%this" { Value::Obj(self.global.clone()) } else { Value::Undefined });
                }
                self.get_global(name, or_undefined)
            }
        }
    }

    pub fn set_name(&mut self, env: &Option<Env>, name: &JsStr, v: Value, strict: bool) -> JsResult<()> {
        match self.lookup_binding(env, name)? {
            Some(Binding::Slot(e, s)) => self.assign_slot(&e, s, name, v, strict),
            Some(Binding::Object(o)) => {
                let key = PropKey::from_jsstr(name.clone());
                if !self.has_property(&o, &key)? && strict {
                    return self.reference_error(&format!("{name} is not defined"));
                }
                let recv = Value::Obj(o.clone());
                let ok = self.set(&o, &key, v, &recv)?;
                if !ok && strict {
                    return self.type_error(&format!("Cannot assign to read only property '{name}'"));
                }
                Ok(())
            }
            None => self.set_global(name, v, strict),
        }
    }

    pub fn assign_slot(&mut self, e: &Env, s: usize, name: &JsStr, v: Value, strict: bool) -> JsResult<()> {
        if e.get(s).is_empty() {
            return self.tdz_error(name);
        }
        let kind = e.borrow().layout.konst_at(s);
        match kind {
            0 | 3 => {}
            2 if !strict => return Ok(()),
            _ => return self.type_error("Assignment to constant variable."),
        }
        e.set(s, v);
        Ok(())
    }

    pub fn delete_name(&mut self, env: &Option<Env>, name: &JsStr) -> JsResult<bool> {
        match self.lookup_binding(env, name)? {
            Some(Binding::Slot(e, s)) => {
                if e.borrow().layout.konst_at(s) != 3 {
                    return Ok(false);
                }
                let mut d = e.borrow_mut();
                let mut names = d.layout.names.clone();
                names[s] = JsStr::empty();
                let layout = crate::bytecode::ScopeLayout::function(names, d.layout.tdz.clone(), d.layout.konst.clone());
                d.layout = layout;
                Ok(true)
            }
            Some(Binding::Object(o)) => self.delete(&o, &PropKey::from_jsstr(name.clone())),
            None => {
                if self.global_lex.contains_key(name) {
                    return Ok(false);
                }
                let g = self.global.clone();
                self.delete(&g, &PropKey::from_jsstr(name.clone()))
            }
        }
    }
}
