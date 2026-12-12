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
    pub late_paths_without_frame: Vec<bool>,
    pub block_labels: Vec<Option<Rc<Cell<Label>>>>,
    pub current_block: Option<BlockId>,
    pub index_in_block: usize,
    pub frame_is_set_up: bool,
    pub frame_ranges: Vec<crate::code::FrameRange>,
}

impl GenerationContext {
    pub fn new(code: &Code) -> Self {
        GenerationContext {
            code: code as *const Code,
            late_paths: Vec::new(),
            late_paths_without_frame: Vec::new(),
            block_labels: Vec::new(),
            current_block: None,
            index_in_block: usize::MAX,
            frame_is_set_up: false,
            frame_ranges: Vec::new(),
        }
    }

    pub fn code<'a>(&self) -> &'a Code {
        unsafe { &*self.code }
    }

    pub fn add_late_path(&mut self, origin: Origin, f: impl FnOnce(&mut dyn MacroAssembler, &mut GenerationContext) + 'static) {
        self.late_paths.push((origin, Some(Box::new(f))));
    }

    pub fn set_frame_is_set_up(&mut self, jit: &mut dyn MacroAssembler, is_set_up: bool) {
        if self.frame_is_set_up == is_set_up {
            return;
        }
        self.frame_is_set_up = is_set_up;
        let label = jit.label_ignoring_watchpoints();
        if is_set_up {
            self.frame_ranges.push(crate::code::FrameRange { begin: label, end: Label::default() });
        } else {
            self.frame_ranges.last_mut().unwrap().end = label;
        }
    }
}
