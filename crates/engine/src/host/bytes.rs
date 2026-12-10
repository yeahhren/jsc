use super::{Data, Fault, OpResult};

fn arg(a: &[Data], i: usize) -> &Data {
    a.get(i).unwrap_or(&Data::Undef)
}

fn view(d: &Data) -> Result<&[u8], Fault> {
    match d {
        Data::Bytes(b) => Ok(b),
        Data::Str(s) => Ok(s.as_bytes()),
        _ => Err(Fault::type_error("expected a string or byte array argument")),
    }
}

pub fn latin1(a: &[Data]) -> OpResult {
    let b = view(arg(a, 0))?;
    let mask = match arg(a, 1) {
        Data::Num(n) => *n as u8,
        _ => 255,
    };
    let mut s = String::with_capacity(b.len());
    for &c in b {
        s.push((c & mask) as char);
    }
    Ok(Data::Str(s))
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return Some(from.min(hay.len()));
    }
    if from >= hay.len() || hay.len() - from < needle.len() {
        return None;
    }
    let first = needle[0];
    let last = hay.len() - needle.len();
    let mut i = from;
    while i <= last {
        match hay[i..=last].iter().position(|&c| c == first) {
            Some(p) => i += p,
            None => return None,
        }
        if &hay[i..i + needle.len()] == needle {
            return Some(i);
        }
        i += 1;
    }
    None
}

pub fn index_of(a: &[Data]) -> OpResult {
    let hay = view(arg(a, 0))?;
    let needle = view(arg(a, 1))?;
    let from = match arg(a, 2) {
        Data::Num(n) if *n > 0.0 => *n as usize,
        _ => 0,
    };
    Ok(Data::Num(find(hay, needle, from).map(|i| i as f64).unwrap_or(-1.0)))
}

