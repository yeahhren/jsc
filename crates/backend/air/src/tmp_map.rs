// Ported from JavaScriptCore b3/air/AirTmpMap.h, BSD-2-Clause, Copyright Apple Inc.

use crate::code::Code;
use crate::tmp::Tmp;
use crate::width::{Bank, FP, GP};

#[derive(Clone, Debug, Default)]
pub struct TmpMap<Value> {
    gp: Vec<Value>,
    fp: Vec<Value>,
}

impl<Value: Clone> TmpMap<Value> {
    pub fn new(code: &Code, value: Value) -> TmpMap<Value> {
        TmpMap {
            gp: vec![value.clone(); Tmp::absolute_index_end(code.num_tmps(GP), GP) as usize],
            fp: vec![value; Tmp::absolute_index_end(code.num_tmps(FP), FP) as usize],
        }
    }

    pub fn resize(&mut self, code: &Code, value: Value) {
        self.gp.resize(Tmp::absolute_index_end(code.num_tmps(GP), GP) as usize, value.clone());
        self.fp.resize(Tmp::absolute_index_end(code.num_tmps(FP), FP) as usize, value);
    }
}

impl<Value: Clone + Default> TmpMap<Value> {
    pub fn with_default(code: &Code) -> TmpMap<Value> {
        Self::new(code, Value::default())
    }

    pub fn resize_default(&mut self, code: &Code) {
        self.resize(code, Value::default());
    }

    pub fn append(&mut self, tmp: Tmp, value: Value) {
        let vector = if tmp.is_gp() { &mut self.gp } else { &mut self.fp };
        let index = tmp.absolute_index() as usize;
        if index >= vector.len() {
            vector.resize(index + 1, Value::default());
        }
        vector[index] = value;
    }
}

impl<Value> TmpMap<Value> {
    pub fn get(&self, tmp: Tmp) -> &Value {
        if tmp.is_gp() {
            return &self.gp[tmp.absolute_index() as usize];
        }
        &self.fp[tmp.absolute_index() as usize]
    }

    pub fn get_mut(&mut self, tmp: Tmp) -> &mut Value {
        if tmp.is_gp() {
            return &mut self.gp[tmp.absolute_index() as usize];
        }
        &mut self.fp[tmp.absolute_index() as usize]
    }

    pub fn get_bank(&self, bank: Bank, tmp: Tmp) -> &Value {
        debug_assert!(bank == tmp.bank());
        match bank {
            GP => &self.gp[tmp.absolute_index() as usize],
            FP => &self.fp[tmp.absolute_index() as usize],
        }
    }

    pub fn get_bank_mut(&mut self, bank: Bank, tmp: Tmp) -> &mut Value {
        debug_assert!(bank == tmp.bank());
        match bank {
            GP => &mut self.gp[tmp.absolute_index() as usize],
            FP => &mut self.fp[tmp.absolute_index() as usize],
        }
    }

    pub fn for_each_value(&mut self, mut func: impl FnMut(&mut Value)) {
        for v in self.gp.iter_mut() {
            func(v);
        }
        for v in self.fp.iter_mut() {
            func(v);
        }
    }
}

impl<Value> std::ops::Index<Tmp> for TmpMap<Value> {
    type Output = Value;
    fn index(&self, tmp: Tmp) -> &Value {
        self.get(tmp)
    }
}

impl<Value> std::ops::IndexMut<Tmp> for TmpMap<Value> {
    fn index_mut(&mut self, tmp: Tmp) -> &mut Value {
        self.get_mut(tmp)
    }
}
