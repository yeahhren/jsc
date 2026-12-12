// Ported from JavaScriptCore b3/air/AirTmpSet.h, BSD-2-Clause, Copyright Apple Inc.

use crate::cfg::BitVector;
use crate::tmp::Tmp;
use crate::width::{FP, GP};

#[derive(Clone, Debug, Default)]
pub struct TmpSet {
    gp: BitVector,
    fp: BitVector,
}

impl TmpSet {
    pub fn new() -> TmpSet {
        TmpSet::default()
    }

    pub fn add(&mut self, tmp: Tmp) -> bool {
        if tmp.is_gp() {
            return self.gp.add(tmp.absolute_index() as usize);
        }
        self.fp.add(tmp.absolute_index() as usize)
    }

    pub fn remove(&mut self, tmp: Tmp) -> bool {
        if tmp.is_gp() {
            return self.gp.remove(tmp.absolute_index() as usize);
        }
        self.fp.remove(tmp.absolute_index() as usize)
    }

    pub fn contains(&self, tmp: Tmp) -> bool {
        if tmp.is_gp() {
            return self.gp.contains(tmp.absolute_index() as usize);
        }
        self.fp.contains(tmp.absolute_index() as usize)
    }

    pub fn size(&self) -> usize {
        self.gp.bit_count() + self.fp.bit_count()
    }

    pub fn is_empty(&self) -> bool {
        self.size() == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = Tmp> + '_ {
        self.gp
            .iter()
            .map(|i| Tmp::tmp_for_absolute_index(GP, i as u32))
            .chain(self.fp.iter().map(|i| Tmp::tmp_for_absolute_index(FP, i as u32)))
    }
}
