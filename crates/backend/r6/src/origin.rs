// Ported from JavaScriptCore b3/B3Origin.h, B3Origin.cpp, BSD-2-Clause, Copyright Apple Inc.

use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Origin(pub u64);

impl Origin {
    pub fn new(data: u64) -> Origin {
        Origin(data)
    }
    pub fn is_set(self) -> bool {
        self.0 != 0
    }
    pub fn data(self) -> u64 {
        self.0
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Origin({:#x})", self.0)
    }
}
