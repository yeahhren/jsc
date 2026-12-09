use std::cmp::Ordering;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Ident {
    Num(u64),
    Text(String),
}

impl Ord for Ident {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Ident::Num(a), Ident::Num(b)) => a.cmp(b),
            (Ident::Num(_), Ident::Text(_)) => Ordering::Less,
            (Ident::Text(_), Ident::Num(_)) => Ordering::Greater,
            (Ident::Text(a), Ident::Text(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for Ident {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pre: Vec<Ident>,
}

impl Version {
    pub fn new(major: u64, minor: u64, patch: u64) -> Version {
        Version { major, minor, patch, pre: vec![] }
    }

    pub fn parse(text: &str) -> Option<Version> {
        let t = text.trim();
        let t = t.strip_prefix('v').or_else(|| t.strip_prefix('=')).unwrap_or(t).trim();
        let t = t.split('+').next()?;
        let (core, pre) = match t.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (t, None),
        };
        let mut parts = core.split('.');
        let major = parse_num(parts.next()?)?;
        let minor = parse_num(parts.next()?)?;
        let patch = parse_num(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        let pre = match pre {
            Some(p) => parse_pre(p)?,
            None => vec![],
        };
        Some(Version { major, minor, patch, pre })
    }

    pub fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }

    fn triple(&self) -> (u64, u64, u64) {
        (self.major, self.minor, self.patch)
    }
}

fn parse_num(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn parse_pre(p: &str) -> Option<Vec<Ident>> {
    let mut out = Vec::new();
    for id in p.split('.') {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return None;
        }
        out.push(if id.bytes().all(|b| b.is_ascii_digit()) { Ident::Num(id.parse().ok()?) } else { Ident::Text(id.to_string()) });
    }
    Some(out)
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.triple().cmp(&other.triple()).then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => self.pre.cmp(&other.pre),
        })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            f.write_str("-")?;
            for (i, id) in self.pre.iter().enumerate() {
                if i > 0 {
                    f.write_str(".")?;
                }
                match id {
                    Ident::Num(n) => write!(f, "{n}")?,
                    Ident::Text(t) => f.write_str(t)?,
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Comparator {
    op: Op,
    version: Version,
}

impl Comparator {
    fn test(&self, v: &Version) -> bool {
        let o = v.cmp(&self.version);
        match self.op {
            Op::Lt => o == Ordering::Less,
            Op::Le => o != Ordering::Greater,
            Op::Gt => o == Ordering::Greater,
            Op::Ge => o != Ordering::Less,
            Op::Eq => o == Ordering::Equal,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Range {
    sets: Vec<Vec<Comparator>>,
    text: String,
}

#[derive(Clone, Copy, Debug)]
struct Partial {
    major: Option<u64>,
    minor: Option<u64>,
    patch: Option<u64>,
}

fn parse_partial(s: &str) -> Option<(Partial, Vec<Ident>)> {
    let s = s.trim();
    let s = s.strip_prefix('v').or_else(|| s.strip_prefix('=')).unwrap_or(s);
    let s = s.split('+').next()?;
    let (core, pre) = match s.split_once('-') {
        Some((c, p)) => (c, parse_pre(p)?),
        None => (s, vec![]),
    };
    let mut out = [None, None, None];
    let mut n = 0;
    for part in core.split('.') {
        if n == 3 {
            return None;
        }
        out[n] = if matches!(part, "x" | "X" | "*") {
            None
        } else {
            Some(parse_num(part)?)
        };
        n += 1;
    }
    if n == 0 {
        return None;
    }
    for i in 1..3 {
        if out[i].is_some() && out[i - 1].is_none() {
            return None;
        }
    }
    Some((Partial { major: out[0], minor: out[1], patch: out[2] }, pre))
}

fn ver(major: u64, minor: u64, patch: u64, pre: Vec<Ident>) -> Version {
    Version { major, minor, patch, pre }
}

fn lower_bound(p: Partial, pre: &[Ident]) -> Option<Comparator> {
    let v = match p.major {
        None => return None,
        Some(maj) => ver(maj, p.minor.unwrap_or(0), p.patch.unwrap_or(0), if p.patch.is_some() { pre.to_vec() } else { vec![] }),
    };
    Some(Comparator { op: Op::Ge, version: v })
}

fn upper_exclusive(p: Partial) -> Option<Comparator> {
    let v = match (p.major, p.minor) {
        (None, _) => return None,
        (Some(maj), None) => ver(maj + 1, 0, 0, vec![]),
        (Some(maj), Some(m)) => ver(maj, m + 1, 0, vec![]),
    };
    Some(Comparator { op: Op::Lt, version: v })
}

fn caret(p: Partial, pre: &[Ident]) -> Vec<Comparator> {
    let Some(lo) = lower_bound(p, pre) else { return vec![] };
    let maj = p.major.unwrap();
    let upper = match (p.minor, p.patch) {
        _ if maj > 0 => ver(maj + 1, 0, 0, vec![]),
        (None, _) => ver(maj + 1, 0, 0, vec![]),
        (Some(m), _) if m > 0 => ver(0, m + 1, 0, vec![]),
        (Some(m), None) => ver(0, m + 1, 0, vec![]),
        (Some(m), Some(pa)) => ver(0, m, pa + 1, vec![]),
    };
    vec![lo, Comparator { op: Op::Lt, version: upper }]
}

fn tilde(p: Partial, pre: &[Ident]) -> Vec<Comparator> {
    let Some(lo) = lower_bound(p, pre) else { return vec![] };
    let maj = p.major.unwrap();
    let upper = match p.minor {
        None => ver(maj + 1, 0, 0, vec![]),
        Some(m) => ver(maj, m + 1, 0, vec![]),
    };
    vec![lo, Comparator { op: Op::Lt, version: upper }]
}

fn primitive(op: Op, p: Partial, pre: &[Ident]) -> Vec<Comparator> {
    let Some(maj) = p.major else {
        return match op {
            Op::Lt | Op::Gt => vec![Comparator { op: Op::Lt, version: ver(0, 0, 0, vec![ Ident::Num(0) ]) }],
            _ => vec![],
        };
    };
    if p.minor.is_some() && p.patch.is_some() {
        let v = ver(maj, p.minor.unwrap(), p.patch.unwrap(), pre.to_vec());
        return vec![Comparator { op, version: v }];
    }
    let (lo, hi) = (lower_bound(p, pre).unwrap().version, upper_exclusive(p).unwrap().version);
    match op {
        Op::Eq => vec![Comparator { op: Op::Ge, version: lo }, Comparator { op: Op::Lt, version: hi }],
        Op::Lt => vec![Comparator { op: Op::Lt, version: lo }],
        Op::Le => vec![Comparator { op: Op::Lt, version: hi }],
        Op::Gt => vec![Comparator { op: Op::Ge, version: hi }],
        Op::Ge => vec![Comparator { op: Op::Ge, version: lo }],
    }
}

fn parse_comparator_set(s: &str) -> Option<Vec<Comparator>> {
    let s = s.trim();
    if let Some((a, b)) = s.split_once(" - ") {
        let (lo, lpre) = parse_partial(a)?;
        let (hi, hpre) = parse_partial(b)?;
        let mut out = vec![];
        if let Some(c) = lower_bound(lo, &lpre) {
            out.push(c);
        }
        if hi.major.is_some() {
            if hi.minor.is_some() && hi.patch.is_some() {
                out.push(Comparator { op: Op::Le, version: ver(hi.major.unwrap(), hi.minor.unwrap(), hi.patch.unwrap(), hpre) });
            } else if let Some(c) = upper_exclusive(hi) {
                out.push(c);
            }
        }
        return Some(out);
    }
    let normalized = glue_operators(s);
    let mut out = Vec::new();
    for tok in normalized.split_whitespace() {
        if tok == "*" || tok.is_empty() {
            continue;
        }
        let (kind, rest) = if let Some(r) = tok.strip_prefix('^') {
            ('^', r)
        } else if let Some(r) = tok.strip_prefix('~') {
            ('~', r.strip_prefix('>').unwrap_or(r))
        } else if let Some(r) = tok.strip_prefix(">=") {
            ('g', r)
        } else if let Some(r) = tok.strip_prefix("<=") {
            ('l', r)
        } else if let Some(r) = tok.strip_prefix('>') {
            ('>', r)
        } else if let Some(r) = tok.strip_prefix('<') {
            ('<', r)
        } else if let Some(r) = tok.strip_prefix('=') {
            ('=', r)
        } else {
            ('=', tok)
        };
        let (p, pre) = parse_partial(rest)?;
        let cs = match kind {
            '^' => caret(p, &pre),
            '~' => tilde(p, &pre),
            'g' => primitive(Op::Ge, p, &pre),
            'l' => primitive(Op::Le, p, &pre),
            '>' => primitive(Op::Gt, p, &pre),
            '<' => primitive(Op::Lt, p, &pre),
            _ => primitive(Op::Eq, p, &pre),
        };
        out.extend(cs);
    }
    Some(out)
}

fn glue_operators(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if matches!(c, '<' | '>' | '=' | '~' | '^') {
            while let Some(&n) = chars.peek() {
                if n == ' ' {
                    chars.next();
                } else {
                    break;
                }
            }
        }
    }
    out
}

impl Range {
    pub fn parse(text: &str) -> Option<Range> {
        let t = text.trim();
        let mut sets = Vec::new();
        for part in t.split("||") {
            sets.push(parse_comparator_set(part)?);
        }
        Some(Range { sets, text: t.to_string() })
    }

    pub fn any() -> Range {
        Range { sets: vec![vec![]], text: "*".to_string() }
    }

    pub fn is_any(&self) -> bool {
        self.sets.iter().any(|s| s.is_empty())
    }

    pub fn satisfies(&self, v: &Version) -> bool {
        self.sets.iter().any(|set| {
            if !set.iter().all(|c| c.test(v)) {
                return false;
            }
            if v.is_prerelease() {
                set.iter().any(|c| c.version.is_prerelease() && c.version.triple() == v.triple())
            } else {
                true
            }
        })
    }

    pub fn max_satisfying<'a, I: IntoIterator<Item = &'a Version>>(&self, versions: I) -> Option<&'a Version> {
        versions.into_iter().filter(|v| self.satisfies(v)).max()
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl fmt::Display for Range {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    fn r(s: &str) -> Range {
        Range::parse(s).unwrap_or_else(|| panic!("range {s}"))
    }

    fn ok(range: &str, version: &str) -> bool {
        r(range).satisfies(&v(version))
    }

    #[test]
    fn version_ordering() {
        assert!(v("1.2.10") > v("1.2.9"));
        assert!(v("1.0.0") > v("1.0.0-rc.1"));
        assert!(v("1.0.0-rc.2") > v("1.0.0-rc.1"));
        assert!(v("1.0.0-rc.1") > v("1.0.0-beta.11"));
        assert!(v("1.0.0-1") < v("1.0.0-alpha"));
        assert_eq!(v("1.2.3+build"), v("1.2.3"));
        assert_eq!(v("v1.2.3").to_string(), "1.2.3");
        assert_eq!(v("1.2.3-beta.4").to_string(), "1.2.3-beta.4");
    }

    #[test]
    fn rejects_invalid_versions() {
        assert!(Version::parse("1.2").is_none());
        assert!(Version::parse("1.2.x").is_none());
        assert!(Version::parse("latest").is_none());
        assert!(Version::parse("1.2.3.4").is_none());
    }

    #[test]
    fn caret_ranges() {
        assert!(ok("^1.2.3", "1.2.3"));
        assert!(ok("^1.2.3", "1.9.0"));
        assert!(!ok("^1.2.3", "2.0.0"));
        assert!(!ok("^1.2.3", "1.2.2"));
        assert!(ok("^0.2.3", "0.2.9"));
        assert!(!ok("^0.2.3", "0.3.0"));
        assert!(ok("^0.0.3", "0.0.3"));
        assert!(!ok("^0.0.3", "0.0.4"));
        assert!(ok("^1.2", "1.9.9"));
        assert!(ok("^0", "0.9.9"));
        assert!(!ok("^0", "1.0.0"));
        assert!(ok("^1.x", "1.4.0"));
    }

    #[test]
    fn tilde_ranges() {
        assert!(ok("~1.2.3", "1.2.9"));
        assert!(!ok("~1.2.3", "1.3.0"));
        assert!(ok("~1.2", "1.2.0"));
        assert!(!ok("~1.2", "1.3.0"));
        assert!(ok("~1", "1.9.0"));
        assert!(!ok("~1", "2.0.0"));
    }

    #[test]
    fn x_ranges_and_wildcards() {
        assert!(ok("*", "9.9.9"));
        assert!(ok("", "1.0.0"));
        assert!(ok("1.x", "1.5.0"));
        assert!(!ok("1.x", "2.0.0"));
        assert!(ok("1.2.x", "1.2.7"));
        assert!(!ok("1.2.x", "1.3.0"));
        assert!(ok("1", "1.8.0"));
        assert!(ok("1.2", "1.2.5"));
    }

    #[test]
    fn comparators_and_hyphen() {
        assert!(ok(">=1.2.3 <2.0.0", "1.9.9"));
        assert!(!ok(">=1.2.3 <2.0.0", "2.0.0"));
        assert!(ok(">1.2.3", "1.2.4"));
        assert!(!ok(">1.2.3", "1.2.3"));
        assert!(ok("<=1.2.3", "1.2.3"));
        assert!(ok(">= 1.2.3", "1.2.3"));
        assert!(ok("1.2.3 - 2.3.4", "2.3.4"));
        assert!(!ok("1.2.3 - 2.3.4", "2.3.5"));
        assert!(ok("1.2.3 - 2.3", "2.3.9"));
        assert!(!ok("1.2.3 - 2.3", "2.4.0"));
        assert!(ok("1.2.3", "1.2.3"));
        assert!(!ok("1.2.3", "1.2.4"));
        assert!(ok("=1.2.3", "1.2.3"));
        assert!(ok(">2", "3.0.0"));
        assert!(!ok(">2", "2.9.0"));
    }

    #[test]
    fn unions() {
        assert!(ok("^1.0.0 || ^3.0.0", "3.4.0"));
        assert!(!ok("^1.0.0 || ^3.0.0", "2.0.0"));
        assert!(ok("<1.0.0 || >=2.0.0", "2.5.0"));
        assert!(ok("14 || 16 || >=18", "18.2.0"));
    }

    #[test]
    fn prerelease_rules() {
        assert!(!ok("^1.2.3", "1.3.0-beta.1"));
        assert!(ok("^1.2.3-beta.1", "1.2.3-beta.2"));
        assert!(!ok("^1.2.3-beta.1", "1.2.4-beta.1"));
        assert!(ok(">=1.0.0-0", "1.0.0-rc.1"));
        assert!(ok("*", "1.0.0"));
        assert!(!ok("*", "1.0.0-rc.1"));
    }

    #[test]
    fn picks_highest_match() {
        let vs: Vec<Version> = ["1.0.0", "1.4.2", "1.10.0", "2.0.0", "1.11.0-beta.1"].iter().map(|s| v(s)).collect();
        assert_eq!(r("^1.0.0").max_satisfying(&vs).unwrap().to_string(), "1.10.0");
        assert_eq!(r("~1.4.0").max_satisfying(&vs).unwrap().to_string(), "1.4.2");
        assert_eq!(r("*").max_satisfying(&vs).unwrap().to_string(), "2.0.0");
        assert!(r("^3.0.0").max_satisfying(&vs).is_none());
    }

    #[test]
    fn rejects_garbage_ranges() {
        assert!(Range::parse("latest").is_none());
        assert!(Range::parse("^^1").is_none());
        assert!(Range::parse("git+https://x/y.git").is_none());
        assert!(Range::parse("1.x.3").is_none());
    }
}
