use super::{view_of, Slot, Vm};
use crate::builtins::arraybuffer::{byte_length, with_buffer};
use crate::native::arg;
use crate::object::Obj;
use crate::value::{JsResult, Value, View};
use libffi::middle::{Cif, Closure, Type};
use libffi::raw::ffi_call;
use std::ffi::{c_void, CStr, CString};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum T {
    Void,
    Bool,
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F32,
    F64,
    Ptr,
    CStr,
}

impl T {
    fn parse(v: &Value) -> Option<T> {
        if let Some(n) = v.as_num() {
            return Some(match n as i32 {
                0 | 1 => T::I8,
                2 => T::U8,
                3 => T::I16,
                4 => T::U16,
                5 => T::I32,
                6 => T::U32,
                7 | 15 => T::I64,
                8 | 16 => T::U64,
                9 => T::F64,
                10 => T::F32,
                11 => T::Bool,
                12 | 17 => T::Ptr,
                13 => T::Void,
                14 => T::CStr,
                _ => return None,
            });
        }
        let s = v.as_str()?.to_rust();
        Some(match s.as_str() {
            "void" => T::Void,
            "bool" => T::Bool,
            "char" | "i8" | "int8_t" => T::I8,
            "u8" | "uint8_t" => T::U8,
            "i16" | "int16_t" => T::I16,
            "u16" | "uint16_t" => T::U16,
            "i32" | "int32_t" | "int" => T::I32,
            "u32" | "uint32_t" => T::U32,
            "i64" | "int64_t" | "i64_fast" | "isize" => T::I64,
            "u64" | "uint64_t" | "u64_fast" | "usize" => T::U64,
            "f32" | "float" => T::F32,
            "f64" | "double" => T::F64,
            "ptr" | "pointer" | "buffer" | "function" => T::Ptr,
            "cstring" => T::CStr,
            _ => return None,
        })
    }

    fn ffi(self) -> Type {
        match self {
            T::Void => Type::void(),
            T::Bool | T::U8 => Type::u8(),
            T::I8 => Type::i8(),
            T::I16 => Type::i16(),
            T::U16 => Type::u16(),
            T::I32 => Type::i32(),
            T::U32 => Type::u32(),
            T::I64 => Type::i64(),
            T::U64 => Type::u64(),
            T::F32 => Type::f32(),
            T::F64 => Type::f64(),
            T::Ptr | T::CStr => Type::pointer(),
        }
    }
}

enum Lib {
    Dynamic(libloading::Library),
    Builtin(&'static [(&'static str, usize)]),
}

fn libraries() -> &'static Mutex<Vec<Lib>> {
    static L: OnceLock<Mutex<Vec<Lib>>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(Vec::new()))
}

fn builtins() -> &'static Mutex<Vec<(&'static str, &'static [(&'static str, usize)])>> {
    static B: OnceLock<Mutex<Vec<(&'static str, &'static [(&'static str, usize)])>>> = OnceLock::new();
    B.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn register_builtin_library(name: &'static str, symbols: &'static [(&'static str, usize)]) {
    let mut g = builtins().lock().unwrap();
    if !g.iter().any(|(n, _)| *n == name) {
        g.push((name, symbols));
    }
}

fn parse_types(vm: &mut Vm, list: &Value) -> JsResult<Vec<T>> {
    let View::Obj(o) = list.view() else { return Ok(Vec::new()) };
    let n = vm.get_str(o, "length")?;
    let n = vm.to_number(&n)? as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let v = vm.get_str(o, &i.to_string())?;
        match T::parse(&v) {
            Some(t) => out.push(t),
            None => return vm.type_error(&format!("unsupported FFI type at position {i}")),
        }
    }
    Ok(out)
}

fn address_of(v: &Value) -> Option<usize> {
    match v.view() {
        View::Num(n) => Some(*n as usize),
        View::Null | View::Undefined => Some(0),
        View::Obj(o) => {
            if let Some(view) = view_of(o) {
                with_buffer(&view.buffer, |b| b.bytes.as_ptr() as usize + view.offset)
            } else if byte_length(o).is_some() {
                with_buffer(o, |b| b.bytes.as_ptr() as usize)
            } else {
                None
            }
        }
        _ => None,
    }
}

unsafe fn read_typed(t: T, p: *const u8) -> Value {
    match t {
        T::Void => Value::Undefined,
        T::Bool => Value::Bool(*p != 0),
        T::I8 => Value::Num(*(p as *const i8) as f64),
        T::U8 => Value::Num(*p as f64),
        T::I16 => Value::Num((p as *const i16).read_unaligned() as f64),
        T::U16 => Value::Num((p as *const u16).read_unaligned() as f64),
        T::I32 => Value::Num((p as *const i32).read_unaligned() as f64),
        T::U32 => Value::Num((p as *const u32).read_unaligned() as f64),
        T::I64 => Value::Num((p as *const i64).read_unaligned() as f64),
        T::U64 => Value::Num((p as *const u64).read_unaligned() as f64),
        T::F32 => Value::Num((p as *const f32).read_unaligned() as f64),
        T::F64 => Value::Num((p as *const f64).read_unaligned()),
        T::Ptr => {
            let a = (p as *const usize).read_unaligned();
            if a == 0 { Value::Null } else { Value::Num(a as f64) }
        }
        T::CStr => {
            let a = (p as *const usize).read_unaligned();
            if a == 0 { Value::Null } else { Value::str(&CStr::from_ptr(a as *const _).to_string_lossy()) }
        }
    }
}

fn from_ret(t: T, r: u64) -> Value {
    unsafe { read_typed(t, &r as *const u64 as *const u8) }
}

fn num_arg(vm: &mut Vm, v: &Value) -> JsResult<f64> {
    if let Some(n) = v.as_num() {
        return Ok(n);
    }
    vm.to_number(v)
}

fn store(vm: &mut Vm, t: T, v: &Value, slot: &mut u64, keep: &mut Vec<CString>) -> JsResult<()> {
    *slot = 0;
    match t {
        T::Void => {}
        T::Bool => *slot = matches!(v.view(), View::Bool(true)) as u64 | (v.as_num().map(|n| (n != 0.0) as u64).unwrap_or(0)),
        T::I8 => *slot = (num_arg(vm, v)? as i64 as i8) as u8 as u64,
        T::U8 => *slot = num_arg(vm, v)? as i64 as u8 as u64,
        T::I16 => *slot = (num_arg(vm, v)? as i64 as i16) as u16 as u64,
        T::U16 => *slot = num_arg(vm, v)? as i64 as u16 as u64,
        T::I32 => *slot = (num_arg(vm, v)? as i64 as i32) as u32 as u64,
        T::U32 => *slot = num_arg(vm, v)? as i64 as u32 as u64,
        T::I64 => *slot = num_arg(vm, v)? as i64 as u64,
        T::U64 => *slot = num_arg(vm, v)? as u64,
        T::F32 => *slot = (num_arg(vm, v)? as f32).to_bits() as u64,
        T::F64 => *slot = num_arg(vm, v)?.to_bits(),
        T::Ptr | T::CStr => {
            if let View::Str(s) = v.view() {
                let c = CString::new(s.to_rust().replace('\0', "")).unwrap_or_default();
                *slot = c.as_ptr() as usize as u64;
                keep.push(c);
            } else {
                match address_of(v) {
                    Some(a) => *slot = a as u64,
                    None => return vm.type_error("expected a pointer, typed array, ArrayBuffer or null"),
                }
            }
        }
    }
    Ok(())
}

fn is_int(t: T) -> bool {
    !matches!(t, T::Void | T::F32 | T::F64)
}

fn arg_bits(vm: &mut Vm, t: T, v: &Value, keep: &mut Vec<CString>) -> JsResult<u64> {
    if let Some(n) = v.as_num() {
        match t {
            T::Ptr | T::U64 | T::CStr => return Ok(n as u64),
            T::Bool => return Ok((n != 0.0) as u64),
            _ => return Ok(n as i64 as u64),
        }
    }
    let mut s = 0u64;
    store(vm, t, v, &mut s, keep)?;
    Ok(s)
}

fn fast_path(vm: &mut Vm, addr: usize, params: &[T], ret: T) -> Option<Obj> {
    let n = params.len();
    if n > 4 {
        return None;
    }
    let ptys: Vec<T> = params.to_vec();
    if ptys.iter().all(|t| is_int(*t)) {
        macro_rules! mk {
            ($rt:ty, $conv:expr) => {{
                let fp: unsafe extern "C" fn(u64, u64, u64, u64) -> $rt = unsafe { std::mem::transmute(addr) };
                Some(vm.native_fn("ffi", n as u32, move |vm, _, args, _| {
                    let mut a = [0u64; 4];
                    let mut keep: Vec<CString> = Vec::new();
                    for i in 0..n {
                        let v = args.get(i).cloned().unwrap_or(Value::Undefined);
                        a[i] = arg_bits(vm, ptys[i], &v, &mut keep)?;
                    }
                    let r = unsafe { fp(a[0], a[1], a[2], a[3]) };
                    drop(keep);
                    #[allow(clippy::redundant_closure_call)]
                    Ok(($conv)(r))
                }))
            }};
        }
        return match ret {
            T::F64 => mk!(f64, |r: f64| Value::Num(r)),
            T::F32 => mk!(f32, |r: f32| Value::Num(r as f64)),
            T::Void => mk!(u64, |_r: u64| Value::Undefined),
            _ => mk!(u64, |r: u64| from_ret(ret, r)),
        };
    }
    if ptys.iter().all(|t| *t == T::F64) && matches!(ret, T::F64) {
        let fp: unsafe extern "C" fn(f64, f64, f64, f64) -> f64 = unsafe { std::mem::transmute(addr) };
        return Some(vm.native_fn("ffi", n as u32, move |vm, _, args, _| {
            let mut a = [0f64; 4];
            for i in 0..n {
                a[i] = match args.get(i).and_then(|v| v.as_num()) {
                    Some(x) => x,
                    None => num_arg(vm, &args.get(i).cloned().unwrap_or(Value::Undefined))?,
                };
            }
            Ok(Value::Num(unsafe { fp(a[0], a[1], a[2], a[3]) }))
        }));
    }
    None
}

fn bind(vm: &mut Vm, _this: &Value, args: &[Value], _nt: Option<&Obj>) -> JsResult<Value> {
    let addr = match arg(args, 0).as_num() {
        Some(n) if n != 0.0 => n as usize,
        _ => return vm.type_error("invalid function pointer"),
    };
    let params = parse_types(vm, &arg(args, 1))?;
    let ret = match arg(args, 2) {
        v if matches!(v.view(), View::Undefined) => T::Void,
        v => match T::parse(&v) {
            Some(t) => t,
            None => return vm.type_error("unsupported FFI return type"),
        },
    };
    let n = params.len();
    if let Some(f) = fast_path(vm, addr, &params, ret) {
        return Ok(Value::Obj(f));
    }
    let cif = Cif::new(params.iter().map(|t| t.ffi()), ret.ffi());
    let f = vm.native_fn("ffi", n as u32, move |vm, _, args, _| {
        let mut slots = [0u64; 16];
        let mut heap: Vec<u64>;
        let slots: &mut [u64] = if n <= 16 {
            &mut slots[..n]
        } else {
            heap = vec![0u64; n];
            &mut heap
        };
        let mut keep: Vec<CString> = Vec::new();
        for i in 0..n {
            let v = args.get(i).cloned().unwrap_or(Value::Undefined);
            store(vm, params[i], &v, &mut slots[i], &mut keep)?;
        }
        let mut ptrs: [*mut c_void; 16] = [std::ptr::null_mut(); 16];
        let mut heap_ptrs: Vec<*mut c_void>;
        let ptrs: &mut [*mut c_void] = if n <= 16 {
            &mut ptrs[..n]
        } else {
            heap_ptrs = vec![std::ptr::null_mut(); n];
            &mut heap_ptrs
        };
        for i in 0..n {
            ptrs[i] = &mut slots[i] as *mut u64 as *mut c_void;
        }
        let mut r: u64 = 0;
        unsafe {
            ffi_call(cif.as_raw_ptr(), Some(std::mem::transmute::<usize, unsafe extern "C" fn()>(addr)), &mut r as *mut u64 as *mut c_void, ptrs.as_mut_ptr());
        }
        Ok(from_ret(ret, r))
    });
    Ok(Value::Obj(f))
}

struct Upcall {
    vm: *mut Vm,
    slot: u32,
    params: Vec<T>,
    ret: T,
}

unsafe extern "C" fn trampoline(_cif: &libffi::low::ffi_cif, result: &mut u64, args: *const *const c_void, up: &Upcall) {
    *result = 0;
    let vm = &mut *up.vm;
    let f = match vm.host.slots.get(&up.slot) {
        Some(Slot::Callback { f, .. }) => f.clone(),
        _ => return,
    };
    let mut js = Vec::with_capacity(up.params.len());
    for (i, t) in up.params.iter().enumerate() {
        js.push(read_typed(*t, *args.add(i) as *const u8));
    }
    match vm.call(&f, &Value::Undefined, &js) {
        Ok(v) => {
            let mut keep = Vec::new();
            let mut slot = 0u64;
            if up.ret != T::Void && store(vm, up.ret, &v, &mut slot, &mut keep).is_ok() {
                *result = slot;
                std::mem::forget(keep);
            }
        }
        Err(e) => {
            let msg = vm.to_string(&e).map(|s| s.to_rust()).unwrap_or_else(|_| "exception".to_string());
            eprintln!("uncaught exception in FFI callback: {msg}");
        }
    }
}

fn callback(vm: &mut Vm, _this: &Value, args: &[Value], _nt: Option<&Obj>) -> JsResult<Value> {
    let f = arg(args, 0);
    let params = parse_types(vm, &arg(args, 1))?;
    let ret = match arg(args, 2) {
        v if matches!(v.view(), View::Undefined) => T::Void,
        v => match T::parse(&v) {
            Some(t) => t,
            None => return vm.type_error("unsupported FFI return type"),
        },
    };
    let (slot, _tx) = vm.host_channel(f, false);
    let cif = Cif::new(params.iter().map(|t| t.ffi()), ret.ffi());
    let up: &'static Upcall = Box::leak(Box::new(Upcall { vm: vm as *mut Vm, slot, params, ret }));
    let closure: &'static Closure<'static> = Box::leak(Box::new(Closure::new(cif, trampoline, up)));
    let a = *closure.code_ptr() as usize;
    let out = vm.new_object();
    out.set_raw("ptr", Value::Num(a as f64), crate::property::HIDDEN);
    out.set_raw("id", Value::Num(slot as f64), crate::property::HIDDEN);
    Ok(Value::Obj(out))
}

pub fn install(vm: &mut Vm, host: &Obj) {
    let ffi = vm.new_object();
    vm.def_fn(&ffi, "dlopen", 1, |vm, _, args, _| {
        let lib = match arg(args, 0).view() {
            View::Str(s) => {
                let path = s.to_rust();
                let builtin = builtins().lock().unwrap().iter().find(|(n, _)| *n == path).map(|(_, t)| *t);
                match builtin {
                    Some(t) => Ok(Lib::Builtin(t)),
                    None => unsafe { libloading::Library::new(path) }.map(Lib::Dynamic),
                }
            }
            _ => {
                #[cfg(unix)]
                {
                    Ok::<Lib, libloading::Error>(Lib::Dynamic(libloading::os::unix::Library::this().into()))
                }
                #[cfg(windows)]
                {
                    libloading::os::windows::Library::this().map(|l| Lib::Dynamic(l.into()))
                }
            }
        };
        match lib {
            Ok(l) => {
                let mut g = libraries().lock().unwrap();
                g.push(l);
                Ok(Value::Num((g.len() - 1) as f64))
            }
            Err(e) => vm.type_error(&format!("Failed to open library: {e}")),
        }
    });
    vm.def_fn(&ffi, "sym", 2, |vm, _, args, _| {
        let id = arg(args, 0).as_num().unwrap_or(-1.0) as usize;
        let name = vm.to_string(&arg(args, 1))?.to_rust();
        let g = libraries().lock().unwrap();
        let Some(lib) = g.get(id) else { return vm.type_error("invalid library handle") };
        let found = match lib {
            Lib::Dynamic(l) => unsafe { l.get::<*const c_void>(name.as_bytes()) }.ok().map(|s| (*s) as usize),
            Lib::Builtin(t) => t.iter().find(|(n, _)| *n == name).map(|(_, a)| *a),
        };
        match found {
            Some(a) => Ok(Value::Num(a as f64)),
            None => vm.type_error(&format!("Symbol \"{name}\" not found")),
        }
    });
    vm.def_fn(&ffi, "bind", 3, bind);
    vm.def_fn(&ffi, "callback", 3, callback);
    vm.def_fn(&ffi, "release", 1, |vm, _, args, _| {
        if let Some(n) = arg(args, 0).as_num() {
            vm.host_close(n as u32);
        }
        Ok(Value::Undefined)
    });
    vm.def_fn(&ffi, "address", 1, |_, _, args, _| match address_of(&arg(args, 0)) {
        Some(a) => Ok(Value::Num(a as f64)),
        None => Ok(Value::Null),
    });
    vm.def_fn(&ffi, "read", 3, |vm, _, args, _| {
        let Some(t) = T::parse(&arg(args, 0)) else { return vm.type_error("unsupported FFI type") };
        let a = address_of(&arg(args, 1)).unwrap_or(0) + arg(args, 2).as_num().unwrap_or(0.0) as usize;
        if a == 0 {
            return vm.type_error("null pointer dereference");
        }
        Ok(unsafe { read_typed(t, a as *const u8) })
    });
    vm.def_fn(&ffi, "write", 4, |vm, _, args, _| {
        let Some(t) = T::parse(&arg(args, 0)) else { return vm.type_error("unsupported FFI type") };
        let a = address_of(&arg(args, 1)).unwrap_or(0) + arg(args, 2).as_num().unwrap_or(0.0) as usize;
        if a == 0 {
            return vm.type_error("null pointer dereference");
        }
        let mut slot = 0u64;
        let mut keep = Vec::new();
        store(vm, t, &arg(args, 3), &mut slot, &mut keep)?;
        let size = match t {
            T::Void => 0,
            T::Bool | T::I8 | T::U8 => 1,
            T::I16 | T::U16 => 2,
            T::I32 | T::U32 | T::F32 => 4,
            _ => 8,
        };
        unsafe { std::ptr::copy_nonoverlapping(&slot as *const u64 as *const u8, a as *mut u8, size) };
        Ok(Value::Undefined)
    });
    vm.def_fn(&ffi, "copyOut", 3, |vm, _, args, _| {
        let a = address_of(&arg(args, 0)).unwrap_or(0) + arg(args, 1).as_num().unwrap_or(0.0) as usize;
        let len = arg(args, 2).as_num().unwrap_or(0.0) as usize;
        if a == 0 {
            return vm.type_error("null pointer dereference");
        }
        let bytes = unsafe { std::slice::from_raw_parts(a as *const u8, len) }.to_vec();
        vm.u8_value(&bytes)
    });
    vm.def_fn(&ffi, "copyIn", 3, |vm, _, args, _| {
        let a = address_of(&arg(args, 0)).unwrap_or(0) + arg(args, 1).as_num().unwrap_or(0.0) as usize;
        let data = vm.value_data(&arg(args, 2))?;
        let bytes = data.bytes().map_err(|e| vm.fault_value(e))?;
        if a == 0 {
            return vm.type_error("null pointer dereference");
        }
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), a as *mut u8, bytes.len()) };
        Ok(Value::Undefined)
    });
    vm.def_fn(&ffi, "cstring", 2, |vm, _, args, _| {
        let a = address_of(&arg(args, 0)).unwrap_or(0) + arg(args, 1).as_num().unwrap_or(0.0) as usize;
        if a == 0 {
            return vm.type_error("null pointer dereference");
        }
        Ok(Value::str(&unsafe { CStr::from_ptr(a as *const _) }.to_string_lossy()))
    });
    vm.def_fn(&ffi, "alloc", 1, |_, _, args, _| {
        let n = arg(args, 0).as_num().unwrap_or(0.0) as usize;
        let layout = std::alloc::Layout::from_size_align(n.max(1), 16).unwrap();
        Ok(Value::Num(unsafe { std::alloc::alloc_zeroed(layout) } as usize as f64))
    });
    vm.def_fn(&ffi, "free", 2, |_, _, args, _| {
        let a = arg(args, 0).as_num().unwrap_or(0.0) as usize;
        let n = arg(args, 1).as_num().unwrap_or(0.0) as usize;
        if a != 0 {
            unsafe { std::alloc::dealloc(a as *mut u8, std::alloc::Layout::from_size_align(n.max(1), 16).unwrap()) };
        }
        Ok(Value::Undefined)
    });
    host.set_raw("ffi", Value::Obj(ffi), crate::property::HIDDEN);
}
