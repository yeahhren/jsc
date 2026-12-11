// Ported from JavaScriptCore b3/air/AirFrameLayout.h and AirFrameLayout.cpp, BSD-2-Clause, Copyright Oven, Inc.

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum SlotArea {
    #[default]
    BelowFrameRecord,
    AboveFrameRecord,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum CalleeSaveForm {
    #[default]
    Stored,
    PushedAtFrameBottom,
    PushedBelowFrameRecord,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum FrameCoverage {
    NoPath,
    SomePaths,
    EveryPathNeedsFrame,
    #[default]
    EveryPathBecauseShrinkWrappingIsOff,
    EveryPathBecauseOfSeveralEntrypoints,
    EveryPathBecauseFrameIsLarge,
}

#[derive(Clone, Debug)]
pub struct FrameLayout {
    pub is_planned: bool,
    pub has_frame: bool,
    pub has_frame_record: bool,
    pub coverage: FrameCoverage,
    pub slot_area: SlotArea,
    pub callee_save_form: CalleeSaveForm,
    pub bytes_above_frame_record: u32,
    pub number_of_saves_clobbered_at_suspensions: u32,
    pub bytes_dead_at_suspensions: u32,
    pub number_of_frame_setups: u32,
    pub number_of_frame_teardowns: u32,
    pub number_of_spills_pushed_at_frame_setup: u32,
    pub number_of_reloads_popped_at_frame_teardown: u32,
}

impl Default for FrameLayout {
    fn default() -> Self {
        FrameLayout {
            is_planned: false,
            has_frame: true,
            has_frame_record: true,
            coverage: FrameCoverage::EveryPathBecauseShrinkWrappingIsOff,
            slot_area: SlotArea::BelowFrameRecord,
            callee_save_form: CalleeSaveForm::Stored,
            bytes_above_frame_record: 0,
            number_of_saves_clobbered_at_suspensions: 0,
            bytes_dead_at_suspensions: 0,
            number_of_frame_setups: 0,
            number_of_frame_teardowns: 0,
            number_of_spills_pushed_at_frame_setup: 0,
            number_of_reloads_popped_at_frame_teardown: 0,
        }
    }
}

impl std::fmt::Display for FrameLayout {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if !self.is_planned {
            return write!(out, "upstream's");
        }
        let mut parts: Vec<String> = vec![format!("{:?}", self.coverage)];
        if self.has_frame && !self.has_frame_record {
            parts.push("no frame record".to_string());
        }
        if self.slot_area == SlotArea::AboveFrameRecord {
            parts.push(format!("slots above frame record: {} bytes", self.bytes_above_frame_record));
        }
        match self.callee_save_form {
            CalleeSaveForm::Stored => {}
            CalleeSaveForm::PushedAtFrameBottom => parts.push("PushedAtFrameBottom".to_string()),
            CalleeSaveForm::PushedBelowFrameRecord => parts.push("PushedBelowFrameRecord".to_string()),
        }
        if self.number_of_saves_clobbered_at_suspensions != 0 {
            parts.push(format!("saves clobbered at suspensions: {}", self.number_of_saves_clobbered_at_suspensions));
        }
        if self.number_of_frame_setups != 0 {
            parts.push(format!("setups: {}", self.number_of_frame_setups));
        }
        if self.number_of_frame_teardowns != 0 {
            parts.push(format!("teardowns: {}", self.number_of_frame_teardowns));
        }
        if self.number_of_spills_pushed_at_frame_setup != 0 {
            parts.push(format!("spills pushed at setup: {}", self.number_of_spills_pushed_at_frame_setup));
        }
        if self.number_of_reloads_popped_at_frame_teardown != 0 {
            parts.push(format!("reloads popped at teardown: {}", self.number_of_reloads_popped_at_frame_teardown));
        }
        write!(out, "{}", parts.join(", "))
    }
}
