use crate::value::View;
use super::{function_name, is_class_constructor};
use crate::convert::number_to_jsstr;
use crate::object::{Class, Obj};
use crate::promise::{promise_state, State};
use crate::property::{PropKey, Slot};
use crate::value::Value;
use crate::vm::Vm;

const COMPACT: usize = 3;

thread_local! {
    static LIMITS: std::cell::Cell<(usize, usize, usize)> = const { std::cell::Cell::new((80, 2, 100)) };
}

fn break_length() -> usize {
    LIMITS.with(|l| l.get().0)
}

fn max_depth() -> usize {
    LIMITS.with(|l| l.get().1)
}

fn max_array() -> usize {
    LIMITS.with(|l| l.get().2)
}

pub fn inspect_with(vm: &mut Vm, v: &Value, depth: usize, break_len: usize, max_arr: usize) -> String {
    let prev = LIMITS.with(|l| l.replace((break_len, depth, max_arr)));
    let out = inspect(vm, v);
    LIMITS.with(|l| l.set(prev));
    out
}

struct Ctx {
    seen: crate::gc::root::Rooted<Vec<Obj>>,
    circular: crate::gc::root::Rooted<Vec<Obj>>,
    indentation: usize,
    current_depth: usize,
}

fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_alphabetic() || c == '_' || c == '$' => {}
        _ => return false,
    }
    chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
}

fn quote(s: &str) -> String {
    let quote = if !s.contains('\'') {
        '\''
    } else if !s.contains('"') {
        '"'
    } else if !s.contains('`') {
        '`'
    } else {
        '\''
    };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\u{b}' => out.push_str("\\v"),
            '\\' => out.push_str("\\\\"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 => out.push_str(&format!("\\x{:02X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn format_number(n: f64) -> String {
    if n == 0.0 && n.is_sign_negative() {
        "-0".to_string()
    } else {
        number_to_jsstr(n).to_rust()
    }
}

fn format_key(key: &PropKey) -> String {
    match key {
        PropKey::Sym(s) => format!("[{}]", symbol_text(s)),
        PropKey::Index(i) => i.to_string(),
        PropKey::Str(s) => {
            let name = s.to_rust();
            if is_identifier(&name) {
                name
            } else {
                quote(&name)
            }
        }
    }
}

fn symbol_text(s: &crate::symbol::Symbol) -> String {
    format!("Symbol({})", s.description().map(|d| d.to_rust()).unwrap_or_default())
}

fn primitive(v: &Value, top: bool) -> Option<String> {
    Some(match v.view() {
        View::Undefined | View::Empty => "undefined".into(),
        View::Null => "null".into(),
        View::Bool(b) => b.to_string(),
        View::Num(n) => format_number(n),
        View::BigInt(b) => format!("{b}n"),
        View::Str(s) => {
            if top {
                s.to_rust()
            } else {
                quote(&s.to_rust())
            }
        }
        View::Sym(s) => symbol_text(s),
        View::Obj(_) => return None,
    })
}

fn constructor_name(vm: &mut Vm, o: &Obj) -> Option<String> {
    let mut cur = Some(o.clone());
    while let Some(c) = cur {
        if let Some(p) = c.get_own(&PropKey::name("constructor")) {
            if let Some(f) = (match p.into_slot() { Slot::Data(v) => Some(v), _ => None }).as_ref().and_then(|v| v.as_object().cloned()) {
                let f = &f;
                let name = function_name(f);
                if !name.is_empty() {
                    return Some(name);
                }
            }
        }
        cur = vm.get_prototype_of(&c).ok().flatten();
    }
    None
}

fn error_text(vm: &mut Vm, o: &Obj) -> String {
    if let Ok(v) = vm.get_str(o, "stack") {
        if let Some(s) = v.as_str().map(|s| s.to_rust()).filter(|s| !s.is_empty()) {
            return s;
        }
    }
    let name = match vm.get_str(o, "name") {
        Ok(v) if v.is_str() => v.as_str().unwrap().to_rust(),
        _ => "Error".into(),
    };
    let msg = match vm.get_str(o, "message") {
        Ok(v) if v.is_str() => v.as_str().unwrap().to_rust(),
        _ => String::new(),
    };
    if msg.is_empty() {
        name
    } else {
        format!("{name}: {msg}")
    }
}

fn function_text(o: &Obj) -> String {
    let name = function_name(o);
    if is_class_constructor(o) {
        return if name.is_empty() { "[class (anonymous)]".into() } else { format!("[class {name}]") };
    }
    if name.is_empty() {
        "[Function (anonymous)]".into()
    } else {
        format!("[Function: {name}]")
    }
}

fn group_array_elements(ctx: &Ctx, output: Vec<String>, all_numbers: bool, has_more: bool) -> Vec<String> {
    let output_length = if has_more { output.len() - 1 } else { output.len() };
    let separator_space = 2;
    let lens: Vec<usize> = output.iter().take(output_length).map(|s| s.chars().count()).collect();
    let total_length: usize = lens.iter().map(|l| l + separator_space).sum();
    let max_length = lens.iter().copied().max().unwrap_or(0);
    let actual_max = max_length + separator_space;
    if !(actual_max * 3 + ctx.indentation < break_length()
        && (total_length as f64 / actual_max as f64 > 5.0 || max_length <= 6))
    {
        return output;
    }
    let average_bias = (actual_max as f64 - total_length as f64 / output.len() as f64).sqrt();
    let biased_max = (actual_max as f64 - 3.0 - average_bias).max(1.0);
    let columns = [
        ((2.5 * biased_max * output_length as f64).sqrt() / biased_max).round() as usize,
        (break_length() - ctx.indentation) / actual_max,
        COMPACT * 4,
        15,
    ]
    .into_iter()
    .min()
    .unwrap_or(1);
    if columns <= 1 {
        return output;
    }
    let mut max_line = Vec::new();
    for i in 0..columns {
        let mut line = 0;
        let mut j = i;
        while j < output_length {
            line = line.max(lens[j]);
            j += columns;
        }
        max_line.push(line + separator_space);
    }
    let mut grouped = Vec::new();
    let mut i = 0;
    while i < output_length {
        let max = (i + columns).min(output_length);
        let mut line = String::new();
        for j in i..max - 1 {
            let cell = format!("{}, ", output[j]);
            let pad = max_line[j - i].saturating_sub(cell.chars().count());
            if all_numbers {
                line.push_str(&" ".repeat(pad));
                line.push_str(&cell);
            } else {
                line.push_str(&cell);
                line.push_str(&" ".repeat(pad));
            }
        }
        let last = max - 1;
        if all_numbers {
            let pad = (max_line[last - i] - separator_space).saturating_sub(lens[last]);
            line.push_str(&" ".repeat(pad));
        }
        line.push_str(&output[last]);
        grouped.push(line);
        i += columns;
    }
    if has_more {
        grouped.push(output[output_length].clone());
    }
    grouped
}

fn reduce_to_single_string(
    ctx: &Ctx,
    output: Vec<String>,
    base: &str,
    open: &str,
    close: &str,
    level: usize,
    is_array: bool,
    all_numbers: bool,
    has_more: bool,
) -> String {
    let entries = output.len();
    let mut output = output;
    if is_array && entries > 6 {
        output = group_array_elements(ctx, output, all_numbers, has_more);
    }
    if ctx.current_depth - level < COMPACT && entries == output.len() {
        let start = output.len() + ctx.indentation + open.chars().count() + base.chars().count() + 10;
        let total: usize = output.iter().map(|s| s.chars().count()).sum::<usize>() + output.len();
        if total + start <= break_length() && !output.iter().any(|s| s.contains('\n')) {
            let joined = output.join(", ");
            let prefix = if base.is_empty() { String::new() } else { format!("{base} ") };
            return format!("{prefix}{open} {joined} {close}");
        }
    }
    let indentation = format!("\n{}", " ".repeat(ctx.indentation));
    let prefix = if base.is_empty() { String::new() } else { format!("{base} ") };
    format!("{prefix}{open}{indentation}  {}{indentation}{close}", output.join(&format!(",{indentation}  ")))
}

fn format_property(vm: &mut Vm, ctx: &mut Ctx, o: &Obj, key: &PropKey, level: usize, array_item: bool) -> String {
    let Some(p) = o.get_own(key) else {
        return String::new();
    };
    let value_text = match &p.into_slot() {
        Slot::Data(v) => {
            ctx.indentation += 2;
            let s = format_value(vm, ctx, &v, level + 1, false);
            ctx.indentation -= 2;
            s
        }
        Slot::Accessor(a) => match (&a.get, &a.set) {
            (Some(_), Some(_)) => "[Getter/Setter]".into(),
            (Some(_), None) => "[Getter]".into(),
            (None, Some(_)) => "[Setter]".into(),
            (None, None) => "undefined".into(),
        },
    };
    if array_item {
        return value_text;
    }
    format!("{}: {value_text}", format_key(key))
}

fn visible_keys(vm: &mut Vm, o: &Obj, skip_indices: bool) -> Vec<PropKey> {
    let keys = vm.own_keys(o).unwrap_or_default();
    keys.into_iter()
        .filter(|k| !(skip_indices && matches!(k, PropKey::Index(_))))
        .filter(|k| o.get_own(k).is_some_and(|p| p.enumerable()))
        .collect()
}

fn custom_inspect(vm: &mut Vm, o: &Obj, level: usize) -> Option<String> {
    let key = crate::string::JsStr::from("nodejs.util.inspect.custom");
    let sym = vm.symbol_registry.get(&key)?.clone();
    let f = vm.get(o, &PropKey::Sym(sym)).ok()?;
    if !f.is_callable() {
        return None;
    }
    let opts = vm.new_object();
    let depth = Value::Num((max_depth() as f64) - level as f64);
    let _ = vm.set(&opts, &PropKey::name("depth"), depth.clone(), &Value::Obj(opts.clone()));
    let r = vm.call(&f, &Value::Obj(o.clone()), &[depth, Value::Obj(opts), Value::Undefined]).ok()?;
    if let Some(s) = r.as_str() {
        return Some(s.to_rust());
    }
    let same = matches!(r.view(), View::Obj(x) if x.ptr_eq(o));
    if same {
        return None;
    }
    let mut ctx = Ctx { seen: crate::gc::root::Rooted::new(Vec::new()), circular: crate::gc::root::Rooted::new(Vec::new()), indentation: 0, current_depth: 0 };
    Some(format_value(vm, &mut ctx, &r, level, false))
}

fn format_object(vm: &mut Vm, ctx: &mut Ctx, o: &Obj, level: usize) -> String {
    if ctx.seen.iter().any(|s| s.ptr_eq(o)) {
        if !ctx.circular.iter().any(|c| c.ptr_eq(o)) {
            ctx.circular.push(o.clone());
        }
        let idx = ctx.circular.iter().position(|c| c.ptr_eq(o)).unwrap_or(0) + 1;
        return format!("[Circular *{idx}]");
    }
    if let Some(text) = custom_inspect(vm, o, level) {
        return text;
    }
    let ctor = constructor_name(vm, o);
    let is_callable = o.is_callable();
    let mut base = String::new();
    let mut open = "{";
    let mut close = "}";
    let mut is_array = false;
    let mut keys = visible_keys(vm, o, false);
    let mut prefix_name = match (&ctor, o.proto()) {
        (Some(n), _) if n == "Object" => String::new(),
        (Some(n), _) => n.clone(),
        (None, None) => "[Object: null prototype]".into(),
        (None, Some(_)) => String::new(),
    };
    let mut extra_entries: Vec<String> = Vec::new();
    enum Special {
        None,
        Array,
        Error,
        Typed(crate::builtins::arraybuffer::ViewData),
    }
    let mut special = Special::None;
    {
        let d = o.borrow();
        match &d.class {
            Class::Array => special = Special::Array,
            Class::TypedArray(v) => special = Special::Typed((**v).clone()),
            Class::Error(_) => special = Special::Error,
            Class::Boolean(b) => base = format!("[Boolean: {b}]"),
            Class::Number(n) => base = format!("[Number: {}]", format_number(*n)),
            Class::BigInt(b) => base = format!("[BigInt: {b}n]"),
            Class::String(s) => base = format!("[String: {}]", quote(&s.to_rust())),
            Class::Date(t) => base = super::date::inspect_text(*t),
            Class::Arguments | Class::MappedArguments(_) => {
                prefix_name = "[Arguments]".into();
                special = Special::Array;
            }
            _ => {}
        }
    }
    if let Some(state) = promise_state(o) {
        prefix_name = "Promise".into();
        match state {
            State::Pending => extra_entries.push("<pending>".into()),
            State::Fulfilled(v) => {
                ctx.indentation += 2;
                let s = format_value(vm, ctx, &v, level + 1, false);
                ctx.indentation -= 2;
                extra_entries.push(s);
            }
            State::Rejected(v) => {
                ctx.indentation += 2;
                let s = format_value(vm, ctx, &v, level + 1, false);
                ctx.indentation -= 2;
                extra_entries.push(format!("<rejected> {s}"));
            }
        }
    }
    let mut is_collection = false;
    if let Special::Typed(v) = &special {
        let kind = v.kind.name();
        let name = ctor.clone().unwrap_or_else(|| kind.to_string());
        is_collection = name == kind;
        prefix_name = format!("{name}({})", v.length_or_zero());
    }
    extra_entries.extend(buffer_entries(vm, ctx, o, level));
    if let Some((is_map, entries)) = super::collections::snapshot_entries(o) {
        is_collection = true;
        prefix_name = format!("{}({})", if is_map { "Map" } else { "Set" }, entries.len());
        if level <= max_depth() {
            ctx.indentation += 2;
            for (k, v) in entries {
                let kt = format_value(vm, ctx, &k, level + 1, false);
                extra_entries.push(if is_map {
                    let vt = format_value(vm, ctx, &v, level + 1, false);
                    format!("{kt} => {vt}")
                } else {
                    kt
                });
            }
            ctx.indentation -= 2;
        }
    }
    if is_callable {
        base = function_text(o);
        keys.retain(
            |k| !matches!(k, PropKey::Str(s) if matches!(s.to_rust().as_str(), "prototype" | "name" | "length")),
        );
        if keys.is_empty() {
            return base;
        }
    }
    if matches!(special, Special::Error) {
        base = error_text(vm, o);
        keys.retain(|k| !matches!(k, PropKey::Str(s) if matches!(s.to_rust().as_str(), "stack" | "message")));
        if keys.is_empty() {
            return if level == 0 || base.contains("\n    at ") { base } else { format!("[{base}]") };
        }
    }
    if level > max_depth() {
        let label = match special {
            Special::Array => "Array".to_string(),
            _ if !prefix_name.is_empty() => prefix_name.clone(),
            _ => "Object".to_string(),
        };
        return format!("[{label}]");
    }
    ctx.seen.push(o.clone());
    ctx.current_depth = level;
    let mut output: Vec<String> = Vec::new();
    let mut all_numbers = true;
    let mut has_more = false;
    if let Special::Typed(v) = &special {
        is_array = true;
        open = "[";
        close = "]";
        let len = v.length_or_zero();
        ctx.indentation += 2;
        for i in 0..len.min(max_array()) {
            let item = crate::builtins::typedarray::read(v, i);
            output.push(format_value(vm, ctx, &item, level + 1, false));
        }
        ctx.indentation -= 2;
        if len > max_array() {
            let rest = len - max_array();
            output.push(format!("... {rest} more item{}", if rest == 1 { "" } else { "s" }));
            has_more = true;
        }
    } else if matches!(special, Special::Array) {
        is_array = true;
        open = "[";
        close = "]";
        let len = vm.array_len(o) as usize;
        let mut i = 0usize;
        let mut shown = 0usize;
        while i < len && shown < max_array() {
            let key = PropKey::Index(i as u32);
            if o.get_own(&key).is_none() {
                let mut j = i;
                while j < len && o.get_own(&PropKey::Index(j as u32)).is_none() {
                    j += 1;
                }
                let n = j - i;
                output.push(format!("<{n} empty item{}>", if n == 1 { "" } else { "s" }));
                all_numbers = false;
                i = j;
            } else {
                if !matches!(o.get_own(&key).map(|p| p.into_slot()), Some(Slot::Data(v)) if v.is_num()) {
                    all_numbers = false;
                }
                output.push(format_property(vm, ctx, o, &key, level, true));
                i += 1;
            }
            shown += 1;
        }
        if i < len {
            let rest = len - i;
            output.push(format!("... {rest} more item{}", if rest == 1 { "" } else { "s" }));
            has_more = true;
        }
        keys.retain(|k| !matches!(k, PropKey::Index(_)));
        if let Some(pos) = keys.iter().position(|k| matches!(k, PropKey::Str(s) if s.to_rust() == "length")) {
            keys.remove(pos);
        }
        if prefix_name == "Array" {
            prefix_name.clear();
        }
    } else if !base.is_empty() && keys.is_empty() && extra_entries.is_empty() {
        ctx.seen.pop();
        return base;
    }
    output.extend(extra_entries);
    for key in keys {
        output.push(format_property(vm, ctx, o, &key, level, false));
    }
    ctx.seen.pop();
    let tag = match vm.get(o, &PropKey::Sym(vm.sym.to_string_tag.clone())) {
        Ok(v) if v.as_str().is_some_and(|s| !s.is_empty()) && !is_collection => Some(v.as_str().unwrap().to_rust()),
        _ => None,
    };
    let mut head = if matches!(special, Special::Error) || is_callable || !base.is_empty() {
        base.clone()
    } else {
        prefix_name.clone()
    };
    if let Some(t) = tag {
        if head.is_empty() {
            head = format!("Object [{t}]");
        } else if head != t {
            head = format!("{head} [{t}]");
        }
    }
    if output.is_empty() {
        let empty = if is_array { "[]" } else { "{}" };
        return if head.is_empty() { empty.to_string() } else { format!("{head} {empty}") };
    }
    let mut text = reduce_to_single_string(ctx, output, &head, open, close, level, is_array, all_numbers, has_more);
    if let Some(i) = ctx.circular.iter().position(|c| c.ptr_eq(o)) {
        text = format!("<ref *{}> {text}", i + 1);
    }
    text
}

fn buffer_entries(vm: &mut Vm, ctx: &mut Ctx, o: &Obj, level: usize) -> Vec<String> {
    let view = match &o.borrow().class {
        Class::DataView(v) => Some((**v).clone()),
        _ => None,
    };
    if let Some(v) = view {
        let len = v.length();
        ctx.indentation += 2;
        let buffer = format_value(vm, ctx, &Value::Obj(v.buffer.clone()), level + 1, false);
        ctx.indentation -= 2;
        return vec![
            format!("[byteLength]: {}", len.unwrap_or(0)),
            format!("[byteOffset]: {}", if len.is_some() { v.offset } else { 0 }),
            format!("[buffer]: {buffer}"),
        ];
    }
    let contents = crate::builtins::arraybuffer::with_buffer(o, |b| {
        (!b.detached).then(|| {
            let hex: Vec<String> = b.bytes.iter().take(max_array()).map(|x| format!("{x:02x}")).collect();
            let rest = b.bytes.len().saturating_sub(max_array());
            let more = match rest {
                0 => String::new(),
                1 => " ... 1 more byte".to_string(),
                n => format!(" ... {n} more bytes"),
            };
            (format!("[Uint8Contents]: <{}{more}>", hex.join(" ")), b.bytes.len())
        })
    });
    match contents {
        None => Vec::new(),
        Some(None) => vec!["(detached)".into(), "[byteLength]: 0".into()],
        Some(Some((text, len))) => vec![text, format!("[byteLength]: {len}")],
    }
}

fn format_value(vm: &mut Vm, ctx: &mut Ctx, v: &Value, level: usize, top: bool) -> String {
    if let Some(s) = primitive(v, top) {
        return s;
    }
    match v.view() {
        View::Obj(o) => format_object(vm, ctx, o, level),
        _ => String::new(),
    }
}

pub fn inspect(vm: &mut Vm, v: &Value) -> String {
    let mut ctx = Ctx { seen: crate::gc::root::Rooted::new(Vec::new()), circular: crate::gc::root::Rooted::new(Vec::new()), indentation: 0, current_depth: 0 };
    format_value(vm, &mut ctx, v, 0, false)
}

fn display(vm: &mut Vm, v: &Value) -> String {
    let mut ctx = Ctx { seen: crate::gc::root::Rooted::new(Vec::new()), circular: crate::gc::root::Rooted::new(Vec::new()), indentation: 0, current_depth: 0 };
    format_value(vm, &mut ctx, v, 0, true)
}

fn apply_format(vm: &mut Vm, template: &str, rest: &mut std::slice::Iter<'_, Value>) -> String {
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let Some(&spec) = chars.peek() else {
            out.push('%');
            break;
        };
        if spec == '%' {
            chars.next();
            out.push('%');
            continue;
        }
        if !matches!(spec, 's' | 'd' | 'i' | 'f' | 'j' | 'o' | 'O') {
            out.push('%');
            continue;
        }
        let Some(arg) = rest.next() else {
            out.push('%');
            continue;
        };
        chars.next();
        match spec {
            's' => match arg.view() {
                View::Str(s) => out.push_str(&s.to_rust()),
                View::Obj(_) => out.push_str(&inspect(vm, arg)),
                other => out.push_str(&display(vm, &other.to_value())),
            },
            'd' | 'i' | 'f' => {
                let n = vm.to_number(arg).unwrap_or(f64::NAN);
                let n = if spec == 'i' { n.trunc() } else { n };
                out.push_str(&format_number(n));
            }
            'j' => {
                let r = super::json::stringify::stringify(vm, &[arg.clone()]);
                match r {
                    Ok(v) => match v.as_str() {
                        Some(t) => out.push_str(&t.to_rust()),
                        None => out.push_str("undefined"),
                    },
                    Err(_) => out.push_str("[Circular]"),
                }
            }
            'o' => {
                let t = inspect(vm, arg);
                match arg.view() {
                    View::Obj(o) if matches!(o.borrow().class, Class::Array) && t != "[]" => {
                        let n = vm.array_len(o);
                        let body = t.trim_end_matches(" ]").to_string();
                        out.push_str(&format!("{body}, [length]: {n} ]"));
                    }
                    _ => out.push_str(&t),
                }
            }
            _ => out.push_str(&inspect(vm, arg)),
        }
    }
    out
}

pub fn format_args(vm: &mut Vm, args: &[Value]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut iter = args.iter();
    if let Some(first) = args.first().and_then(|v| v.as_str()) {
        iter.next();
        let template = first.to_rust();
        parts.push(apply_format(vm, &template, &mut iter));
    }
    for v in iter {
        parts.push(display(vm, v));
    }
    parts.join(" ")
}
