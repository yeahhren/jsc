use std::cmp::Ordering;

pub const VERSION: &str = env!("OVERTURE_BUILD_VERSION");
pub const COMMIT: &str = env!("OVERTURE_BUILD_COMMIT");
pub const DATE: &str = env!("OVERTURE_BUILD_DATE");
pub const CHANNEL: &str = env!("OVERTURE_BUILD_CHANNEL");
pub const TARGET: &str = env!("OVERTURE_BUILD_TARGET");

pub fn long() -> String {
    format!("{VERSION} ({COMMIT} {DATE}, {TARGET}, {CHANNEL})")
}

#[derive(Clone, Debug, PartialEq, Eq)]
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Semver {
    core: [u64; 3],
    pre: Vec<Ident>,
}

impl Semver {
    pub fn parse(text: &str) -> Option<Semver> {
        let t = text.trim().trim_start_matches('v');
        let t = t.split('+').next()?;
        let (core, pre) = match t.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (t, None),
        };
        let mut parts = core.split('.');
        let mut core = [0u64; 3];
        for slot in core.iter_mut() {
            *slot = parts.next()?.parse().ok()?;
        }
        if parts.next().is_some() {
            return None;
        }
        let pre = pre
            .map(|p| p.split('.').map(|id| id.parse().map(Ident::Num).unwrap_or_else(|_| Ident::Text(id.to_string()))).collect())
            .unwrap_or_default();
        Some(Semver { core, pre })
    }

    pub fn is_pre(&self) -> bool {
        !self.pre.is_empty()
    }
}

impl Ord for Semver {
    fn cmp(&self, other: &Self) -> Ordering {
        self.core.cmp(&other.core).then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => self.pre.cmp(&other.pre),
        })
    }
}

impl PartialOrd for Semver {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::Semver;

    fn v(s: &str) -> Semver {
        Semver::parse(s).unwrap()
    }

    #[test]
    fn orders_like_semver() {
        assert!(v("0.2.0") > v("0.1.9"));
        assert!(v("0.2.0") > v("0.2.0-pre.5.gabc"));
        assert!(v("0.2.0-pre.10.gabc") > v("0.2.0-pre.9.gzzz"));
        assert!(v("v1.0.0-pre.1") < v("1.0.0"));
        assert!(v("0.3.0-pre.1") > v("0.2.9"));
        assert_eq!(v("1.2.3+meta"), v("1.2.3"));
    }

    #[test]
    fn rejects_garbage() {
        assert!(Semver::parse("nightly").is_none());
        assert!(Semver::parse("1.2").is_none());
        assert!(Semver::parse("1.2.3.4").is_none());
    }
}
