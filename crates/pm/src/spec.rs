use crate::semver::Range;

#[derive(Clone, Debug)]
pub enum Want {
    Range(Range),
    Tag(String),
}

#[derive(Clone, Debug)]
pub enum Spec {
    Registry { alias_of: Option<String>, want: Want },
    Workspace(String),
    Unsupported(String),
}

pub fn split_name_spec(s: &str) -> (String, Option<String>) {
    let at = if let Some(rest) = s.strip_prefix('@') { rest.find('@').map(|i| i + 1) } else { s.find('@') };
    match at {
        Some(i) => (s[..i].to_string(), Some(s[i + 1..].to_string())),
        None => (s.to_string(), None),
    }
}

fn is_tag(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn want(s: &str) -> Option<Want> {
    if let Some(r) = Range::parse(s) {
        return Some(Want::Range(r));
    }
    if is_tag(s) {
        return Some(Want::Tag(s.to_string()));
    }
    None
}

pub fn parse(spec: &str) -> Spec {
    let s = spec.trim();
    if let Some(rest) = s.strip_prefix("npm:") {
        let (name, r) = split_name_spec(rest);
        let r = r.unwrap_or_else(|| "*".to_string());
        return match want(&r) {
            Some(w) if !name.is_empty() => Spec::Registry { alias_of: Some(name), want: w },
            _ => Spec::Unsupported(s.to_string()),
        };
    }
    if let Some(rest) = s.strip_prefix("workspace:") {
        return Spec::Workspace(rest.trim().to_string());
    }
    let foreign = s.contains("://") || s.contains('/') || ["git+", "git:", "git@", "github:", "gitlab:", "bitbucket:", "file:", "link:", "workspace:", "catalog:"].iter().any(|p| s.starts_with(p));
    if foreign {
        return Spec::Unsupported(s.to_string());
    }
    match want(s) {
        Some(w) => Spec::Registry { alias_of: None, want: w },
        None => Spec::Unsupported(s.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_names() {
        assert_eq!(split_name_spec("left-pad"), ("left-pad".into(), None));
        assert_eq!(split_name_spec("left-pad@^1.2"), ("left-pad".into(), Some("^1.2".into())));
        assert_eq!(split_name_spec("@s/x"), ("@s/x".into(), None));
        assert_eq!(split_name_spec("@s/x@next"), ("@s/x".into(), Some("next".into())));
    }

    #[test]
    fn classifies_specs() {
        assert!(matches!(parse("^1.2.3"), Spec::Registry { alias_of: None, want: Want::Range(_) }));
        assert!(matches!(parse(""), Spec::Registry { want: Want::Range(_), .. }));
        assert!(matches!(parse("latest"), Spec::Registry { want: Want::Tag(_), .. }));
        match parse("npm:@s/real@^2") {
            Spec::Registry { alias_of: Some(n), want: Want::Range(_) } => assert_eq!(n, "@s/real"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(parse("github:user/repo"), Spec::Unsupported(_)));
        assert!(matches!(parse("user/repo"), Spec::Unsupported(_)));
        assert!(matches!(parse("https://x.example/p.tgz"), Spec::Unsupported(_)));
        assert!(matches!(parse("file:../p"), Spec::Unsupported(_)));
        assert!(matches!(parse("workspace:*"), Spec::Workspace(_)));
        assert!(matches!(parse("workspace:^"), Spec::Workspace(_)));
    }
}
