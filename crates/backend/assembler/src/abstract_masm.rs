// Ported from JavaScriptCore assembler/AbstractMacroAssembler.h, BSD-2-Clause, Copyright Apple Inc.

use crate::buffer::AssemblerLabel;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Scale {
    TimesOne = 0,
    TimesTwo = 1,
    TimesFour = 2,
    TimesEight = 3,
}

impl Scale {
    pub const SCALE_PTR: Scale = Scale::TimesEight;

    pub const fn from_log2(log2: u32) -> Scale {
        match log2 {
            0 => Scale::TimesOne,
            1 => Scale::TimesTwo,
            2 => Scale::TimesFour,
            _ => Scale::TimesEight,
        }
    }

    pub const fn log2(self) -> u32 {
        self as u32
    }
}

pub const fn time_scale_for_width(bits: u32) -> Scale {
    match bits {
        8 => Scale::TimesOne,
        16 => Scale::TimesTwo,
        32 => Scale::TimesFour,
        _ => Scale::TimesEight,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Extend {
    ZExt32,
    SExt32,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Address<R> {
    pub base: R,
    pub offset: i32,
}

impl<R: Copy> Address<R> {
    pub const fn new(base: R, offset: i32) -> Self {
        Address { base, offset }
    }

    pub fn with_offset(&self, additional: i32) -> Self {
        Address { base: self.base, offset: self.offset + additional }
    }

    pub fn with_swapped_register(&self, left: R, right: R) -> Self
    where
        R: PartialEq,
    {
        Address { base: swapped(self.base, left, right), offset: self.offset }
    }

    pub fn indexed_by(&self, index: R, scale: Scale) -> BaseIndex<R> {
        BaseIndex { base: self.base, index, scale, offset: self.offset, extend: Extend::None }
    }
}

fn swapped<R: PartialEq + Copy>(r: R, left: R, right: R) -> R {
    if r == left {
        right
    } else if r == right {
        left
    } else {
        r
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExtendedAddress<R> {
    pub base: R,
    pub offset: isize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BaseIndex<R> {
    pub base: R,
    pub index: R,
    pub scale: Scale,
    pub offset: i32,
    pub extend: Extend,
}

impl<R: Copy> BaseIndex<R> {
    pub const fn new(base: R, index: R, scale: Scale, offset: i32) -> Self {
        BaseIndex { base, index, scale, offset, extend: Extend::None }
    }

    pub const fn new_extended(base: R, index: R, scale: Scale, offset: i32, extend: Extend) -> Self {
        BaseIndex { base, index, scale, offset, extend }
    }

    pub fn with_offset(&self, additional: i32) -> Self {
        BaseIndex { offset: self.offset + additional, ..*self }
    }

    pub fn with_swapped_register(&self, left: R, right: R) -> Self
    where
        R: PartialEq,
    {
        BaseIndex { base: swapped(self.base, left, right), index: swapped(self.index, left, right), ..*self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PreIndexAddress<R> {
    pub base: R,
    pub index: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PostIndexAddress<R> {
    pub base: R,
    pub index: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AbsoluteAddress {
    pub ptr: usize,
}

impl AbsoluteAddress {
    pub const fn new(ptr: usize) -> Self {
        AbsoluteAddress { ptr }
    }

    pub fn from_ptr<T>(ptr: *const T) -> Self {
        AbsoluteAddress { ptr: ptr as usize }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct TrustedImm32(pub i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct TrustedImm64(pub i64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct TrustedImmPtr(pub usize);

pub type Imm32 = TrustedImm32;
pub type Imm64 = TrustedImm64;
pub type ImmPtr = TrustedImmPtr;

impl TrustedImm32 {
    pub const fn m_value(self) -> i32 {
        self.0
    }
}

impl TrustedImm64 {
    pub const fn m_value(self) -> i64 {
        self.0
    }
}

impl TrustedImmPtr {
    pub const fn null() -> Self {
        TrustedImmPtr(0)
    }

    pub fn from_ptr<T>(p: *const T) -> Self {
        TrustedImmPtr(p as usize)
    }

    pub const fn as_intptr(self) -> isize {
        self.0 as isize
    }

    pub const fn as_imm64(self) -> TrustedImm64 {
        TrustedImm64(self.0 as i64)
    }
}

impl From<TrustedImm32> for TrustedImm64 {
    fn from(v: TrustedImm32) -> Self {
        TrustedImm64(v.0 as i64)
    }
}

impl From<TrustedImmPtr> for TrustedImm64 {
    fn from(v: TrustedImmPtr) -> Self {
        TrustedImm64(v.0 as i64)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Label {
    pub label: AssemblerLabel,
}

impl Label {
    pub const fn from_assembler_label(label: AssemblerLabel) -> Self {
        Label { label }
    }

    pub fn is_set(&self) -> bool {
        self.label.is_set()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct ConvertibleLoadLabel {
    pub label: AssemblerLabel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct DataLabelPtr {
    pub label: AssemblerLabel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct DataLabel32 {
    pub label: AssemblerLabel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct DataLabelCompact {
    pub label: AssemblerLabel,
}

impl DataLabelPtr {
    pub fn is_set(&self) -> bool {
        self.label.is_set()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Call {
    pub label: AssemblerLabel,
    pub flags: u8,
}

impl Call {
    pub const NONE: u8 = 0;
    pub const LINKABLE: u8 = 1;
    pub const NEAR: u8 = 2;
    pub const TAIL: u8 = 4;
    pub const LINKABLE_NEAR: u8 = 3;
    pub const LINKABLE_NEAR_TAIL: u8 = 7;

    pub const fn new(label: AssemblerLabel, flags: u8) -> Self {
        Call { label, flags }
    }

    pub fn is_flag_set(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    pub fn from_tail_jump(jump: Jump) -> Call {
        Call { label: jump.label, flags: Self::LINKABLE }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Jump {
    pub label: AssemblerLabel,
    pub jump_type: u8,
    pub condition: u8,
    pub is_64bit: bool,
    pub bit_number: u8,
    pub compare_register: u8,
}

pub trait JumpLinker {
    fn link_jump_to(&mut self, jump: &Jump, to: AssemblerLabel);
    fn current_label(&mut self) -> Label;
}

impl Jump {
    pub const fn new(label: AssemblerLabel) -> Self {
        Jump { label, jump_type: 0, condition: 0, is_64bit: false, bit_number: 0, compare_register: 0 }
    }

    pub const fn with_type(label: AssemblerLabel, jump_type: u8, condition: u8) -> Self {
        Jump { label, jump_type, condition, is_64bit: false, bit_number: 0, compare_register: 0 }
    }

    pub fn label(&self) -> Label {
        Label { label: self.label }
    }

    pub fn is_set(&self) -> bool {
        self.label.is_set()
    }

    pub fn link<M: JumpLinker + ?Sized>(&self, masm: &mut M) {
        let here = masm.current_label();
        masm.link_jump_to(self, here.label);
    }

    pub fn link_to<M: JumpLinker + ?Sized>(&self, label: Label, masm: &mut M) {
        masm.link_jump_to(self, label.label);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct PatchableJump {
    pub jump: Jump,
}

impl PatchableJump {
    pub fn new(jump: Jump) -> Self {
        PatchableJump { jump }
    }

    pub fn label(&self) -> Label {
        self.jump.label()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct JumpList {
    jumps: Vec<Jump>,
}

impl JumpList {
    pub fn new() -> Self {
        JumpList { jumps: Vec::new() }
    }

    pub fn from_jump(jump: Jump) -> Self {
        let mut l = JumpList::new();
        l.append(jump);
        l
    }

    pub fn link<M: JumpLinker + ?Sized>(&self, masm: &mut M) {
        if self.jumps.is_empty() {
            return;
        }
        let here = masm.current_label();
        for j in &self.jumps {
            masm.link_jump_to(j, here.label);
        }
    }

    pub fn link_to<M: JumpLinker + ?Sized>(&self, label: Label, masm: &mut M) {
        for j in &self.jumps {
            masm.link_jump_to(j, label.label);
        }
    }

    pub fn append(&mut self, jump: Jump) {
        if jump.is_set() {
            self.jumps.push(jump);
        }
    }

    pub fn append_list(&mut self, other: &JumpList) {
        self.jumps.extend(other.jumps.iter().copied());
    }

    pub fn is_empty(&self) -> bool {
        self.jumps.is_empty()
    }

    pub fn clear(&mut self) {
        self.jumps.clear();
    }

    pub fn jumps(&self) -> &[Jump] {
        &self.jumps
    }
}

impl From<Jump> for JumpList {
    fn from(j: Jump) -> Self {
        JumpList::from_jump(j)
    }
}
