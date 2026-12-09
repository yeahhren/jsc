use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use sha2::Digest;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Algo {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Algo {
    pub fn name(self) -> &'static str {
        match self {
            Algo::Sha1 => "sha1",
            Algo::Sha256 => "sha256",
            Algo::Sha384 => "sha384",
            Algo::Sha512 => "sha512",
        }
    }

    fn parse(s: &str) -> Option<Algo> {
        Some(match s {
            "sha1" => Algo::Sha1,
            "sha256" => Algo::Sha256,
            "sha384" => Algo::Sha384,
            "sha512" => Algo::Sha512,
            _ => return None,
        })
    }

    fn len(self) -> usize {
        match self {
            Algo::Sha1 => 20,
            Algo::Sha256 => 32,
            Algo::Sha384 => 48,
            Algo::Sha512 => 64,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Integrity {
    pub algo: Algo,
    pub digest: Vec<u8>,
}

impl Integrity {
    pub fn parse(text: &str) -> Option<Integrity> {
        let mut best: Option<Integrity> = None;
        for tok in text.split_whitespace() {
            let tok = tok.split('?').next().unwrap_or(tok);
            let Some((a, b)) = tok.split_once('-') else { continue };
            let Some(algo) = Algo::parse(a) else { continue };
            let Ok(digest) = STANDARD.decode(b) else { continue };
            if digest.len() != algo.len() {
                continue;
            }
            if best.as_ref().map_or(true, |x| algo > x.algo) {
                best = Some(Integrity { algo, digest });
            }
        }
        best
    }

    pub fn from_shasum(hex: &str) -> Option<Integrity> {
        let hex = hex.trim();
        if hex.len() != 40 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let digest = (0..20).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)).collect::<Result<Vec<_>, _>>().ok()?;
        Some(Integrity { algo: Algo::Sha1, digest })
    }

    pub fn hex(&self) -> String {
        self.digest.iter().map(|b| format!("{b:02x}")).collect()
    }
}

impl std::fmt::Display for Integrity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}-{}", self.algo.name(), STANDARD.encode(&self.digest))
    }
}

pub enum Hasher {
    Sha1(sha1::Sha1),
    Sha256(sha2::Sha256),
    Sha384(sha2::Sha384),
    Sha512(sha2::Sha512),
}

impl Hasher {
    pub fn new(algo: Algo) -> Hasher {
        match algo {
            Algo::Sha1 => Hasher::Sha1(Default::default()),
            Algo::Sha256 => Hasher::Sha256(Default::default()),
            Algo::Sha384 => Hasher::Sha384(Default::default()),
            Algo::Sha512 => Hasher::Sha512(Default::default()),
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        match self {
            Hasher::Sha1(h) => h.update(data),
            Hasher::Sha256(h) => h.update(data),
            Hasher::Sha384(h) => h.update(data),
            Hasher::Sha512(h) => h.update(data),
        }
    }

    pub fn finish(self) -> Integrity {
        match self {
            Hasher::Sha1(h) => Integrity { algo: Algo::Sha1, digest: h.finalize().to_vec() },
            Hasher::Sha256(h) => Integrity { algo: Algo::Sha256, digest: h.finalize().to_vec() },
            Hasher::Sha384(h) => Integrity { algo: Algo::Sha384, digest: h.finalize().to_vec() },
            Hasher::Sha512(h) => Integrity { algo: Algo::Sha512, digest: h.finalize().to_vec() },
        }
    }
}

pub fn digest_of(algo: Algo, data: &[u8]) -> Integrity {
    let mut h = Hasher::new(algo);
    h.update(data);
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_sha512() {
        let i = digest_of(Algo::Sha512, b"hello");
        let text = i.to_string();
        assert!(text.starts_with("sha512-"));
        assert_eq!(Integrity::parse(&text).unwrap(), i);
    }

    #[test]
    fn picks_strongest_of_several() {
        let a = digest_of(Algo::Sha1, b"x").to_string();
        let b = digest_of(Algo::Sha512, b"x").to_string();
        let parsed = Integrity::parse(&format!("{a} {b}")).unwrap();
        assert_eq!(parsed.algo, Algo::Sha512);
    }

    #[test]
    fn parses_shasum_hex() {
        let want = digest_of(Algo::Sha1, b"abc");
        let got = Integrity::from_shasum(&want.hex()).unwrap();
        assert_eq!(got, want);
        assert_eq!(want.hex(), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert!(Integrity::from_shasum("zz").is_none());
    }

    #[test]
    fn rejects_wrong_length_digests() {
        assert!(Integrity::parse("sha512-AAAA").is_none());
        assert!(Integrity::parse("md5-AAAA").is_none());
    }
}
