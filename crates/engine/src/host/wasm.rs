use super::{Slot, Vm};
use crate::bigint::as_int_n;
use crate::builtins::arraybuffer::{detach_foreign, wrap_foreign};
use crate::builtins::bigint::to_bigint;
use crate::convert::to_int32_f64;
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value, View};
use crate::vm::ErrorKind;
use num_bigint::BigInt;
use num_traits::ToPrimitive;
use overture_wasm as w;
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::rc::Rc;

const COMPILE: usize = 0;
const LINK: usize = 1;
const RUNTIME: usize = 2;

struct MemEntry {
    mem: Rc<w::Memory>,
    buf: Option<(u32, usize, usize)>,
}

#[derive(Default)]
struct Registry {
    modules: Vec<w::Module>,
    memories: Vec<MemEntry>,
    tables: Vec<Rc<w::Table>>,
    globals: Vec<Rc<w::Global>>,
    funcs: Vec<w::FuncRef>,
    mem_ids: FxHashMap<usize, u32>,
    table_ids: FxHashMap<usize, u32>,
    global_ids: FxHashMap<usize, u32>,
    func_ids: FxHashMap<usize, u32>,
    watched: Vec<u32>,
    errors: [Option<u32>; 3],
    pending: Option<u32>,
}

thread_local! {
    static REG: RefCell<Registry> = RefCell::new(Registry::default());
}

fn with<R>(f: impl FnOnce(&mut Registry) -> R) -> R {
    REG.with(|r| f(&mut r.borrow_mut()))
}

fn register_memory(m: Rc<w::Memory>) -> u32 {
    with(|r| {
        let key = Rc::as_ptr(&m) as usize;
        if let Some(id) = r.mem_ids.get(&key) {
            return *id;
        }
        let id = r.memories.len() as u32;
        r.memories.push(MemEntry { mem: m, buf: None });
        r.mem_ids.insert(key, id);
        id
    })
}

fn register_table(t: Rc<w::Table>) -> u32 {
    with(|r| {
        let key = Rc::as_ptr(&t) as usize;
        if let Some(id) = r.table_ids.get(&key) {
            return *id;
        }
        let id = r.tables.len() as u32;
        r.tables.push(t);
        r.table_ids.insert(key, id);
        id
    })
}

fn register_global(g: Rc<w::Global>) -> u32 {
    with(|r| {
        let key = Rc::as_ptr(&g) as usize;
        if let Some(id) = r.global_ids.get(&key) {
            return *id;
        }
        let id = r.globals.len() as u32;
        r.globals.push(g);
        r.global_ids.insert(key, id);
        id
    })
}

fn register_func(f: w::FuncRef) -> u32 {
    with(|r| {
        if let Some(id) = r.func_ids.get(&f.id()) {
            return *id;
        }
        let id = r.funcs.len() as u32;
        r.func_ids.insert(f.id(), id);
        r.funcs.push(f);
        id
    })
}

fn slot_value(vm: &Vm, id: u32) -> Option<Value> {
    match vm.host.slots.get(&id) {
        Some(Slot::Callback { f, .. }) => Some(f.clone()),
        _ => None,
    }
}

fn make_err(vm: &mut Vm, which: usize, msg: &str) -> Value {
    let ctor = with(|r| r.errors[which]).and_then(|id| slot_value(vm, id));
    match ctor {
        Some(c) => match vm.construct(&c, &[Value::str(msg)], None) {
            Ok(v) | Err(v) => v,
        },
        None => vm.make_error(ErrorKind::Error, msg),
    }
}

fn stash_pending(vm: &mut Vm, e: Value) {
    let (id, _) = vm.host_channel(e, false);
    if let Some(old) = with(|r| r.pending.replace(id)) {
        vm.host_close(old);
    }
}

fn take_pending(vm: &mut Vm) -> Option<Value> {
    let id = with(|r| r.pending.take())?;
    let v = slot_value(vm, id);
    vm.host_close(id);
    v
}

fn trap_value(vm: &mut Vm, t: w::Trap) -> Value {
    match t {
        w::Trap::Host(m) => match take_pending(vm) {
            Some(v) => v,
            None => make_err(vm, RUNTIME, &m),
        },
        w::Trap::StackOverflow => vm.make_error(ErrorKind::Range, "Maximum call stack size exceeded"),
        w::Trap::MemoryOutOfBounds => make_err(vm, RUNTIME, "memory access out of bounds"),
        t => make_err(vm, RUNTIME, &t.to_string()),
    }
}

fn sync_memories(vm: &mut Vm) {
    let stale: Vec<(u32, u32)> = with(|r| {
        r.watched
            .iter()
            .filter_map(|id| {
                let e = &r.memories[*id as usize];
                let (slot, ptr, len) = e.buf?;
                let (p, l) = e.mem.data_ptr_len();
                (ptr != p as usize || len != l).then_some((*id, slot))
            })
            .collect()
    });
    for (id, slot) in stale {
        drop_buffer(vm, id, slot);
    }
}

fn drop_buffer(vm: &mut Vm, id: u32, slot: u32) {
    if let Some(v) = slot_value(vm, slot) {
        if let Some(o) = v.as_object() {
            detach_foreign(o);
        }
    }
    vm.host_close(slot);
    with(|r| {
        r.memories[id as usize].buf = None;
        r.watched.retain(|x| *x != id);
    });
}

fn num_of(vm: &mut Vm, v: &Value) -> JsResult<f64> {
    match v.as_num() {
        Some(n) => Ok(n),
        None => vm.to_number(v),
    }
}

fn to_wasm(vm: &mut Vm, ty: w::ValType, v: &Value) -> JsResult<w::Val> {
    Ok(match ty {
        w::ValType::I32 => w::Val::I32(to_int32_f64(num_of(vm, v)?)),
        w::ValType::I64 => {
            let b = to_bigint(vm, v)?;
            w::Val::I64(as_int_n(64, &b).to_i64().unwrap_or(0))
        }
        w::ValType::F32 => w::Val::F32(num_of(vm, v)? as f32),
        w::ValType::F64 => w::Val::F64(num_of(vm, v)?),
    })
}

fn to_js(v: &w::Val) -> Value {
    match *v {
        w::Val::I32(x) => Value::Num(x as f64),
        w::Val::I64(x) => Value::BigInt(crate::bigint::BigRef::new(BigInt::from(x))),
        w::Val::F32(x) => Value::Num(x as f64),
        w::Val::F64(x) => Value::Num(x),
    }
}

fn results_to_js(vm: &mut Vm, vals: &[w::Val]) -> Value {
    match vals.len() {
        0 => Value::Undefined,
        1 => to_js(&vals[0]),
        _ => Value::Obj(vm.new_array(vals.iter().map(to_js).collect())),
    }
}

fn list(vm: &mut Vm, v: &Value) -> JsResult<Vec<Value>> {
    let View::Obj(o) = v.view() else { return Ok(Vec::new()) };
    let n = vm.get_str(o, "length")?;
    let n = vm.to_number(&n)? as usize;
    let mut out = crate::gc::root::Rooted::new(Vec::with_capacity(n));
    for i in 0..n {
        out.push(vm.get_str(o, &i.to_string())?);
    }
    Ok(out.into_inner())
}

fn id_arg(vm: &mut Vm, args: &[Value], i: usize) -> JsResult<u32> {
    Ok(num_of(vm, &arg(args, i))? as u32)
}

fn val_type(name: &str) -> Option<w::ValType> {
    Some(match name {
        "i32" => w::ValType::I32,
        "i64" => w::ValType::I64,
        "f32" => w::ValType::F32,
        "f64" => w::ValType::F64,
        _ => return None,
    })
}

fn val_name(t: w::ValType) -> &'static str {
    match t {
        w::ValType::I32 => "i32",
        w::ValType::I64 => "i64",
        w::ValType::F32 => "f32",
        w::ValType::F64 => "f64",
    }
}

fn kind_name(t: &w::ExternType) -> &'static str {
    match t {
        w::ExternType::Func(_) => "function",
        w::ExternType::Table { .. } => "table",
        w::ExternType::Memory { .. } => "memory",
        w::ExternType::Global { .. } => "global",
    }
}

fn call_export(vm: &mut Vm, fr: &w::FuncRef, args: &[Value]) -> JsResult<Value> {
    let ty = fr.ty();
    let mut vals = Vec::with_capacity(ty.params.len());
    for (i, t) in ty.params.iter().enumerate() {
        match args.get(i) {
            Some(v) => vals.push(to_wasm(vm, *t, v)?),
            None => vals.push(to_wasm(vm, *t, &Value::Undefined)?),
        }
    }
    let r = fr.call(&vals);
    sync_memories(vm);
    match r {
        Ok(out) => Ok(results_to_js(vm, &out)),
        Err(t) => Err(trap_value(vm, t)),
    }
}

fn host_fn(vm: &mut Vm, f: Value, ty: &w::FuncType) -> w::HostFn {
    let (slot, _tx) = vm.host_channel(f, false);
    let vm_ptr = vm as *mut Vm;
    let results = ty.results.clone();
    Rc::new(move |args: &[w::Val]| -> Result<Vec<w::Val>, String> {
        let vm = unsafe { &mut *vm_ptr };
        sync_memories(vm);
        let Some(f) = slot_value(vm, slot) else { return Err("host function released".to_string()) };
        let js: Vec<Value> = args.iter().map(to_js).collect();
        let ret = match vm.call(&f, &Value::Undefined, &js) {
            Ok(v) => v,
            Err(e) => {
                stash_pending(vm, e);
                return Err("exception".to_string());
            }
        };
        let converted = match results.len() {
            0 => Ok(Vec::new()),
            1 => to_wasm(vm, results[0], &ret).map(|v| vec![v]),
            n => (|| {
                let items = list(vm, &ret)?;
                if items.len() != n {
                    return vm.type_error("multi-return length mismatch");
                }
                let mut out = Vec::with_capacity(n);
                for (t, v) in results.iter().zip(&items) {
                    out.push(to_wasm(vm, *t, v)?);
                }
                Ok(out)
            })(),
        };
        converted.map_err(|e| {
            stash_pending(vm, e);
            "exception".to_string()
        })
    })
}

fn describe_import(i: usize, module: &str, name: &str) -> String {
    format!("Import #{i} \"{module}\" \"{name}\"")
}

fn instantiate(vm: &mut Vm, args: &[Value]) -> JsResult<Value> {
    let id = id_arg(vm, args, 0)? as usize;
    let kinds = list(vm, &arg(args, 1))?;
    let vals = list(vm, &arg(args, 2))?;
    let module = with(|r| r.modules.get(id).cloned());
    let Some(module) = module else { return vm.type_error("invalid module handle") };
    let descs = module.imports().to_vec();
    let mut imports = Vec::with_capacity(descs.len());
    for (i, d) in descs.iter().enumerate() {
        let kind = kinds.get(i).and_then(|k| k.as_num()).unwrap_or(-1.0) as i32;
        let val = vals.get(i).cloned().unwrap_or(Value::Undefined);
        let handle = val.as_num().unwrap_or(0.0) as u32;
        let what = describe_import(i, &d.module, &d.name);
        let iv = match (&d.ty, kind) {
            (w::ExternType::Func(ft), 0) => w::ImportValue::Func(ft.clone(), host_fn(vm, val, ft)),
            (w::ExternType::Func(_), 1) => match with(|r| r.funcs.get(handle as usize).cloned()) {
                Some(f) => w::ImportValue::Func2(f),
                None => return Err(make_err(vm, LINK, &format!("{what}: invalid function"))),
            },
            (w::ExternType::Memory { .. }, 2) => match with(|r| r.memories.get(handle as usize).map(|e| e.mem.clone())) {
                Some(m) => w::ImportValue::Memory(m),
                None => return Err(make_err(vm, LINK, &format!("{what}: invalid memory"))),
            },
            (w::ExternType::Table { .. }, 3) => match with(|r| r.tables.get(handle as usize).cloned()) {
                Some(t) => w::ImportValue::Table(t),
                None => return Err(make_err(vm, LINK, &format!("{what}: invalid table"))),
            },
            (w::ExternType::Global { .. }, 4) => match with(|r| r.globals.get(handle as usize).cloned()) {
                Some(g) => w::ImportValue::Global(g),
                None => return Err(make_err(vm, LINK, &format!("{what}: invalid global"))),
            },
            _ => return Err(make_err(vm, LINK, &format!("{what}: {} import mismatch", kind_name(&d.ty)))),
        };
        imports.push(iv);
    }
    let inst = match w::Instance::new_pinned(&module, imports) {
        Ok(i) => i,
        Err(w::InstantiateError::Link(m)) => return Err(make_err(vm, LINK, &m)),
        Err(w::InstantiateError::Trap(t)) => {
            sync_memories(vm);
            return Err(trap_value(vm, t));
        }
    };
    sync_memories(vm);
    let mut out = Vec::new();
    for (name, ext) in inst.exports() {
        let (kind, handle) = match ext {
            w::Extern::Func(f) => (0.0, register_func(f)),
            w::Extern::Table(t) => (1.0, register_table(t)),
            w::Extern::Memory(m) => (2.0, register_memory(m)),
            w::Extern::Global(g) => (3.0, register_global(g)),
        };
        out.push(Value::Obj(vm.new_array(vec![Value::str(&name), Value::Num(kind), Value::Num(handle as f64)])));
    }
    Ok(Value::Obj(vm.new_array(out)))
}

fn bytes_arg(vm: &mut Vm, v: &Value) -> JsResult<Vec<u8>> {
    let d = vm.value_data(v)?;
    d.bytes().map_err(|e| vm.fault_value(e))
}

fn mem_buffer(vm: &mut Vm, id: u32, force: bool) -> JsResult<Value> {
    let Some(mem) = with(|r| r.memories.get(id as usize).map(|e| e.mem.clone())) else {
        return vm.type_error("invalid memory handle");
    };
    let (ptr, len) = mem.data_ptr_len();
    let cached = with(|r| r.memories[id as usize].buf);
    if let Some((slot, p, l)) = cached {
        if !force && p == ptr as usize && l == len {
            if let Some(v) = slot_value(vm, slot) {
                return Ok(v);
            }
        }
        drop_buffer(vm, id, slot);
    }
    let buf = wrap_foreign(vm, ptr, len);
    let (slot, _tx) = vm.host_channel(Value::Obj(buf.clone()), false);
    with(|r| {
        r.memories[id as usize].buf = Some((slot, ptr as usize, len));
        r.watched.push(id);
    });
    Ok(Value::Obj(buf))
}

pub fn install(vm: &mut Vm, host: &Obj) {
    let o = vm.new_object();
    vm.def_fn(&o, "init", 3, |vm, _, args, _| {
        for i in 0..3 {
            let (slot, _tx) = vm.host_channel(arg(args, i), false);
            if let Some(old) = with(|r| r.errors[i].replace(slot)) {
                vm.host_close(old);
            }
        }
        Ok(Value::Undefined)
    });
    vm.def_fn(&o, "validate", 1, |vm, _, args, _| {
        let b = bytes_arg(vm, &arg(args, 0))?;
        Ok(Value::Bool(w::Module::validate(&b)))
    });
    vm.def_fn(&o, "compile", 1, |vm, _, args, _| {
        let b = bytes_arg(vm, &arg(args, 0))?;
        match w::Module::new(&b) {
            Ok(m) => Ok(Value::Num(with(|r| {
                r.modules.push(m);
                r.modules.len() - 1
            }) as f64)),
            Err(e) => Err(make_err(vm, COMPILE, &format!("WebAssembly.Module(): {e}"))),
        }
    });
    vm.def_fn(&o, "imports", 1, |vm, _, args, _| {
        let id = id_arg(vm, args, 0)? as usize;
        let Some(m) = with(|r| r.modules.get(id).cloned()) else { return vm.type_error("invalid module handle") };
        let mut out = Vec::new();
        for d in m.imports() {
            let mut row = vec![Value::str(&d.module), Value::str(&d.name), Value::str(kind_name(&d.ty))];
            if let w::ExternType::Global { ty, mutable } = &d.ty {
                row.push(Value::str(val_name(*ty)));
                row.push(Value::Bool(*mutable));
            }
            out.push(Value::Obj(vm.new_array(row)));
        }
        Ok(Value::Obj(vm.new_array(out)))
    });
    vm.def_fn(&o, "exports", 1, |vm, _, args, _| {
        let id = id_arg(vm, args, 0)? as usize;
        let Some(m) = with(|r| r.modules.get(id).cloned()) else { return vm.type_error("invalid module handle") };
        let mut out = Vec::new();
        for d in m.exports() {
            out.push(Value::Obj(vm.new_array(vec![Value::str(&d.name), Value::str(kind_name(&d.ty))])));
        }
        Ok(Value::Obj(vm.new_array(out)))
    });
    vm.def_fn(&o, "customSections", 2, |vm, _, args, _| {
        let id = id_arg(vm, args, 0)? as usize;
        let name = vm.to_string(&arg(args, 1))?.to_rust();
        let Some(m) = with(|r| r.modules.get(id).cloned()) else { return vm.type_error("invalid module handle") };
        let mut out = Vec::new();
        for s in m.custom_sections(&name) {
            out.push(vm.u8_value(s)?);
        }
        Ok(Value::Obj(vm.new_array(out)))
    });
    vm.def_fn(&o, "instantiate", 3, |vm, _, args, _| instantiate(vm, args));
    vm.def_fn(&o, "func", 1, |vm, _, args, _| {
        let id = id_arg(vm, args, 0)? as usize;
        let Some(fr) = with(|r| r.funcs.get(id).cloned()) else { return vm.type_error("invalid function handle") };
        let name = fr.index().to_string();
        let len = fr.ty().params.len() as u32;
        let f = vm.native_fn(&name, len, move |vm, _, args, _| call_export(vm, &fr, args));
        Ok(Value::Obj(f))
    });
    vm.def_fn(&o, "memNew", 2, |vm, _, args, _| {
        let initial = num_of(vm, &arg(args, 0))? as u32;
        let max = match arg(args, 1).view() {
            View::Undefined => None,
            _ => Some(num_of(vm, &arg(args, 1))? as u32),
        };
        match w::Memory::try_new_pinned(initial, max) {
            Some(m) => Ok(Value::Num(register_memory(m) as f64)),
            None => vm.range_error("WebAssembly.Memory(): could not allocate memory"),
        }
    });
    vm.def_fn(&o, "memPages", 1, |vm, _, args, _| {
        let id = id_arg(vm, args, 0)? as usize;
        match with(|r| r.memories.get(id).map(|e| e.mem.clone())) {
            Some(m) => Ok(Value::Num(m.size_pages() as f64)),
            None => vm.type_error("invalid memory handle"),
        }
    });
    vm.def_fn(&o, "memGrow", 2, |vm, _, args, _| {
        let id = id_arg(vm, args, 0)?;
        let delta = num_of(vm, &arg(args, 1))? as u32;
        let Some(m) = with(|r| r.memories.get(id as usize).map(|e| e.mem.clone())) else { return vm.type_error("invalid memory handle") };
        let r = m.grow(delta);
        sync_memories(vm);
        if delta == 0 {
            if let Some((slot, _, _)) = with(|r| r.memories[id as usize].buf) {
                drop_buffer(vm, id, slot);
            }
        }
        Ok(Value::Num(r.map(|p| p as f64).unwrap_or(-1.0)))
    });
    vm.def_fn(&o, "memBuffer", 1, |vm, _, args, _| {
        let id = id_arg(vm, args, 0)?;
        mem_buffer(vm, id, false)
    });
    vm.def_fn(&o, "tableNew", 2, |vm, _, args, _| {
        let initial = num_of(vm, &arg(args, 0))? as u32;
        let max = match arg(args, 1).view() {
            View::Undefined => None,
            _ => Some(num_of(vm, &arg(args, 1))? as u32),
        };
        if initial > 10_000_000 {
            return vm.range_error("WebAssembly.Table(): could not allocate table");
        }
        Ok(Value::Num(register_table(w::Table::new(initial, max)) as f64))
    });
    vm.def_fn(&o, "tableLen", 1, |vm, _, args, _| {
        let id = id_arg(vm, args, 0)? as usize;
        match with(|r| r.tables.get(id).cloned()) {
            Some(t) => Ok(Value::Num(t.size() as f64)),
            None => vm.type_error("invalid table handle"),
        }
    });
    vm.def_fn(&o, "tableGet", 2, |vm, _, args, _| {
        let id = id_arg(vm, args, 0)? as usize;
        let idx = id_arg(vm, args, 1)?;
        let Some(t) = with(|r| r.tables.get(id).cloned()) else { return vm.type_error("invalid table handle") };
        match t.get(idx) {
            Some(Some(f)) => Ok(Value::Num(register_func(f) as f64)),
            Some(None) => Ok(Value::Num(-1.0)),
            None => vm.range_error("WebAssembly.Table.get(): invalid address"),
        }
    });
    vm.def_fn(&o, "tableSet", 3, |vm, _, args, _| {
        let id = id_arg(vm, args, 0)? as usize;
        let idx = id_arg(vm, args, 1)?;
        let f = num_of(vm, &arg(args, 2))?;
        let Some(t) = with(|r| r.tables.get(id).cloned()) else { return vm.type_error("invalid table handle") };
        let v = if f < 0.0 { None } else { with(|r| r.funcs.get(f as usize).cloned()) };
        if !t.set(idx, v) {
            return vm.range_error("WebAssembly.Table.set(): invalid address");
        }
        Ok(Value::Undefined)
    });
    vm.def_fn(&o, "tableGrow", 3, |vm, _, args, _| {
        let id = id_arg(vm, args, 0)? as usize;
        let delta = id_arg(vm, args, 1)?;
        let f = num_of(vm, &arg(args, 2))?;
        let Some(t) = with(|r| r.tables.get(id).cloned()) else { return vm.type_error("invalid table handle") };
        let v = if f < 0.0 { None } else { with(|r| r.funcs.get(f as usize).cloned()) };
        Ok(Value::Num(t.grow(delta, v).map(|p| p as f64).unwrap_or(-1.0)))
    });
    vm.def_fn(&o, "globalNew", 3, |vm, _, args, _| {
        let name = vm.to_string(&arg(args, 0))?.to_rust();
        let Some(ty) = val_type(&name) else { return vm.type_error("WebAssembly.Global(): Descriptor property 'value' must be a WebAssembly type") };
        let mutable = arg(args, 1).to_boolean();
        let init = match arg(args, 2).view() {
            View::Undefined => w::Val::zero(ty),
            _ => to_wasm(vm, ty, &arg(args, 2))?,
        };
        Ok(Value::Num(register_global(w::Global::new(ty, mutable, init)) as f64))
    });
    vm.def_fn(&o, "globalGet", 1, |vm, _, args, _| {
        let id = id_arg(vm, args, 0)? as usize;
        match with(|r| r.globals.get(id).cloned()) {
            Some(g) => Ok(to_js(&g.get())),
            None => vm.type_error("invalid global handle"),
        }
    });
    vm.def_fn(&o, "globalSet", 2, |vm, _, args, _| {
        let id = id_arg(vm, args, 0)? as usize;
        let Some(g) = with(|r| r.globals.get(id).cloned()) else { return vm.type_error("invalid global handle") };
        if !g.mutable() {
            return vm.type_error("WebAssembly.Global.value: Can't set the value of an immutable global.");
        }
        let v = to_wasm(vm, g.ty(), &arg(args, 1))?;
        let _ = g.set(v);
        Ok(Value::Undefined)
    });
    vm.def_fn(&o, "globalInfo", 1, |vm, _, args, _| {
        let id = id_arg(vm, args, 0)? as usize;
        match with(|r| r.globals.get(id).cloned()) {
            Some(g) => Ok(Value::Obj(vm.new_array(vec![Value::str(val_name(g.ty())), Value::Bool(g.mutable())]))),
            None => vm.type_error("invalid global handle"),
        }
    });
    host.set_raw("wasm", Value::Obj(o), crate::property::HIDDEN);
}
