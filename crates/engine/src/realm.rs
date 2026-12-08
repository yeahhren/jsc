use crate::object::{Class, FuncKind, Obj};
use crate::string::JsStr;
use crate::value::Value;
use crate::vm::{Intrinsics, LexBinding, Vm};
use rustc_hash::FxHashMap;

pub struct RealmState {
    pub global: Obj,
    pub intr: Intrinsics,
    pub global_lex: FxHashMap<JsStr, LexBinding>,
}

enum Slot {
    ObjectProto,
    FunctionProto,
    ArrayProto,
    StringProto,
    NumberProto,
    BooleanProto,
    SymbolProto,
    Error(u8),
    Proto(&'static str),
    Ctor(&'static str),
}

impl Intrinsics {
    fn locate(&self, o: &Obj) -> Option<Slot> {
        let fixed = [
            (&self.object_proto, Slot::ObjectProto),
            (&self.function_proto, Slot::FunctionProto),
            (&self.array_proto, Slot::ArrayProto),
            (&self.string_proto, Slot::StringProto),
            (&self.number_proto, Slot::NumberProto),
            (&self.boolean_proto, Slot::BooleanProto),
            (&self.symbol_proto, Slot::SymbolProto),
        ];
        for (candidate, slot) in fixed {
            if candidate.ptr_eq(o) {
                return Some(slot);
            }
        }
        if let Some((k, _)) = self.error_protos.iter().find(|(_, v)| v.ptr_eq(o)) {
            return Some(Slot::Error(*k));
        }
        if let Some((k, _)) = self.protos.iter().find(|(_, v)| v.ptr_eq(o)) {
            return Some(Slot::Proto(k));
        }
        self.ctors.iter().find(|(_, v)| v.ptr_eq(o)).map(|(k, _)| Slot::Ctor(k))
    }

    fn fetch(&self, slot: &Slot) -> Option<Obj> {
        Some(match slot {
            Slot::ObjectProto => self.object_proto.clone(),
            Slot::FunctionProto => self.function_proto.clone(),
            Slot::ArrayProto => self.array_proto.clone(),
            Slot::StringProto => self.string_proto.clone(),
            Slot::NumberProto => self.number_proto.clone(),
            Slot::BooleanProto => self.boolean_proto.clone(),
            Slot::SymbolProto => self.symbol_proto.clone(),
            Slot::Error(k) => self.error_protos.get(k)?.clone(),
            Slot::Proto(k) => self.protos.get(k)?.clone(),
            Slot::Ctor(k) => self.ctors.get(k)?.clone(),
        })
    }
}

impl Vm {
    pub fn realm_switch(&mut self, to: u32) {
        if to == self.realm {
            return;
        }
        let incoming = self.realms[to as usize].take().expect("inactive realm state");
        let outgoing = RealmState {
            global: std::mem::replace(&mut self.global, incoming.global),
            intr: std::mem::replace(&mut self.intr, incoming.intr),
            global_lex: std::mem::replace(&mut self.global_lex, incoming.global_lex),
        };
        self.realms[self.realm as usize] = Some(outgoing);
        self.realm = to;
        self.sync_proto_words();
    }

    pub fn in_realm<T>(&mut self, id: u32, f: impl FnOnce(&mut Vm) -> T) -> T {
        let previous = self.realm;
        self.realm_switch(id);
        let result = f(self);
        self.realm_switch(previous);
        result
    }

    pub fn new_realm(&mut self) -> u32 {
        let id = self.realms.len() as u32;
        self.realms.push(Some(crate::vm::blank_realm()));
        self.in_realm(id, |vm| {
            vm.intr.array_proto.set_raw("length", Value::Num(0.0), crate::property::WRITABLE);
            let saved = std::mem::replace(&mut vm.script_origin, std::rc::Rc::from("native:realm"));
            crate::builtins::init(vm);
            vm.script_origin = saved;
        });
        id
    }

    pub fn function_realm(&self, f: &Obj) -> u32 {
        self.checked_function_realm(f).unwrap_or(self.realm)
    }

    pub fn checked_function_realm(&self, f: &Obj) -> Option<u32> {
        let next = match &f.borrow().class {
            Class::Function(k) => match &**k {
                FuncKind::Closure(c) => return Some(c.realm),
                FuncKind::Native(n) => return Some(n.realm),
                FuncKind::Bound(b) => b.target.clone(),
            },
            Class::Proxy(p) => p.target.clone()?,
            _ => return Some(self.realm),
        };
        self.checked_function_realm(&next)
    }

    pub fn is_foreign_array_ctor(&self, c: &Obj) -> bool {
        if !c.is_constructor() {
            return false;
        }
        let realm = self.function_realm(c);
        realm != self.realm
            && self
                .realms
                .get(realm as usize)
                .and_then(|r| r.as_ref())
                .and_then(|r| r.intr.ctors.get("Array"))
                .is_some_and(|a| a.ptr_eq(c))
    }

    pub fn proto_in_realm(&self, realm: u32, default: &Obj) -> Obj {
        if realm == self.realm {
            return default.clone();
        }
        let Some(slot) = self.intr.locate(default) else {
            return default.clone();
        };
        self.realms[realm as usize].as_ref().and_then(|r| r.intr.fetch(&slot)).unwrap_or_else(|| default.clone())
    }

    pub fn realm_global(&self, realm: u32) -> Obj {
        match self.realms.get(realm as usize).and_then(|r| r.as_ref()) {
            Some(state) => state.global.clone(),
            None => self.global.clone(),
        }
    }
}
