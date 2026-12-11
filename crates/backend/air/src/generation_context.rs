// Ported from JavaScriptCore b3/air/AirGenerationContext.h, BSD-2-Clause, Copyright Apple Inc.

use crate::basic_block::BlockId;
use crate::code::Code;
use crate::inst::Origin;
use crate::masm::{Label, MacroAssembler};
use std::cell::Cell;
use std::rc::Rc;

pub type LatePath = Box<dyn FnOnce(&mut dyn MacroAssembler, &mut GenerationContext)>;

pub struct GenerationContext {
    code: *const Code,
    pub late_paths: Vec<(Origin, Option<LatePath>)>,
    pub block_labels: Vec<Option<Rc<Cell<Label>>>>,
    pub current_block: Option<BlockId>,
    pub index_in_block: usize,
}

impl GenerationContext {
    pub fn new(code: &Code) -> Self {
        GenerationContext {
            code: code as *const Code,
            late_paths: Vec::new(),
            block_labels: Vec::new(),
            current_block: None,
            index_in_block: usize::MAX,
        }
    }

    pub fn code<'a>(&self) -> &'a Code {
        unsafe { &*self.code }
    }

    pub fn add_late_path(&mut self, origin: Origin, f: impl FnOnce(&mut dyn MacroAssembler, &mut GenerationContext) + 'static) {
        self.late_paths.push((origin, Some(Box::new(f))));
    }
}
