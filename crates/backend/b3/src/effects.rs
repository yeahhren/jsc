// Ported from JavaScriptCore b3/B3Effects.h, B3Effects.cpp, BSD-2-Clause, Copyright Apple Inc.

use crate::heap::{HeapRange, HeapSet};
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Mutability {
    #[default]
    Mutable,
    Immutable,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Effects {
    pub terminal: bool,
    pub exits_sideways: bool,
    pub control_dependent: bool,
    pub reads_mutability: Mutability,
    pub writes_local_state: bool,
    pub reads_local_state: bool,
    pub reads_pinned: bool,
    pub writes_pinned: bool,
    pub fence: bool,
    pub writes: HeapSet,
    pub reads: HeapSet,
}

impl Effects {
    pub fn none() -> Effects {
        Effects::default()
    }
    pub fn for_call() -> Effects {
        Effects {
            exits_sideways: true,
            control_dependent: true,
            writes: HeapSet::top(),
            reads: HeapSet::top(),
            reads_pinned: true,
            writes_pinned: true,
            fence: true,
            ..Effects::default()
        }
    }
    pub fn for_check() -> Effects {
        Effects { exits_sideways: true, reads: HeapSet::top(), ..Effects::default() }
    }
    pub fn is_write(&self) -> bool {
        self.writes_local_state || self.writes.is_set() || self.writes_pinned || self.fence
    }
    pub fn is_trap_barrier(&self) -> bool {
        self.exits_sideways || self.is_write()
    }
    pub fn must_execute(&self) -> bool {
        self.terminal || self.is_trap_barrier()
    }
    pub fn interferes(&self, other: &Effects) -> bool {
        fn with_terminal(t: &Effects, o: &Effects) -> bool {
            t.terminal && (o.terminal || o.control_dependent || o.writes_local_state || o.writes.is_set() || o.writes_pinned)
        }
        fn with_exit_sideways(e: &Effects, o: &Effects) -> bool {
            e.exits_sideways && (o.control_dependent || o.writes.is_set() || o.writes_pinned)
        }
        fn with_writes_local_state(w: &Effects, o: &Effects) -> bool {
            w.writes_local_state && (o.writes_local_state || o.reads_local_state)
        }
        fn with_writes_pinned(w: &Effects, o: &Effects) -> bool {
            w.writes_pinned && (o.writes_pinned || o.reads_pinned)
        }
        with_terminal(self, other)
            || with_terminal(other, self)
            || with_exit_sideways(self, other)
            || with_exit_sideways(other, self)
            || with_writes_local_state(self, other)
            || with_writes_local_state(other, self)
            || with_writes_pinned(self, other)
            || with_writes_pinned(other, self)
            || self.writes.overlaps(&other.writes)
            || self.writes.overlaps(&other.reads)
            || self.reads.overlaps(&other.writes)
            || (self.fence && other.fence)
    }
    pub fn set_reads(&mut self, range: HeapRange) {
        self.reads = HeapSet::from(range);
    }
    pub fn set_writes(&mut self, range: HeapRange) {
        self.writes = HeapSet::from(range);
    }
}

impl fmt::Display for Effects {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts: Vec<String> = Vec::new();
        if self.terminal {
            parts.push("Terminal".into());
        }
        if self.exits_sideways {
            parts.push("ExitsSideways".into());
        }
        if self.control_dependent {
            parts.push("ControlDependent".into());
        }
        if self.reads_mutability == Mutability::Immutable {
            parts.push("ReadsImmutable".into());
        }
        if self.writes_local_state {
            parts.push("WritesLocalState".into());
        }
        if self.reads_local_state {
            parts.push("ReadsLocalState".into());
        }
        if self.reads_pinned {
            parts.push("ReadsPinned".into());
        }
        if self.writes_pinned {
            parts.push("WritesPinned".into());
        }
        if self.fence {
            parts.push("Fence".into());
        }
        if self.writes.is_set() {
            parts.push(format!("Writes:{}", self.writes));
        }
        if self.reads.is_set() {
            parts.push(format!("Reads:{}", self.reads));
        }
        write!(f, "{}", parts.join("|"))
    }
}
