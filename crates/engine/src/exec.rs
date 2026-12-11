use crate::value::View;
use crate::arith::Arith;
use crate::bytecode::{Op, MF_GETTER, MF_PRIVATE, MF_SETTER, MF_STATIC};
use crate::convert::strict_equals;
use crate::env::Env;
use crate::interp::{Flow, Frame};
use crate::object::{Class, ClassField, FieldKind, FuncKind, Obj};
use crate::property::{Desc, Prop, PropKey, CONFIGURABLE, HIDDEN, WRITABLE};
use crate::string::JsStr;
use crate::symbol::Symbol;
use crate::value::{JsResult, Value};
use crate::vm::Vm;

fn key_of(f: &Frame, i: u32) -> PropKey {
    PropKey::from_jsstr(f.code.strs[i as usize].clone())
}

fn name_of(f: &Frame, i: u32) -> JsStr {
    f.code.strs[i as usize].clone()
}

pub(crate) fn describe(v: &Value) -> String {
    match v.view() {
        View::Undefined => "undefined".into(),
        View::Null => "null".into(),
        View::Str(s) => format!("\"{s}\""),
        View::Num(n) => overture_rt::js_num_to_string(n),
        View::Bool(b) => b.to_string(),
        _ => "value".into(),
    }
}

pub(crate) fn put_value(vm: &mut Vm, base: &Value, key: &PropKey, v: Value, strict: bool) -> JsResult<()> {
    let ok = match base.view() {
        View::Obj(o) => vm.set(o, key, v, base)?,
        View::Undefined | View::Null | View::Empty => {
            let name = key.as_jsstr().map(|s| s.to_rust()).unwrap_or_else(|| "symbol".into());
            let what = if base.is_null() { "null" } else { "undefined" };
            return vm.type_error(&format!("Cannot set properties of {what} (setting '{name}')"));
        }
        _ => {
            let proto = vm.proto_for_primitive(base);
            vm.set(&proto, key, v, base)?
        }
    };
    if !ok && strict {
        let name = key.as_jsstr().map(|s| s.to_rust()).unwrap_or_else(|| "symbol".into());
        return vm.type_error(&format!("Cannot assign to read only property '{name}' of object"));
    }
    Ok(())
}

pub(crate) fn require_object_coercible(vm: &mut Vm, v: &Value) -> JsResult<()> {
    if v.is_nullish() {
        let what = if v.is_null() { "null" } else { "undefined" };
        return vm.type_error(&format!("Cannot convert {what} to object"));
    }
    Ok(())
}

fn pop_args(f: &mut Frame, n: usize) -> Vec<Value> {
    let at = f.stack.len() - n;
    f.stack.drain(at..).collect()
}

fn spread_array(vm: &mut Vm, arr: &Value) -> JsResult<Vec<Value>> {
    match arr.view() {
        View::Obj(o) => vm.array_like_to_vec(o),
        _ => Ok(Vec::new()),
    }
}

fn closure_fields_push(o: &Obj, field: ClassField) {
    if let Class::Function(k) = &mut o.borrow_mut().class {
        if let FuncKind::Closure(c) = &mut **k {
            c.fields.push(field);
        }
    }
}

fn new_iter_pair(vm: &mut Vm, f: &mut Frame, v: &Value) -> JsResult<()> {
    let rec = match crate::builtins::array::pair_fast(vm, v) {
        Some(r) => r?,
        None => vm.get_iterator(v)?,
    };
    f.push(rec.iter);
    f.push(rec.next);
    Ok(())
}

#[inline(never)]
pub fn step_slow(vm: &mut Vm, f: &mut Frame, code: &crate::bytecode::FuncCode) -> JsResult<Flow> {
    let op = &code.ops[f.pc];
    f.pc += 1;
    let strict = code.strict;
    match op {
        Op::Undefined => f.push(Value::Undefined),
        Op::Null => f.push(Value::Null),
        Op::True => f.push(Value::Bool(true)),
        Op::False => f.push(Value::Bool(false)),
        Op::Empty => f.push(Value::Empty),
        Op::Num(n) => f.push(Value::Num(*n)),
        Op::BigInt(i) => {
            let text = name_of(f, *i).to_rust();
            match crate::bigint::parse_literal(&text) {
                Some(b) => f.push(Value::BigInt(crate::bigint::BigRef::new(b))),
                None => return vm.syntax_error("Invalid BigInt literal"),
            }
        }
        Op::Str(i) => f.push(Value::Str(name_of(f, *i))),
        Op::Pop => {
            f.pop();
        }
        Op::Dup => {
            let v = f.peek().clone();
            f.push(v);
        }
        Op::Dup2 => {
            let n = f.stack.len();
            let a = f.stack[n - 2].clone();
            let b = f.stack[n - 1].clone();
            f.push(a);
            f.push(b);
        }
        Op::Swap => {
            let n = f.stack.len();
            f.stack.swap(n - 1, n - 2);
        }
        Op::Rot3 => {
            let v = f.pop();
            let n = f.stack.len();
            f.stack.insert(n - 2, v);
        }
        Op::Rot4 => {
            let v = f.pop();
            let n = f.stack.len();
            f.stack.insert(n - 3, v);
        }
        Op::Bury(n) => {
            let v = f.pop();
            let at = f.stack.len() - *n as usize;
            f.stack.insert(at, v);
        }
        Op::SuperBase => {
            let home = f.pop();
            let base = match super_base(vm, &home)? {
                Some(b) => Value::Obj(b),
                None => Value::Null,
            };
            f.push(base);
        }
        Op::Pick(n) => {
            let v = f.stack[f.stack.len() - 1 - *n as usize].clone();
            f.push(v);
        }
        Op::GetVar(h, s) => {
            let env = f.env.as_ref().expect("scope chain");
            let v = env.read_at(*h as usize, *s as usize);
            if v.is_empty() {
                let env = env.ancestor(*h as usize);
                let name = env.borrow().layout.names[*s as usize].clone();
                if name.to_rust() == "%this" {
                    return vm.reference_error(
                        "Must call super constructor in derived class before accessing 'this' or returning from derived constructor",
                    );
                }
                return vm.tdz_error(&name);
            }
            f.push(v);
        }
        Op::SetVar(h, s) => {
            let v = f.pop();
            let env = f.env.as_ref().expect("scope chain");
            if !env.write_at(*h as usize, *s as usize, v) {
                let name = env.ancestor(*h as usize).borrow().layout.names[*s as usize].clone();
                return vm.tdz_error(&name);
            }
        }
        Op::InitVar(h, s) => {
            let v = f.pop();
            f.env.as_ref().expect("scope chain").ancestor(*h as usize).set(*s as usize, v);
        }
        Op::ThrowConstAssign(_) => return vm.type_error("Assignment to constant variable."),
        Op::GetGlobal(i) => {
            let v = vm.get_global(&name_of(f, *i), false)?;
            f.push(v);
        }
        Op::TypeofGlobal(i) => {
            let v = vm.get_global(&name_of(f, *i), true)?;
            f.push(v);
        }
        Op::SetGlobal(i) => {
            let v = f.pop();
            vm.set_global(&name_of(f, *i), v, strict)?;
        }
        Op::DeclareGlobalLex(i, mutable) => vm.declare_global_lex(&name_of(f, *i), *mutable)?,
        Op::InitGlobalLex(i) => {
            let v = f.pop();
            let name = name_of(f, *i);
            if let Some(b) = vm.global_lex.get_mut(&name) {
                b.value = v;
            }
        }
        Op::CheckGlobalLex(i) => vm.check_global_lex(&name_of(f, *i))?,
        Op::CheckGlobalVar(i) => vm.check_global_var(&name_of(f, *i))?,
        Op::CheckGlobalFunc(i) => vm.check_global_func(&name_of(f, *i))?,
        Op::DeclareGlobalVar(i) => vm.declare_global_var(&name_of(f, *i))?,
        Op::DeclareGlobalFunc(i) => {
            let v = f.pop();
            vm.declare_global_func(&name_of(f, *i), v)?;
        }
        Op::CheckEvalVar(i) => vm.check_eval_decl(&f.env.clone(), &name_of(f, *i), false)?,
        Op::CheckEvalFunc(i) => vm.check_eval_decl(&f.env.clone(), &name_of(f, *i), true)?,
        Op::DeclareEvalVar(i) => vm.declare_eval_var(&f.env.clone(), &name_of(f, *i))?,
        Op::DeclareEvalFunc(i) => {
            let v = f.pop();
            vm.declare_eval_func(&f.env.clone(), &name_of(f, *i), v)?;
        }
        Op::DeclareEvalHoist(i) => vm.declare_eval_hoist(&f.env.clone(), &name_of(f, *i)),
        Op::SetEvalVar(i) => {
            let v = f.pop();
            vm.assign_eval_var(&f.env.clone(), &name_of(f, *i), v)?;
        }
        Op::GetName(i) => {
            let v = vm.get_name(&f.env.clone(), &name_of(f, *i), false, strict)?;
            f.push(v);
        }
        Op::TypeofName(i) => {
            let v = vm.get_name(&f.env.clone(), &name_of(f, *i), true, strict)?;
            f.push(v);
        }
        Op::ResolveName(i) => {
            let name = name_of(f, *i);
            let env = f.env.clone();
            let holder = match vm.lookup_binding(&env, &name)? {
                Some(crate::names::Binding::Object(o)) => Value::Obj(o),
                Some(crate::names::Binding::Slot(e, slot)) => {
                    let mut hops = 0usize;
                    let mut cur = env;
                    while let Some(c) = cur {
                        if c.ptr_eq(&e) {
                            break;
                        }
                        hops += 1;
                        cur = c.parent();
                    }
                    Value::Num(((hops << 20) | slot) as f64)
                }
                None if vm.global_binding_exists(&name)? => Value::Undefined,
                None => Value::Null,
            };
            f.push(holder);
        }
        Op::HolderThis => {
            let h = f.pop();
            f.push(if h.is_object() { h } else { Value::Undefined });
        }
        Op::GetNameRef(i) => {
            let holder = f.pop();
            let name = name_of(f, *i);
            let v = match holder.view() {
                View::Obj(o) => vm.get_object_binding(&o, &name, strict)?,
                View::Num(code) => {
                    let code = code as usize;
                    let env = f.env.as_ref().expect("scope chain").ancestor(code >> 20);
                    let v = env.get(code & 0xFFFFF);
                    if v.is_empty() {
                        return vm.tdz_error(&name);
                    }
                    v
                }
                _ => vm.get_global(&name, false)?,
            };
            f.push(v);
        }
        Op::SetNameRef(i, under) => {
            let v = f.pop();
            let keep = if *under { Some(f.pop()) } else { None };
            let holder = f.pop();
            let name = name_of(f, *i);
            match holder.view() {
                View::Obj(o) => {
                    let key = PropKey::from_jsstr(name.clone());
                    if !vm.has_property(&o, &key)? && strict {
                        return vm.reference_error(&format!("{name} is not defined"));
                    }
                    let recv = Value::Obj(o.clone());
                    let ok = vm.set(&o, &key, v.clone(), &recv)?;
                    if !ok && strict {
                        return vm.type_error("Cannot assign to read only property");
                    }
                }
                View::Num(code) => {
                    let code = code as usize;
                    let env = f.env.as_ref().expect("scope chain").ancestor(code >> 20);
                    vm.assign_slot(&env, code & 0xFFFFF, &name, v.clone(), strict)?;
                }
                View::Null if strict => return vm.reference_error(&format!("{name} is not defined")),
                _ => vm.set_global(&name, v.clone(), strict)?,
            }
            f.push(keep.unwrap_or(v));
        }
        Op::SetName(i) => {
            let v = f.pop();
            vm.set_name(&f.env.clone(), &name_of(f, *i), v, strict)?;
        }
        Op::DeleteName(i) => {
            let r = vm.delete_name(&f.env.clone(), &name_of(f, *i))?;
            f.push(Value::Bool(r));
        }
        Op::PushScope(i) => {
            let layout = code.layouts[*i as usize].clone();
            f.env = Some(Env::new(layout, f.env.take()));
        }
        Op::PopScope => {
            let parent = f.env.as_ref().and_then(|e| e.parent());
            f.env = parent;
        }
        Op::CopyScope => {
            f.env = f.env.as_ref().map(|e| e.copy());
        }
        Op::GuardCall(_, _, t) | Op::HofGuard(_, t) | Op::GuardAcc(_, t) => {
            f.pc = *t as usize;
        }
        Op::NewArrayCap => {
            let n = f.pop();
            let cap = match n.view() {
                View::Num(x) if x >= 0.0 && x <= 1.0e8 => x as usize,
                _ => 0,
            };
            let a = vm.new_array(Vec::new());
            a.borrow_mut().props.elems_mut().reserve_nums(cap);
            f.push(Value::Obj(a));
        }
        Op::Tni(id, argc) => {
            let n = f.stack.len() - *argc as usize;
            let r = crate::tni::exec(vm, *id, &f.stack[n..]);
            f.stack.truncate(n);
            f.push(r?);
        }
        Op::ArgCount => {
            let n = f.args.len();
            f.push(Value::Num(n as f64));
        }
        Op::HofElem(_) => {
            return vm.type_error("internal: tier-2 only opcode");
        }
        Op::VecLoop(k, t) => {
            for _ in 0..(*k & 0xff) {
                f.pop();
            }
            f.pc = *t as usize;
        }
        Op::GetVarEnv(..) | Op::SetVarEnv(..) => {
            return vm.type_error("internal: tier-2 only opcode");
        }
        Op::GuardFn(_, t) | Op::GuardProp(_, t) => {
            f.pop();
            f.pc = *t as usize;
        }
        Op::PushWith => {
            let v = f.pop();
            let o = vm.to_object(&v)?;
            f.env = Some(Env::with_object(o, f.env.take()));
        }
        Op::GetProp(i) => {
            let o = f.pop();
            let v = vm.get_v(&o, &key_of(f, *i))?;
            f.push(v);
        }
        Op::SetProp(i) => {
            let v = f.pop();
            let o = f.pop();
            put_value(vm, &o, &key_of(f, *i), v.clone(), strict)?;
            f.push(v);
        }
        Op::GetElem => {
            let k = f.pop();
            let o = f.pop();
            require_object_coercible(vm, &o)?;
            let key = vm.to_property_key(&k)?;
            let v = vm.get_v(&o, &key)?;
            crate::strip::check_elem(vm, &o, &key, &v)?;
            f.push(v);
        }
        Op::SetElem => {
            let v = f.pop();
            let k = f.pop();
            let o = f.pop();
            if o.is_nullish() {
                return vm.type_error("Cannot set properties of undefined or null");
            }
            let key = vm.to_property_key(&k)?;
            put_value(vm, &o, &key, v.clone(), strict)?;
            f.push(v);
        }
        Op::DeleteProp(i) => {
            let o = f.pop();
            let r = delete_value(vm, &o, &key_of(f, *i), strict)?;
            f.push(Value::Bool(r));
        }
        Op::DeleteElem => {
            let k = f.pop();
            let o = f.pop();
            require_object_coercible(vm, &o)?;
            let key = vm.to_property_key(&k)?;
            let r = delete_value(vm, &o, &key, strict)?;
            f.push(Value::Bool(r));
        }
        Op::GetSuperProp(i) => {
            let home = f.pop();
            let this = f.pop();
            let v = super_get(vm, &home, &key_of(f, *i), &this)?;
            f.push(v);
        }
        Op::GetSuperElem => {
            let k = f.pop();
            let home = f.pop();
            let this = f.pop();
            let key = vm.to_property_key(&k)?;
            let v = super_get(vm, &home, &key, &this)?;
            f.push(v);
        }
        Op::SetSuperProp(i) => {
            let v = f.pop();
            let home = f.pop();
            let this = f.pop();
            super_set(vm, &home, &key_of(f, *i), v.clone(), &this, strict)?;
            f.push(v);
        }
        Op::SetSuperElem => {
            let v = f.pop();
            let k = f.pop();
            let home = f.pop();
            let this = f.pop();
            let key = vm.to_property_key(&k)?;
            super_set(vm, &home, &key, v.clone(), &this, strict)?;
            f.push(v);
        }
        Op::GetPrivate => {
            let sym = f.pop();
            let o = f.pop();
            let v = private_get(vm, &o, &sym)?;
            f.push(v);
        }
        Op::SetPrivate => {
            let v = f.pop();
            let sym = f.pop();
            let o = f.pop();
            private_set(vm, &o, &sym, v.clone())?;
            f.push(v);
        }
        Op::HasPrivate => {
            let o = f.pop();
            let sym = f.pop();
            let (View::Obj(o), View::Sym(s)) = ((&o).view(), (&sym).view()) else {
                return vm.type_error("Cannot use 'in' operator to search for a private field in a non-object");
            };
            let has = o.borrow().props.contains_key(&PropKey::Sym(s.clone()));
            f.push(Value::Bool(has));
        }
        Op::DefinePrivate => {
            let v = f.pop();
            let sym = f.pop();
            let o = f.peek().clone();
            if let (View::Obj(o), View::Sym(s)) = ((&o).view(), (&sym).view()) {
                vm.private_add(o, &PropKey::Sym(s.clone()), Prop::data(v, WRITABLE))?;
            }
        }
        Op::NewPrivateName(i) => {
            let s = Symbol::private(name_of(f, *i));
            f.push(Value::Sym(s));
        }
        Op::BindThis(h, s) => {
            let env = f.env.as_ref().expect("scope chain").ancestor(*h as usize);
            if !env.get(*s as usize).is_empty() {
                return vm.reference_error("Super constructor may only be called once");
            }
            let v = f.peek().clone();
            env.set(*s as usize, v);
        }
        Op::InitFields => {
            let ctor = f.pop();
            let this = f.peek().clone();
            if let (View::Obj(t), View::Obj(c)) = ((&this).view(), (&ctor).view()) {
                vm.initialize_fields(t, c)?;
            }
        }
        Op::Add => {
            let b = f.pop();
            let a = f.pop();
            let r = vm.op_add(a, b)?;
            f.push(r);
        }
        Op::Sub => arith(vm, f, Arith::Sub)?,
        Op::Mul => arith(vm, f, Arith::Mul)?,
        Op::Div => arith(vm, f, Arith::Div)?,
        Op::Mod => arith(vm, f, Arith::Mod)?,
        Op::Exp => arith(vm, f, Arith::Exp)?,
        Op::BitAnd => arith(vm, f, Arith::BitAnd)?,
        Op::BitOr => arith(vm, f, Arith::BitOr)?,
        Op::BitXor => arith(vm, f, Arith::BitXor)?,
        Op::Shl => arith(vm, f, Arith::Shl)?,
        Op::Shr => arith(vm, f, Arith::Shr)?,
        Op::UShr => arith(vm, f, Arith::UShr)?,
        Op::Eq => {
            let b = f.pop();
            let a = f.pop();
            let r = vm.loose_equals(&a, &b)?;
            f.push(Value::Bool(r));
        }
        Op::Ne => {
            let b = f.pop();
            let a = f.pop();
            let r = vm.loose_equals(&a, &b)?;
            f.push(Value::Bool(!r));
        }
        Op::StrictEq => {
            let b = f.pop();
            let a = f.pop();
            f.push(Value::Bool(strict_equals(&a, &b)));
        }
        Op::StrictNe => {
            let b = f.pop();
            let a = f.pop();
            f.push(Value::Bool(!strict_equals(&a, &b)));
        }
        Op::Lt => {
            let b = f.pop();
            let a = f.pop();
            let r = vm.op_lt(&a, &b)?;
            f.push(Value::Bool(r));
        }
        Op::Le => {
            let b = f.pop();
            let a = f.pop();
            let r = vm.op_le(&a, &b)?;
            f.push(Value::Bool(r));
        }
        Op::Gt => {
            let b = f.pop();
            let a = f.pop();
            let r = vm.op_gt(&a, &b)?;
            f.push(Value::Bool(r));
        }
        Op::Ge => {
            let b = f.pop();
            let a = f.pop();
            let r = vm.op_ge(&a, &b)?;
            f.push(Value::Bool(r));
        }
        Op::In => {
            let o = f.pop();
            let k = f.pop();
            let r = vm.op_in(&k, &o)?;
            f.push(Value::Bool(r));
        }
        Op::HasProp(i) => {
            let o = f.pop();
            let r = vm.op_has(&key_of(f, *i), &o)?;
            f.push(Value::Bool(r));
        }
        Op::InstanceOf => {
            let t = f.pop();
            let v = f.pop();
            let r = vm.instance_of(&v, &t)?;
            f.push(Value::Bool(r));
        }
        Op::Neg => {
            let v = f.pop();
            let r = vm.op_neg(v)?;
            f.push(r);
        }
        Op::Plus => {
            let v = f.pop();
            let n = vm.to_number(&v)?;
            f.push(Value::Num(n));
        }
        Op::Not => {
            let v = f.pop();
            f.push(Value::Bool(!v.to_boolean()));
        }
        Op::BitNot => {
            let v = f.pop();
            let r = vm.op_bitnot(v)?;
            f.push(r);
        }
        Op::Typeof => {
            let v = f.pop();
            let t = vm.typeof_str(&v);
            f.push(t);
        }
        Op::Inc => {
            let v = f.pop();
            let r = vm.op_inc(v, 1.0)?;
            f.push(r);
        }
        Op::Dec => {
            let v = f.pop();
            let r = vm.op_inc(v, -1.0)?;
            f.push(r);
        }
        Op::ToNumeric => {
            let v = f.pop();
            let r = vm.to_numeric(&v)?;
            f.push(r);
        }
        Op::ToPropertyKey => {
            let v = f.pop();
            let r = match v.view() {
                View::Num(_) => v,
                _ => match vm.to_property_key(&v)? {
                    PropKey::Sym(s) => Value::Sym(s),
                    other => other.to_value(),
                },
            };
            f.push(r);
        }
        Op::ToPropertyKeyOf => {
            let v = f.pop();
            let base_nullish = f.peek().is_nullish();
            if base_nullish {
                return vm.type_error("Cannot read properties of null or undefined");
            }
            let r = match v.view() {
                View::Num(_) => v,
                _ => match vm.to_property_key(&v)? {
                    PropKey::Sym(s) => Value::Sym(s),
                    other => other.to_value(),
                },
            };
            f.push(r);
        }
        Op::ToStr => {
            if !matches!(f.peek().view(), View::Str(_) | View::Num(_) | View::Bool(_) | View::Null | View::Undefined) {
                let v = f.pop();
                let s = vm.to_string(&v)?;
                f.push(Value::Str(s));
            }
        }
        Op::Concat(n) => {
            let at = f.stack.len() - *n as usize;
            let r = crate::string::JsStr::concat_values(&f.stack[at..]);
            f.stack.truncate(at);
            match r {
                Some(s) => f.push(Value::Str(s)),
                None => return vm.range_error("Invalid string length"),
            }
        }
        Op::Jump(t) => f.pc = *t as usize,
        Op::JumpIfFalse(t) => {
            if !f.pop().to_boolean() {
                f.pc = *t as usize;
            }
        }
        Op::JumpIfTrue(t) => {
            if f.pop().to_boolean() {
                f.pc = *t as usize;
            }
        }
        Op::JumpIfFalseKeep(t) => {
            if !f.peek().to_boolean() {
                f.pc = *t as usize;
            } else {
                f.pop();
            }
        }
        Op::JumpIfTrueKeep(t) => {
            if f.peek().to_boolean() {
                f.pc = *t as usize;
            } else {
                f.pop();
            }
        }
        Op::JumpIfNotNullishKeep(t) => {
            if !f.peek().is_nullish() {
                f.pc = *t as usize;
            } else {
                f.pop();
            }
        }
        Op::JumpIfNotUndefinedKeep(t) => {
            if !f.peek().is_undefined() {
                f.pc = *t as usize;
            } else {
                f.pop();
            }
        }
        Op::OptJump(t) => {
            if f.peek().is_nullish() {
                f.pop();
                f.push(Value::Undefined);
                f.pc = *t as usize;
            }
        }
        Op::OptJumpCall(t) => {
            let n = f.stack.len();
            if f.stack[n - 2].is_nullish() {
                f.pop();
                f.pop();
                f.push(Value::Undefined);
                f.pc = *t as usize;
            }
        }
        Op::DirectEval(n, flags) | Op::TailDirectEval(n, flags) => {
            let tail = matches!(op, Op::TailDirectEval(..));
            let args = pop_args(f, *n as usize);
            let this = f.pop();
            let func = f.pop();
            if let Some(flow) = direct_eval_call(vm, f, func, this, args, *flags, tail)? {
                return Ok(flow);
            }
        }
        Op::DirectEvalSpread(flags) => {
            let arr = f.pop();
            let this = f.pop();
            let func = f.pop();
            let args = spread_array(vm, &arr)?;
            direct_eval_call(vm, f, func, this, args, *flags, false)?;
        }
        Op::Call(n) => {
            let n = *n as usize;
            let base = f.stack.len() - n;
            let this = f.stack[base - 1].clone();
            let func = f.stack[base - 2].clone();
            if !func.is_callable() {
                f.stack.truncate(base - 2);
                return vm.type_error(&format!("{} is not a function", describe(&func)));
            }
            let r = vm.call(&func, &this, &f.stack[base..]);
            f.stack.truncate(base - 2);
            f.push(r?);
        }
        Op::TailCall(n) => {
            let args = pop_args(f, *n as usize);
            let this = f.pop();
            let func = f.pop();
            if !func.is_callable() {
                return vm.type_error(&format!("{} is not a function", describe(&func)));
            }
            return Ok(Flow::TailCall(Box::new((func, this, args))));
        }
        Op::CallSpread => {
            let arr = f.pop();
            let this = f.pop();
            let func = f.pop();
            let args = spread_array(vm, &arr)?;
            if !func.is_callable() {
                return vm.type_error(&format!("{} is not a function", describe(&func)));
            }
            let r = vm.call(&func, &this, &args)?;
            f.push(r);
        }
        Op::New(n) => {
            let base = f.stack.len() - *n as usize;
            let ctor = f.stack[base - 1].clone();
            if !matches!((&ctor).view(), View::Obj(o) if o.is_constructor()) {
                f.stack.truncate(base - 1);
                return vm.type_error(&format!("{} is not a constructor", describe(&ctor)));
            }
            let r = vm.construct(&ctor, &f.stack[base..], None);
            f.stack.truncate(base - 1);
            f.push(r?);
        }
        Op::NewSpread => {
            let arr = f.pop();
            let ctor = f.pop();
            let args = spread_array(vm, &arr)?;
            if !matches!((&ctor).view(), View::Obj(o) if o.is_constructor()) {
                return vm.type_error(&format!("{} is not a constructor", describe(&ctor)));
            }
            let r = vm.construct(&ctor, &args, None)?;
            f.push(r);
        }
        Op::SuperCall(n) => {
            let args = pop_args(f, *n as usize);
            let r = super_construct(vm, f, args)?;
            f.push(r);
        }
        Op::SuperCallSpread => {
            let arr = f.pop();
            let args = spread_array(vm, &arr)?;
            let r = super_construct(vm, f, args)?;
            f.push(r);
        }
        Op::Return => return Ok(Flow::Return(f.pop())),
        Op::StashRet => f.retval = f.pop(),
        Op::UnstashRet => {
            let v = std::mem::replace(&mut f.retval, Value::Undefined);
            f.push(v);
        }
        Op::Throw => return Err(f.pop()),
        Op::ThrowSuperReference => return vm.reference_error("Unsupported reference to 'super'"),
        Op::RegExp(p, fl) => {
            let r = crate::builtins::regexp_literal(vm, name_of(f, *p), name_of(f, *fl))?;
            f.push(r);
        }
        Op::NewObject => {
            let o = vm.new_object();
            f.push(Value::Obj(o));
        }
        Op::NewArray => {
            let a = vm.new_array(Vec::new());
            f.push(Value::Obj(a));
        }
        Op::ArrayPush | Op::ArrayPushPriv => {
            let v = f.pop();
            if let View::Obj(a) = f.peek().clone().view() {
                vm.array_append(&a, v);
            }
        }
        Op::ArrayHole => {
            if let View::Obj(a) = f.peek().clone().view() {
                vm.array_append_hole(&a);
            }
        }
        Op::ArraySpread => {
            let src = f.pop();
            let items = vm.iterate_to_vec(&src)?;
            if let View::Obj(a) = f.peek().clone().view() {
                for v in items {
                    vm.array_append(&a, v);
                }
            }
        }
        Op::InitProp(i) => {
            let v = f.pop();
            if let View::Obj(o) = f.peek().clone().view() {
                vm.define_value_prop(&o, &key_of(f, *i), v)?;
            }
        }
        Op::InitElem => {
            let v = f.pop();
            let k = f.pop();
            let key = vm.to_property_key(&k)?;
            if let View::Obj(o) = f.peek().clone().view() {
                vm.define_value_prop(&o, &key, v)?;
            }
        }
        Op::InitGetter(i) | Op::InitSetter(i) => {
            let getter = matches!(op, Op::InitGetter(_));
            let func = f.pop();
            if let (View::Obj(o), View::Obj(fo)) = (f.peek().clone().view(), func.view()) {
                vm.define_getter_setter(&o, &key_of(f, *i), *fo, getter)?;
            }
        }
        Op::InitGetterElem | Op::InitSetterElem => {
            let getter = matches!(op, Op::InitGetterElem);
            let func = f.pop();
            let k = f.pop();
            let key = vm.to_property_key(&k)?;
            if let (View::Obj(o), View::Obj(fo)) = (f.peek().clone().view(), func.view()) {
                vm.set_function_name(&fo, &key, if getter { "get" } else { "set" });
                vm.define_getter_setter(&o, &key, *fo, getter)?;
            }
        }
        Op::InitProto => {
            let v = f.pop();
            if let View::Obj(o) = f.peek().clone().view() {
                match v.view() {
                    View::Obj(p) => {
                        o.borrow_mut().proto = Some(*p);
                    }
                    View::Null => {
                        o.borrow_mut().proto = None;
                    }
                    _ => {}
                }
                crate::watch::on_proto(&o);
            }
        }
        Op::ObjectSpread => {
            let src = f.pop();
            if let View::Obj(o) = f.peek().clone().view() {
                vm.copy_data_properties(&o, &src, &[])?;
            }
        }
        Op::CopyRest(n) => {
            let mut keys = Vec::new();
            for v in pop_args(f, *n as usize) {
                keys.push(vm.to_property_key(&v)?);
            }
            let src = f.pop();
            let dst = vm.new_object();
            vm.copy_data_properties(&dst, &src, &keys)?;
            f.push(Value::Obj(dst));
        }
        Op::Closure(i) => {
            let c = code.funcs[*i as usize].clone();
            let func = vm.make_function(c, f.env.clone());
            f.push(Value::Obj(func));
        }
        Op::SetHome(d) => {
            let n = f.stack.len();
            if let (View::Obj(func), View::Obj(home)) = (f.stack[n - 1].clone().view(), (f.stack[n - 1 - *d as usize].clone()).view())
            {
                vm.set_closure_home(&func, &home);
            }
        }
        Op::SetFunctionName(_) => {}
        Op::SetFunctionNameElem => {
            let n = f.stack.len();
            if let View::Obj(func) = f.stack[n - 1].clone().view() {
                let key = vm.to_property_key(&f.stack[n - 2].clone())?;
                vm.set_function_name(&func, &key, "");
            }
        }
        Op::TemplateObject(i) => {
            let t = vm.template_object(code, *i);
            f.push(Value::Obj(t));
        }
        Op::GetArg(i) => {
            let v = f.args.get(*i as usize).cloned().unwrap_or(Value::Undefined);
            f.push(v);
        }
        Op::GetRestArgs(i) => {
            let rest: Vec<Value> = f.args.iter().skip(*i as usize).cloned().collect();
            let a = vm.new_array(rest);
            f.push(Value::Obj(a));
        }
        Op::CreateArguments => {
            let a = vm.create_arguments(&f.args.clone(), f.func.clone(), strict || !code.simple_params);
            if let (false, Some(env)) = (code.param_slots.is_empty(), f.fn_env.as_ref()) {
                let count = f.args.len().min(code.param_slots.len());
                let slots = code.param_slots[..count].iter().map(|s| (*s != u32::MAX).then_some(*s)).collect();
                a.borrow_mut().set_class(Class::MappedArguments(Box::new(crate::object::MappedArgs { env: env.clone(), slots })));
            }
            if let (Some(s), Some(env)) = (code.args_slot, f.fn_env.as_ref()) {
                env.set(s as usize, Value::Obj(a));
            }
        }
        Op::TryStart(t) => {
            let sp = f.stack.len() - crate::bytecode::loop_value_below(&code.ops, f.pc - 1);
            let h = crate::interp::TryHandler { target: *t, sp, env: f.env.clone() };
            f.handlers.push(h);
        }
        Op::TryEnd => {
            f.handlers.pop();
        }
        Op::Gosub(t) => {
            let ret = f.pc as f64;
            f.push(Value::Num(ret));
            f.pc = *t as usize;
        }
        Op::Ret => {
            if let View::Num(n) = f.pop().view() {
                f.pc = n as usize;
            }
        }
        Op::GetIterator => {
            let v = f.pop();
            new_iter_pair(vm, f, &v)?;
        }
        Op::GetAsyncIterator => {
            let v = f.pop();
            let rec = crate::asyncfn::get_async_iterator(vm, &v)?;
            f.push(rec.iter);
            f.push(rec.next);
        }
        Op::ForOfNext(t) => {
            let n = f.stack.len();
            let fast = if f.stack[n - 2].is_num() {
                let arr = f.stack[n - 1].clone();
                Some(crate::builtins::array::index_step(vm, &mut f.stack[n - 2], &arr))
            } else {
                crate::builtins::array::step_fast(vm, &f.stack[n - 2], &f.stack[n - 1])
            };
            let stepped = match fast {
                Some(r) => r?,
                None => {
                    let iter = f.stack[n - 2].clone();
                    let next = f.stack[n - 1].clone();
                    let rec = crate::iter::IterRecord { iter, next };
                    vm.iterator_step(&rec)?
                }
            };
            match stepped {
                Some(v) => f.push(v),
                None => {
                    crate::builtins::array::recycle_iter(vm, &f.stack[n - 2]);
                    f.pop();
                    f.pop();
                    f.pc = *t as usize;
                }
            }
        }
        Op::IterClose => {
            let next = f.pop();
            let iter = f.pop();
            if iter.is_num() {
                crate::builtins::array::close_indexed(vm, &iter, &next, false)?;
            } else if !matches!(iter.view(), View::Undefined) {
                vm.iterator_close(&iter)?;
            }
        }
        Op::IterCloseSilent => {
            let exc = f.pop();
            let next = f.pop();
            let iter = f.pop();
            if iter.is_num() {
                crate::builtins::array::close_indexed(vm, &iter, &next, !exc.is_empty())?;
            } else if !matches!(iter.view(), View::Undefined) {
                if exc.is_empty() {
                    vm.iterator_close(&iter)?;
                } else {
                    vm.iterator_close_silent(&iter);
                }
            }
            f.push(exc);
        }
        Op::IterNextValue => iter_next(vm, f, 0)?,
        Op::IterNextValueAt(k) => iter_next(vm, f, *k as usize)?,
        Op::IterRest => iter_rest(vm, f, 0)?,
        Op::IterRestAt(k) => iter_rest(vm, f, *k as usize)?,
        Op::ForInStart => {
            let v = f.pop();
            let it = vm.for_in_start(&v)?;
            f.push(it);
        }
        Op::ForInNext(t) => {
            let it = f.peek().clone();
            match vm.for_in_next(&it)? {
                Some(k) => f.push(k),
                None => {
                    f.pop();
                    f.pc = *t as usize;
                }
            }
        }
        Op::Yield => return Ok(Flow::Yield(f.pop())),
        Op::GeneratorStart => return Ok(Flow::Start),
        Op::Await => return Ok(Flow::Await(f.pop())),
        Op::LoadThis => {
            let g = vm.global.clone();
            f.push(Value::Obj(g));
        }
        Op::CheckObjectCoercible => {
            if f.peek().is_nullish() {
                let what = if f.peek().is_null() { "null" } else { "undefined" };
                return vm.type_error(&format!("Cannot destructure '{what}' as it is {what}."));
            }
        }
        Op::ClassCreate(x) => class_create(vm, f, code, *x)?,
        Op::DefineMethod(i, flags) => {
            let func = f.pop();
            let key = key_of(f, *i);
            define_method(vm, f, key, func, *flags)?;
        }
        Op::DefineMethodElem(flags) => {
            let func = f.pop();
            let k = f.pop();
            let key = vm.to_property_key(&k)?;
            if let View::Obj(fo) = (&func).view() {
                let prefix = if flags & MF_GETTER != 0 {
                    "get"
                } else if flags & MF_SETTER != 0 {
                    "set"
                } else {
                    ""
                };
                vm.set_function_name(fo, &key, prefix);
            }
            define_method(vm, f, key, func, *flags)?;
        }
        Op::AddField(flags) => {
            let init = f.pop();
            let k = f.pop();
            let key = vm.to_property_key(&k)?;
            let n = f.stack.len();
            if let View::Obj(ctor) = (&f.stack[n - 2]).view() {
                let init = init.as_object().cloned();
                closure_fields_push(
                    ctor,
                    ClassField { key, init, private: flags & MF_PRIVATE != 0, kind: FieldKind::Field },
                );
            }
        }
        Op::DefinePrivateMethod(flags) => {
            let func = f.pop();
            let sym = f.pop();
            let (View::Sym(s), View::Obj(fo)) = (sym.view(), func.view()) else {
                return vm.type_error("invalid private method");
            };
            let n = f.stack.len();
            let ctor = f.stack[n - 2].as_object().cloned().expect("class constructor");
            let proto = f.stack[n - 1].as_object().cloned().expect("class prototype");
            let is_static = flags & MF_STATIC != 0;
            vm.set_closure_home(&fo, if is_static { &ctor } else { &proto });
            let kind = if flags & MF_GETTER != 0 {
                FieldKind::Getter
            } else if flags & MF_SETTER != 0 {
                FieldKind::Setter
            } else {
                FieldKind::Method
            };
            let field = ClassField { key: PropKey::Sym(s.clone()), init: Some(*fo), private: true, kind };
            if is_static {
                vm.define_private_static(&ctor, &field)?;
            } else {
                closure_fields_push(&ctor, field);
            }
        }
        Op::DefineStaticField(flags) => {
            let init = f.pop();
            let k = f.pop();
            let key = vm.to_property_key(&k)?;
            let n = f.stack.len();
            let ctor = f.stack[n - 2].as_object().cloned().expect("class constructor");
            let this = Value::Obj(ctor.clone());
            let v = match (&init).view() {
                View::Obj(i) => vm.call_obj(i, &this, &[])?,
                _ => Value::Undefined,
            };
            if flags & MF_PRIVATE != 0 {
                vm.private_add(&ctor, &key, Prop::data(v, WRITABLE))?;
            } else {
                vm.define_value_prop(&ctor, &key, v)?;
            }
        }
        Op::RunStaticBlock => {
            let func = f.pop();
            let n = f.stack.len();
            let this = f.stack[n - 2].clone();
            vm.call(&func, &this, &[])?;
        }
        Op::YieldDelegate => return crate::delegate::yield_delegate(vm, f),
        Op::ForAwaitNext => crate::delegate::for_await_next(vm, f)?,
        Op::ForAwaitResult(t) => crate::delegate::for_await_result(vm, f, *t)?,
        Op::AddDisposable(is_async) => {
            let value = f.pop();
            let list = f.pop();
            crate::dispose::add_disposable(vm, &list, value, *is_async)?;
        }
        Op::Dispose(is_async, with_error) => {
            let list = f.pop();
            let exc = if *with_error { f.stack[f.stack.len() - 2].clone() } else { Value::Undefined };
            let has_error = *with_error && !exc.is_empty();
            let key = if *is_async { "DisposeAsync" } else { "DisposeSync" };
            let helper = vm.intr.protos.get(key).cloned().map(Value::Obj).unwrap_or(Value::Undefined);
            let r = vm.call(&helper, &Value::Undefined, &[list, Value::Bool(has_error), exc])?;
            f.push(r);
        }
        Op::GetImport(idx) => {
            let host = f.pop();
            let v = crate::module::read_import(vm, &host, *idx as usize)?;
            f.push(v);
        }
        Op::ImportMeta => {
            let meta = crate::module::import_meta(vm, &f.code.origin);
            f.push(meta);
        }
        Op::DynamicImport | Op::DynamicImportDefer | Op::DynamicImportSource => {
            let phase = match op {
                Op::DynamicImportDefer => crate::module::Phase::Defer,
                Op::DynamicImportSource => crate::module::Phase::Source,
                _ => crate::module::Phase::Evaluation,
            };
            let options = f.pop();
            let spec = f.pop();
            let origin = f.code.origin.clone();
            let p = crate::module::dynamic_import(vm, spec, options, origin, phase);
            f.push(p);
        }
        Op::Debugger | Op::Nop | Op::CheckThisInit => {}
    }
    Ok(Flow::Next)
}

fn iter_next(vm: &mut Vm, f: &mut Frame, above: usize) -> JsResult<()> {
    let n = f.stack.len() - above;
    let iter = f.stack[n - 2].clone();
    let next = f.stack[n - 1].clone();
    if matches!(iter.view(), View::Undefined) {
        f.push(Value::Undefined);
        return Ok(());
    }
    let rec = crate::iter::IterRecord { iter, next };
    f.stack[n - 2] = Value::Undefined;
    match vm.iterator_step(&rec)? {
        Some(v) => {
            f.stack[n - 2] = rec.iter;
            f.push(v);
        }
        None => f.push(Value::Undefined),
    }
    Ok(())
}

fn iter_rest(vm: &mut Vm, f: &mut Frame, above: usize) -> JsResult<()> {
    let n = f.stack.len() - above;
    let iter = f.stack[n - 2].clone();
    let next = f.stack[n - 1].clone();
    let mut items = Vec::new();
    if !matches!(iter.view(), View::Undefined) {
        let rec = crate::iter::IterRecord { iter, next };
        f.stack[n - 2] = Value::Undefined;
        while let Some(v) = vm.iterator_step(&rec)? {
            items.push(v);
        }
    }
    let a = vm.new_array(items);
    f.push(Value::Obj(a));
    Ok(())
}

fn arith(vm: &mut Vm, f: &mut Frame, op: Arith) -> JsResult<()> {
    let b = f.pop();
    let a = f.pop();
    let r = vm.op_arith(op, a, b)?;
    f.push(r);
    Ok(())
}

fn delete_value(vm: &mut Vm, base: &Value, key: &PropKey, strict: bool) -> JsResult<bool> {
    let o = vm.to_object(base)?;
    let ok = vm.delete(&o, key)?;
    if !ok && strict {
        return vm.type_error("Cannot delete property");
    }
    Ok(ok)
}

fn direct_eval_call(
    vm: &mut Vm,
    f: &mut Frame,
    func: Value,
    this: Value,
    args: Vec<Value>,
    flags: u32,
    tail: bool,
) -> JsResult<Option<Flow>> {
    if !func.is_callable() {
        return vm.type_error(&format!("{} is not a function", describe(&func)));
    }
    let r = if crate::direct_eval::is_direct_eval(vm, &func) {
        match args.first() {
            Some(v) if v.is_str() => vm.eval_code(&v.as_str().unwrap().clone(), f.env.clone(), flags)?,
            Some(other) => other.clone(),
            None => Value::Undefined,
        }
    } else if tail {
        return Ok(Some(Flow::TailCall(Box::new((func, this, args)))));
    } else {
        vm.call(&func, &this, &args)?
    };
    f.push(r);
    Ok(None)
}

fn super_base(vm: &mut Vm, home: &Value) -> JsResult<Option<Obj>> {
    match home.view() {
        View::Obj(h) => vm.get_prototype_of(h),
        _ => vm.syntax_error("'super' keyword unexpected here"),
    }
}

fn super_get(vm: &mut Vm, base: &Value, key: &PropKey, this: &Value) -> JsResult<Value> {
    match base.view() {
        View::Obj(b) => vm.get_with_receiver(b, key, this),
        _ => vm.type_error("Cannot read properties of null (super)"),
    }
}

fn super_set(vm: &mut Vm, base: &Value, key: &PropKey, v: Value, this: &Value, strict: bool) -> JsResult<()> {
    let View::Obj(b) = base.view() else {
        return vm.type_error("Cannot set property on null prototype");
    };
    let b = b.clone();
    let ok = vm.set(&b, key, v, this)?;
    if !ok && strict {
        return vm.type_error("Cannot assign to read only property");
    }
    Ok(())
}

fn private_key(vm: &mut Vm, sym: &Value) -> JsResult<PropKey> {
    match sym.view() {
        View::Sym(s) => Ok(PropKey::Sym(s.clone())),
        _ => vm.type_error("invalid private name"),
    }
}

fn private_get(vm: &mut Vm, o: &Value, sym: &Value) -> JsResult<Value> {
    let key = private_key(vm, sym)?;
    let View::Obj(obj) = o.view() else {
        return vm.type_error("Cannot read private member from a non-object");
    };
    match obj.get_own(&key).map(|p| p.into_slot()) {
        Some(crate::property::Slot::Data(v)) => Ok(v),
        Some(crate::property::Slot::Accessor(a)) => match &a.get {
            Some(g) => vm.call_obj(g, o, &[]),
            None => vm.type_error("'#x' was defined without a getter"),
        },
        None => vm.type_error("Cannot read private member from an object whose class did not declare it"),
    }
}

fn private_set(vm: &mut Vm, o: &Value, sym: &Value, v: Value) -> JsResult<()> {
    let key = private_key(vm, sym)?;
    let View::Obj(obj) = o.view() else {
        return vm.type_error("Cannot write private member to a non-object");
    };
    let Some(p) = obj.get_own(&key) else {
        return vm.type_error("Cannot write private member to an object whose class did not declare it");
    };
    match p.slot() {
        crate::property::SlotRef::Data(_) => {
            if !p.writable() {
                return vm.type_error("Private method is not writable");
            }
            obj.borrow_mut().props.insert(key, Prop::data(v, WRITABLE));
            Ok(())
        }
        crate::property::SlotRef::Accessor(a) if a.set.is_some() => {
            let s = a.set.clone().unwrap();
            vm.call_obj(&s, o, &[v])?;
            Ok(())
        }
        _ => vm.type_error("'#x' was defined without a setter"),
    }
}

fn super_construct(vm: &mut Vm, f: &mut Frame, args: Vec<Value>) -> JsResult<Value> {
    let nt = f.pop();
    let func = f.pop();
    let View::Obj(fo) = (&func).view() else {
        return vm.syntax_error("'super' keyword unexpected here");
    };
    let parent = vm.get_prototype_of(fo)?;
    let Some(parent) = parent.filter(|p| p.is_constructor()) else {
        return vm.type_error("Super constructor is not a constructor");
    };
    let nt = nt.as_object().cloned();
    vm.construct(&Value::Obj(parent), &args, nt.as_ref())
}

fn class_create(vm: &mut Vm, f: &mut Frame, code: &crate::bytecode::FuncCode, x: u32) -> JsResult<()> {
    let idx = (x / 2) as usize;
    let has_heritage = x % 2 == 1;
    let heritage = if has_heritage { Some(f.pop()) } else { None };
    let (proto_parent, ctor_parent) = match heritage {
        None => (Some(vm.intr.object_proto.clone()), vm.intr.function_proto.clone()),
        Some(binding) if binding.is_null() => (None, vm.intr.function_proto.clone()),
        Some(hv) if hv.as_object().is_some_and(|h| h.is_constructor()) => {
            let h = hv.as_object().unwrap();
            let pp = vm.get_str(h, "prototype")?;
            let pp = match pp.view() {
                View::Obj(o) => Some(o.clone()),
                View::Null => None,
                _ => return vm.type_error("Class extends value does not have valid prototype property"),
            };
            (pp, h.clone())
        }
        Some(other) => {
            return vm.type_error(&format!("Class extends value {} is not a constructor or null", describe(&other)));
        }
    };
    let proto = Obj::new(proto_parent, Class::Ordinary);
    let ctor = vm.make_function(code.funcs[idx].clone(), f.env.clone());
    ctor.borrow_mut().proto = Some(ctor_parent);
    vm.set_closure_home(&ctor, &proto);
    ctor.set_raw("prototype", Value::Obj(proto.clone()), 0);
    proto.set_raw("constructor", Value::Obj(ctor.clone()), HIDDEN);
    f.push(Value::Obj(ctor));
    f.push(Value::Obj(proto));
    Ok(())
}

fn define_method(vm: &mut Vm, f: &mut Frame, key: PropKey, func: Value, flags: u8) -> JsResult<()> {
    let n = f.stack.len();
    let ctor = f.stack[n - 2].as_object().cloned().expect("class constructor");
    let proto = f.stack[n - 1].as_object().cloned().expect("class prototype");
    let target = if flags & MF_STATIC != 0 { ctor } else { proto };
    let View::Obj(fo) = func.view() else {
        return vm.type_error("invalid method");
    };
    vm.set_closure_home(&fo, &target);
    if flags & MF_GETTER != 0 {
        vm.define_accessor_half(&target, &key, *fo, true, 0)
    } else if flags & MF_SETTER != 0 {
        vm.define_accessor_half(&target, &key, *fo, false, 0)
    } else if vm.define_own_property(&target, &key, &Desc::data(Value::Obj(*fo), WRITABLE | CONFIGURABLE))? {
        Ok(())
    } else {
        vm.type_error("Cannot define class method")
    }
}
