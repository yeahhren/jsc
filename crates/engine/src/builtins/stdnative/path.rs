use super::*;

pub fn plain(name: &str) -> Option<(Native, u32, &'static str)> {
    Some(match name {
        "path.posix.normalize" => (posix_normalize, 1, "normalize"),
        "path.posix.join" => (posix_join, 0, "join"),
        "path.posix.resolve" => (posix_resolve, 0, "resolve"),
        "path.posix.relative" => (posix_relative, 2, "relative"),
        "path.posix.isAbsolute" => (posix_is_absolute, 1, "isAbsolute"),
        "path.win32.normalize" => (win_normalize, 1, "normalize"),
        "path.win32.join" => (win_join, 0, "join"),
        "path.win32.resolve" => (win_resolve, 0, "resolve"),
        "path.win32.relative" => (win_relative, 2, "relative"),
        "path.win32.isAbsolute" => (win_is_absolute, 1, "isAbsolute"),
        _ => return None,
    })
}

const SLASH: u16 = b'/' as u16;
const BACK: u16 = b'\\' as u16;
const DOT: u16 = b'.' as u16;
const COLON: u16 = b':' as u16;

fn is_win_sep(c: u16) -> bool {
    c == SLASH || c == BACK
}

fn is_drive(c: u16) -> bool {
    (65..=90).contains(&c) || (97..=122).contains(&c)
}

fn string_arg(vm: &mut Vm, args: &[Value], i: usize, name: &str) -> JsResult<JsStr> {
    let v = args.get(i).cloned().unwrap_or(Value::Undefined);
    match v.view() {
        View::Str(s) => Ok(s.clone()),
        _ => invalid_arg_type(vm, name, "of type string", &v),
    }
}

fn s(units: Vec<u16>) -> Value {
    Value::Str(JsStr::new(units))
}

fn lit(t: &str) -> Value {
    Value::str(t)
}

fn normalize_string(path: &[u16], allow_above_root: bool, sep: u16, win: bool) -> Vec<u16> {
    let is_sep = |c: u16| if win { is_win_sep(c) } else { c == SLASH };
    let mut res: Vec<u16> = Vec::with_capacity(path.len());
    let mut last_segment_length: usize = 0;
    let mut last_slash: isize = -1;
    let mut dots: i32 = 0;
    let mut code: u16 = 0;
    let n = path.len();
    let mut i = 0usize;
    while i <= n {
        if i < n {
            code = path[i];
        } else if is_sep(code) {
            break;
        } else {
            code = SLASH;
        }
        if is_sep(code) {
            if last_slash == i as isize - 1 || dots == 1 {
            } else if dots == 2 {
                let rl = res.len();
                if rl < 2 || last_segment_length != 2 || res[rl - 1] != DOT || res[rl - 2] != DOT {
                    if rl > 2 {
                        match res.iter().rposition(|&c| c == sep) {
                            None => {
                                res.clear();
                                last_segment_length = 0;
                            }
                            Some(idx) => {
                                res.truncate(idx);
                                let after = res.iter().rposition(|&c| c == sep).map(|p| p as isize).unwrap_or(-1);
                                last_segment_length = (res.len() as isize - 1 - after) as usize;
                            }
                        }
                        last_slash = i as isize;
                        dots = 0;
                        i += 1;
                        continue;
                    } else if rl != 0 {
                        res.clear();
                        last_segment_length = 0;
                        last_slash = i as isize;
                        dots = 0;
                        i += 1;
                        continue;
                    }
                }
                if allow_above_root {
                    if !res.is_empty() {
                        res.push(sep);
                    }
                    res.push(DOT);
                    res.push(DOT);
                    last_segment_length = 2;
                }
            } else {
                let seg = &path[(last_slash + 1) as usize..i];
                if !res.is_empty() {
                    res.push(sep);
                }
                res.extend_from_slice(seg);
                last_segment_length = (i as isize - last_slash - 1) as usize;
            }
            last_slash = i as isize;
            dots = 0;
        } else if code == DOT && dots != -1 {
            dots += 1;
        } else {
            dots = -1;
        }
        i += 1;
    }
    res
}

fn posix_norm(p: &[u16]) -> Vec<u16> {
    if p.is_empty() {
        return vec![DOT];
    }
    let abs = p[0] == SLASH;
    let trailing = p[p.len() - 1] == SLASH;
    let mut out = normalize_string(p, !abs, SLASH, false);
    if out.is_empty() {
        if abs {
            return vec![SLASH];
        }
        return if trailing { vec![DOT, SLASH] } else { vec![DOT] };
    }
    if trailing {
        out.push(SLASH);
    }
    if abs {
        out.insert(0, SLASH);
    }
    out
}

fn posix_normalize(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let p = string_arg(vm, args, 0, "path")?;
    Ok(s(posix_norm(&p.units())))
}

fn posix_join(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let mut joined: Vec<u16> = Vec::new();
    let mut any = false;
    for i in 0..args.len() {
        let a = string_arg(vm, args, i, "path")?;
        let u = a.units();
        if !u.is_empty() {
            if any {
                joined.push(SLASH);
            }
            joined.extend_from_slice(&u);
            any = true;
        }
    }
    if !any {
        return Ok(lit("."));
    }
    Ok(s(posix_norm(&joined)))
}

fn cwd(vm: &mut Vm) -> JsResult<JsStr> {
    let g = vm.global.clone();
    let process = vm.get_str(&g, "process")?;
    if let Some(p) = process.as_object() {
        let f = vm.get_str(p, "cwd")?;
        if f.is_callable() {
            let r = vm.call(&f, &process, &[])?;
            return vm.to_string(&r);
        }
    }
    let d = std::env::current_dir().map(|d| d.to_string_lossy().trim_start_matches(r"\\?\").to_string()).unwrap_or_default();
    Ok(JsStr::from(d.as_str()))
}

fn posix_resolve_units(vm: &mut Vm, args: &[Value]) -> JsResult<Vec<u16>> {
    let mut resolved: Vec<u16> = Vec::new();
    let mut abs = false;
    let mut i = args.len() as isize - 1;
    while i >= -1 && !abs {
        let path = if i >= 0 {
            let name = format!("paths[{i}]");
            string_arg(vm, args, i as usize, &name)?
        } else {
            let c = cwd(vm)?;
            if cfg!(windows) {
                let u: Vec<u16> = c.units().iter().map(|&x| if x == BACK { SLASH } else { x }).collect();
                let at = u.iter().position(|&x| x == SLASH).unwrap_or(u.len());
                JsStr::new(u[at..].to_vec())
            } else {
                c
            }
        };
        i -= 1;
        let u = path.units();
        if u.is_empty() {
            continue;
        }
        let mut next = Vec::with_capacity(u.len() + 1 + resolved.len());
        next.extend_from_slice(&u);
        next.push(SLASH);
        next.extend_from_slice(&resolved);
        resolved = next;
        abs = u[0] == SLASH;
    }
    let mut out = normalize_string(&resolved, !abs, SLASH, false);
    if abs {
        out.insert(0, SLASH);
        return Ok(out);
    }
    if out.is_empty() {
        out.push(DOT);
    }
    Ok(out)
}

fn posix_resolve(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    Ok(s(posix_resolve_units(vm, args)?))
}

fn posix_relative(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let from0 = string_arg(vm, args, 0, "from")?;
    let to0 = string_arg(vm, args, 1, "to")?;
    if from0.units() == to0.units() {
        return Ok(lit(""));
    }
    let from = posix_resolve_units(vm, &[Value::Str(from0)])?;
    let to = posix_resolve_units(vm, &[Value::Str(to0)])?;
    if from == to {
        return Ok(lit(""));
    }
    let from_start = 1usize;
    let from_end = from.len();
    let from_len = from_end - from_start;
    let to_start = 1usize;
    let to_len = to.len() - to_start;
    let length = from_len.min(to_len);
    let mut last_common_sep: isize = -1;
    let mut i = 0usize;
    while i < length {
        let fc = from[from_start + i];
        if fc != to[to_start + i] {
            break;
        } else if fc == SLASH {
            last_common_sep = i as isize;
        }
        i += 1;
    }
    if i == length {
        if to_len > length {
            if to[to_start + i] == SLASH {
                return Ok(s(to[to_start + i + 1..].to_vec()));
            }
            if i == 0 {
                return Ok(s(to[to_start + i..].to_vec()));
            }
        } else if from_len > length {
            if from[from_start + i] == SLASH {
                last_common_sep = i as isize;
            } else if i == 0 {
                last_common_sep = 0;
            }
        }
    }
    let mut out: Vec<u16> = Vec::new();
    let mut j = (from_start as isize + last_common_sep + 1) as usize;
    while j <= from_end {
        if j == from_end || from[j] == SLASH {
            if !out.is_empty() {
                out.push(SLASH);
            }
            out.push(DOT);
            out.push(DOT);
        }
        j += 1;
    }
    out.extend_from_slice(&to[(to_start as isize + last_common_sep) as usize..]);
    Ok(s(out))
}

fn posix_is_absolute(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let p = string_arg(vm, args, 0, "path")?;
    Ok(Value::Bool(p.units().first() == Some(&SLASH)))
}

fn win_norm(path: &[u16]) -> Vec<u16> {
    let len = path.len();
    if len == 0 {
        return vec![DOT];
    }
    let mut root_end = 0usize;
    let mut device: Option<Vec<u16>> = None;
    let mut is_absolute = false;
    let code = path[0];
    if len == 1 {
        return if code == SLASH { vec![BACK] } else { path.to_vec() };
    }
    if is_win_sep(code) {
        is_absolute = true;
        if is_win_sep(path[1]) {
            let mut j = 2;
            let mut last = j;
            while j < len && !is_win_sep(path[j]) {
                j += 1;
            }
            if j < len && j != last {
                let first_part = &path[last..j];
                last = j;
                while j < len && is_win_sep(path[j]) {
                    j += 1;
                }
                if j < len && j != last {
                    last = j;
                    while j < len && !is_win_sep(path[j]) {
                        j += 1;
                    }
                    if j == len {
                        let mut out = vec![BACK, BACK];
                        out.extend_from_slice(first_part);
                        out.push(BACK);
                        out.extend_from_slice(&path[last..]);
                        out.push(BACK);
                        return out;
                    }
                    if j != last {
                        let mut d = vec![BACK, BACK];
                        d.extend_from_slice(first_part);
                        d.push(BACK);
                        d.extend_from_slice(&path[last..j]);
                        device = Some(d);
                        root_end = j;
                    }
                }
            }
        } else {
            root_end = 1;
        }
    } else if is_drive(code) && path[1] == COLON {
        device = Some(path[..2].to_vec());
        root_end = 2;
        if len > 2 && is_win_sep(path[2]) {
            is_absolute = true;
            root_end = 3;
        }
    }
    let mut tail = if root_end < len { normalize_string(&path[root_end..], !is_absolute, BACK, true) } else { Vec::new() };
    if tail.is_empty() && !is_absolute {
        tail.push(DOT);
    }
    if !tail.is_empty() && is_win_sep(path[len - 1]) {
        tail.push(BACK);
    }
    if !is_absolute && device.is_none() && path.contains(&COLON) {
        let dotted = |t: &[u16]| {
            let mut o = vec![DOT, BACK];
            o.extend_from_slice(t);
            o
        };
        if tail.len() >= 2 && is_drive(tail[0]) && tail[1] == COLON {
            return dotted(&tail);
        }
        for (i, &c) in path.iter().enumerate() {
            if c == COLON && (i == len - 1 || is_win_sep(path[i + 1])) {
                return dotted(&tail);
            }
        }
    }
    let mut out = match device {
        None => Vec::with_capacity(tail.len() + 1),
        Some(d) => d,
    };
    if is_absolute {
        out.push(BACK);
    }
    out.extend_from_slice(&tail);
    out
}

fn win_normalize(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let p = string_arg(vm, args, 0, "path")?;
    Ok(s(win_norm(&p.units())))
}

fn win_join(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let mut joined: Vec<u16> = Vec::new();
    let mut first: Option<JsStr> = None;
    for i in 0..args.len() {
        let a = string_arg(vm, args, i, "path")?;
        if !a.units().is_empty() {
            if first.is_some() {
                joined.push(BACK);
            } else {
                first = Some(a.clone());
            }
            joined.extend_from_slice(&a.units());
        }
    }
    let Some(first) = first else { return Ok(lit(".")) };
    let fp = first.units();
    let mut needs_replace = true;
    let mut slash_count = 0usize;
    if is_win_sep(fp[0]) {
        slash_count += 1;
        let first_len = fp.len();
        if first_len > 1 && is_win_sep(fp[1]) {
            slash_count += 1;
            if first_len > 2 {
                if is_win_sep(fp[2]) {
                    slash_count += 1;
                } else {
                    needs_replace = false;
                }
            }
        }
    }
    if needs_replace {
        while slash_count < joined.len() && is_win_sep(joined[slash_count]) {
            slash_count += 1;
        }
        if slash_count >= 2 {
            let mut j = vec![BACK];
            j.extend_from_slice(&joined[slash_count..]);
            joined = j;
        }
    }
    Ok(s(win_norm(&joined)))
}

fn lower(u: &[u16]) -> Vec<u16> {
    String::from_utf16_lossy(u).to_lowercase().encode_utf16().collect()
}

fn ascii_lower_eq(a: &[u16], b: &[u16]) -> bool {
    lower(a) == lower(b)
}

fn env_drive_cwd(vm: &mut Vm, device: &[u16]) -> JsResult<Option<JsStr>> {
    let g = vm.global.clone();
    let process = vm.get_str(&g, "process")?;
    let Some(p) = process.as_object() else { return Ok(None) };
    let env = vm.get_str(p, "env")?;
    let Some(e) = env.as_object() else { return Ok(None) };
    let mut key = vec![b'=' as u16];
    key.extend_from_slice(device);
    let k = crate::property::PropKey::from_jsstr(JsStr::new(key));
    let v = vm.get(e, &k)?;
    if !v.to_boolean() {
        return Ok(None);
    }
    Ok(Some(vm.to_string(&v)?))
}

fn win_resolve_units(vm: &mut Vm, args: &[Value]) -> JsResult<Vec<u16>> {
    let mut resolved_device: Vec<u16> = Vec::new();
    let mut resolved_tail: Vec<u16> = Vec::new();
    let mut resolved_absolute = false;
    let mut i = args.len() as isize - 1;
    while i >= -1 {
        let path: JsStr = if i >= 0 {
            let name = format!("paths[{i}]");
            let p = string_arg(vm, args, i as usize, &name)?;
            if p.units().is_empty() {
                i -= 1;
                continue;
            }
            p
        } else if resolved_device.is_empty() {
            cwd(vm)?
        } else {
            let p = match env_drive_cwd(vm, &resolved_device)? {
                Some(p) => p,
                None => cwd(vm)?,
            };
            let u = p.units();
            let head: Vec<u16> = u[..u.len().min(2)].to_vec();
            if !ascii_lower_eq(&head, &resolved_device) && u.get(2) == Some(&BACK) {
                let mut d = resolved_device.clone();
                d.push(BACK);
                JsStr::new(d)
            } else {
                p
            }
        };
        i -= 1;
        let pu = path.units();
        let len = pu.len();
        let mut root_end = 0usize;
        let mut device: Vec<u16> = Vec::new();
        let mut is_absolute = false;
        let code = pu.first().copied().unwrap_or(0);
        if len == 1 {
            if is_win_sep(code) {
                root_end = 1;
                is_absolute = true;
            }
        } else if is_win_sep(code) {
            is_absolute = true;
            if is_win_sep(pu[1]) {
                let mut j = 2;
                let mut last = j;
                while j < len && !is_win_sep(pu[j]) {
                    j += 1;
                }
                if j < len && j != last {
                    let first_part = &pu[last..j];
                    last = j;
                    while j < len && is_win_sep(pu[j]) {
                        j += 1;
                    }
                    if j < len && j != last {
                        last = j;
                        while j < len && !is_win_sep(pu[j]) {
                            j += 1;
                        }
                        if j == len || j != last {
                            device = vec![BACK, BACK];
                            device.extend_from_slice(first_part);
                            device.push(BACK);
                            device.extend_from_slice(&pu[last..j]);
                            root_end = j;
                        }
                    }
                }
            } else {
                root_end = 1;
            }
        } else if len >= 2 && is_drive(code) && pu[1] == COLON {
            device = pu[..2].to_vec();
            root_end = 2;
            if len > 2 && is_win_sep(pu[2]) {
                is_absolute = true;
                root_end = 3;
            }
        }
        if !device.is_empty() {
            if !resolved_device.is_empty() {
                if !ascii_lower_eq(&device, &resolved_device) {
                    continue;
                }
            } else {
                resolved_device = device;
            }
        }
        if resolved_absolute {
            if !resolved_device.is_empty() {
                break;
            }
        } else {
            let mut t = pu[root_end..].to_vec();
            t.push(BACK);
            t.extend_from_slice(&resolved_tail);
            resolved_tail = t;
            resolved_absolute = is_absolute;
            if is_absolute && !resolved_device.is_empty() {
                break;
            }
        }
    }
    let tail = normalize_string(&resolved_tail, !resolved_absolute, BACK, true);
    let mut out = resolved_device;
    if resolved_absolute {
        out.push(BACK);
        out.extend_from_slice(&tail);
        return Ok(out);
    }
    out.extend_from_slice(&tail);
    if out.is_empty() {
        out.push(DOT);
    }
    Ok(out)
}

fn win_resolve(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    Ok(s(win_resolve_units(vm, args)?))
}

fn win_relative(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let from0 = string_arg(vm, args, 0, "from")?;
    let to0 = string_arg(vm, args, 1, "to")?;
    if from0.units() == to0.units() {
        return Ok(lit(""));
    }
    let from_orig = win_resolve_units(vm, &[Value::Str(from0)])?;
    let to_orig = win_resolve_units(vm, &[Value::Str(to0)])?;
    if from_orig == to_orig {
        return Ok(lit(""));
    }
    let from = lower(&from_orig);
    let to = lower(&to_orig);
    if from == to {
        return Ok(lit(""));
    }
    let mut from_start = 0usize;
    while from_start < from.len() && from[from_start] == BACK {
        from_start += 1;
    }
    let mut from_end = from.len();
    while from_end > 0 && from_end - 1 > from_start && from[from_end - 1] == BACK {
        from_end -= 1;
    }
    let from_len = from_end - from_start;
    let mut to_start = 0usize;
    while to_start < to.len() && to[to_start] == BACK {
        to_start += 1;
    }
    let mut to_end = to.len();
    while to_end > 0 && to_end - 1 > to_start && to[to_end - 1] == BACK {
        to_end -= 1;
    }
    let to_len = to_end - to_start;
    let length = from_len.min(to_len);
    let mut last_common_sep: isize = -1;
    let mut i = 0usize;
    while i < length {
        let fc = from[from_start + i];
        if fc != to[to_start + i] {
            break;
        } else if fc == BACK {
            last_common_sep = i as isize;
        }
        i += 1;
    }
    let slice = |a: usize, b: usize| -> Value {
        let a = a.min(to_orig.len());
        let b = b.min(to_orig.len()).max(a);
        s(to_orig[a..b].to_vec())
    };
    if i != length {
        if last_common_sep == -1 {
            return Ok(s(to_orig.clone()));
        }
    } else {
        if to_len > length {
            if to[to_start + i] == BACK {
                return Ok(slice(to_start + i + 1, to_orig.len()));
            }
            if i == 2 {
                return Ok(slice(to_start + i, to_orig.len()));
            }
        }
        if from_len > length {
            if from[from_start + i] == BACK {
                last_common_sep = i as isize;
            } else if i == 2 {
                last_common_sep = 3;
            }
        }
        if last_common_sep == -1 {
            last_common_sep = 0;
        }
    }
    let mut out: Vec<u16> = Vec::new();
    let mut j = (from_start as isize + last_common_sep + 1) as usize;
    while j <= from_end {
        if j == from_end || from[j] == BACK {
            if !out.is_empty() {
                out.push(BACK);
            }
            out.push(DOT);
            out.push(DOT);
        }
        j += 1;
    }
    let mut ts = (to_start as isize + last_common_sep) as usize;
    if !out.is_empty() {
        let a = ts.min(to_orig.len());
        let b = to_end.min(to_orig.len()).max(a);
        out.extend_from_slice(&to_orig[a..b]);
        return Ok(s(out));
    }
    if to_orig.get(ts) == Some(&BACK) {
        ts += 1;
    }
    Ok(slice(ts, to_end))
}

fn win_is_absolute(vm: &mut Vm, _: &Value, args: &[Value], _: Option<&Obj>) -> JsResult<Value> {
    let p = string_arg(vm, args, 0, "path")?;
    let u = p.units();
    let len = u.len();
    if len == 0 {
        return Ok(Value::Bool(false));
    }
    let code = u[0];
    Ok(Value::Bool(is_win_sep(code) || (len > 2 && is_drive(code) && u[1] == COLON && is_win_sep(u[2]))))
}
