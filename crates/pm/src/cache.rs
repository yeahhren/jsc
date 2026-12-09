use crate::integrity::Integrity;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Cache {
    root: PathBuf,
}

impl Cache {
    pub fn new(root: &Path) -> Cache {
        Cache { root: root.join("pm") }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn tarball_path(&self, i: &Integrity) -> PathBuf {
        let hex = i.hex();
        self.root.join("content").join(i.algo.name()).join(&hex[..2]).join(format!("{}.tgz", &hex[2..]))
    }

    pub fn temp_dir(&self) -> PathBuf {
        self.root.join("tmp")
    }

    pub fn packument_path(&self, name: &str) -> PathBuf {
        self.root.join("packuments").join(format!("{}.json", name.replace('/', "%2f")))
    }

    pub fn etag_path(&self, name: &str) -> PathBuf {
        self.root.join("packuments").join(format!("{}.etag", name.replace('/', "%2f")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integrity::{digest_of, Algo};

    #[test]
    fn content_addressing_is_stable_and_sharded() {
        let c = Cache::new(Path::new("cache"));
        let i = digest_of(Algo::Sha512, b"x");
        let p = c.tarball_path(&i);
        assert_eq!(p, c.tarball_path(&i));
        let s = p.to_string_lossy().replace('\\', "/");
        assert!(s.contains("/content/sha512/"));
        assert!(s.ends_with(".tgz"));
        assert_eq!(p.parent().unwrap().file_name().unwrap().to_string_lossy(), i.hex()[..2]);
    }

    #[test]
    fn scoped_names_do_not_nest() {
        let c = Cache::new(Path::new("cache"));
        let p = c.packument_path("@a/b");
        assert_eq!(p.file_name().unwrap().to_string_lossy(), "@a%2fb.json");
    }
}
