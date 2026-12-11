use overture_engine::bytecode::{FuncCode, Op};
use std::collections::BTreeMap;
use overture_fast::fxmap::HashSet;

const ALWAYS: &[&str] = &[
    "__proto__", "add", "apply", "arguments", "bind", "buffer", "byteLength", "byteOffset", "call", "callee", "caller", "cause", "close", "constructor",
    "delete", "description", "done", "dotAll", "entries", "errors", "exec", "flags", "forEach", "get", "global", "groups", "has", "hasIndices", "ignoreCase",
    "index", "indices", "input", "join", "keys", "lastIndex", "length", "message", "multiline", "name", "next", "prototype", "push", "raw", "resolve",
    "return", "set", "size", "source", "stack", "sticky", "then", "throw", "toISOString", "toJSON", "toLocaleString", "toString", "unicode", "unicodeSets",
    "value", "valueOf", "values",
];

const GLOBALS: &[&str] = &[
    "Array", "ArrayBuffer", "Atomics", "BigInt", "BigInt64Array", "BigUint64Array", "Boolean", "DataView", "Date", "Error", "FinalizationRegistry",
    "Float16Array", "Float32Array", "Float64Array", "Function", "Int16Array", "Int32Array", "Int8Array", "Intl", "Iterator", "JSON", "Map", "Math", "Number",
    "Object", "Promise", "Proxy", "Reflect", "RegExp", "Set", "SharedArrayBuffer", "String", "Symbol", "Temporal", "TypedArray", "Uint16Array", "Uint32Array",
    "Uint8Array", "Uint8ClampedArray", "WeakMap", "WeakRef", "WeakSet", "WebAssembly", "SIMD",
];

const GLOBAL_OBJECTS: &[&str] = &["globalThis", "global", "self", "window"];

const REFLECTIVE: &[&str] = &["getOwnPropertyNames", "ownKeys", "getOwnPropertyDescriptors", "getOwnPropertySymbols"];

const EVAL_NAMES: &[&str] = &["eval", "runInThisContext", "runInNewContext", "runInContext", "compileFunction", "ShadowRealm", "GeneratorFunction", "AsyncFunction"];

const SELFHOST: &str = include_str!("../../engine/src/builtins/selfhost/array.js");

#[derive(Default)]
pub struct Facts {
    pub names: HashSet<String>,
    pub eval: bool,
    pub dynamic: bool,
    pub families: HashSet<String>,
    pub regexp: bool,
    builtin_protos: HashSet<String>,
}

fn walk(code: &FuncCode, f: &mut Facts) {
    let strs: Vec<String> = code.strs.iter().map(|s| s.to_rust()).collect();
    for s in &strs {
        f.names.insert(s.clone());
    }
    for t in &code.templates {
        for s in t.cooked.iter().flatten().chain(t.raw.iter()) {
            f.names.insert(s.to_rust());
        }
    }
    let name_at = |i: u32| strs.get(i as usize).map(String::as_str).unwrap_or("");
    let ops = &code.ops;
    for (i, op) in ops.iter().enumerate() {
        match op {
            Op::DirectEval(..) | Op::TailDirectEval(..) | Op::DirectEvalSpread(..) => f.eval = true,
            Op::PushWith => f.dynamic = true,
            Op::RegExp(..) => f.regexp = true,
            Op::GetGlobal(n) | Op::GetName(n) | Op::GetNameRef(n) => {
                let n = name_at(*n);
                let next_prop = match ops.get(i + 1) {
                    Some(Op::GetProp(p)) => Some(name_at(*p)),
                    _ => None,
                };
                if n == "Function" && next_prop != Some("prototype") {
                    f.eval = true;
                }
                if GLOBAL_OBJECTS.contains(&n) && dynamic_elem(ops, i + 1) {
                    f.dynamic = true;
                }
                if GLOBALS.contains(&n) {
                    let after = if next_prop == Some("prototype") {
                        f.builtin_protos.insert(n.to_string());
                        i + 2
                    } else {
                        i + 1
                    };
                    if dynamic_elem(ops, after) {
                        f.families.insert(n.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    for c in &code.funcs {
        walk(c, f);
    }
}

fn dynamic_elem(ops: &[Op], from: usize) -> bool {
    for op in ops.iter().skip(from).take(4) {
        match op {
            Op::GetElem | Op::GetSuperElem => return true,
            Op::GetProp(_) | Op::SetProp(_) | Op::Call(_) | Op::Pop => return false,
            _ => {}
        }
    }
    false
}

fn tokens(src: &str, out: &mut HashSet<String>) {
    let mut cur = String::new();
    for c in src.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '$' || c == '.' {
            cur.push(c);
        } else if !cur.is_empty() {
            add_token(&cur, out);
            cur.clear();
        }
    }
    if !cur.is_empty() {
        add_token(&cur, out);
    }
}

fn add_token(t: &str, out: &mut HashSet<String>) {
    out.insert(t.to_string());
    for p in t.split('.') {
        if !p.is_empty() {
            out.insert(p.to_string());
        }
    }
}

pub fn analyze(code: &FuncCode) -> Facts {
    let mut f = Facts::default();
    walk(code, &mut f);
    for n in EVAL_NAMES {
        if f.names.contains(*n) {
            f.eval = true;
        }
    }
    if REFLECTIVE.iter().any(|r| f.names.contains(*r)) {
        let protos: Vec<String> = f.builtin_protos.iter().cloned().collect();
        f.families.extend(protos);
    }
    if f.names.contains("Reflect") && f.names.contains("get") {
        let protos: Vec<String> = f.builtin_protos.iter().cloned().collect();
        f.families.extend(protos);
    }
    let mut rt = HashSet::default();
    for s in overture_engine::builtins::prelude::sources() {
        tokens(s, &mut rt);
    }
    tokens(SELFHOST, &mut rt);
    f.names.extend(rt);
    f
}

pub struct Plan {
    pub kept: Vec<&'static str>,
    pub removed: String,
}

fn split(key: &str) -> (&str, &str) {
    key.split_once("__").unwrap_or(("", key))
}

pub fn plan(f: Option<&Facts>) -> Plan {
    let keys = overture_engine::strip::KEYS;
    let Some(f) = f else {
        return Plan { kept: keys.to_vec(), removed: String::new() };
    };
    let mangled: HashSet<String> = f.names.iter().map(|s| overture_engine::strip::mangle(s)).collect();
    let prefixes: HashSet<&str> = f.names.iter().filter_map(|s| s.split_once('.').map(|(a, _)| a)).collect();
    let mut kept = Vec::new();
    let mut removed: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for k in keys {
        let (fam, prop) = split(k);
        let keep = match fam {
            "op" => mangled.contains(prop) || prefixes.iter().any(|p| f.names.contains(&format!("{p}.")) && prop.starts_with(&format!("{}_", overture_engine::strip::mangle(p)))),
            "sn" => prefixes.contains(prop),
            "global" => f.names.contains(prop),
            _ => {
                let root = fam.split('_').next().unwrap_or(fam);
                f.names.contains(prop) || ALWAYS.contains(&prop) || f.families.contains(root) || (root == "TypedArray" && f.families.iter().any(|x| x.ends_with("Array") && x != "Array"))
            }
        };
        if keep {
            kept.push(*k);
        } else if !matches!(fam, "op" | "sn" | "global") {
            removed.entry(fam.replace('_', ".")).or_default().push(prop);
        }
    }
    let removed = removed.into_iter().map(|(fam, names)| format!("{fam}:{}", names.join(","))).collect::<Vec<_>>().join(";");
    Plan { kept, removed }
}

pub fn enabled(f: &Facts) -> bool {
    let o = overture_base::options();
    if !o.opt_adce_runtime {
        return false;
    }
    if f.dynamic {
        return false;
    }
    o.build_aot || !o.runtime_eval || !f.eval
}
