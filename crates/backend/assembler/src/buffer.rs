// Ported from JavaScriptCore assembler/AssemblerBuffer.h, BSD-2-Clause, Copyright Apple Inc.

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AssemblerLabel {
    offset: u32,
}

impl Default for AssemblerLabel {
    fn default() -> Self {
        AssemblerLabel { offset: u32::MAX }
    }
}

impl AssemblerLabel {
    pub const fn new(offset: u32) -> Self {
        AssemblerLabel { offset }
    }

    pub const fn unset() -> Self {
        AssemblerLabel { offset: u32::MAX }
    }

    pub fn is_set(&self) -> bool {
        self.offset != u32::MAX
    }

    pub fn offset(&self) -> u32 {
        self.offset
    }

    pub fn label_at_offset(&self, offset: i32) -> AssemblerLabel {
        AssemblerLabel::new((self.offset as i64 + offset as i64) as u32)
    }
}

#[derive(Clone, Default, Debug)]
pub struct AssemblerBuffer {
    storage: Vec<u8>,
}

impl AssemblerBuffer {
    pub fn new() -> Self {
        AssemblerBuffer { storage: Vec::with_capacity(128) }
    }

    pub fn is_available(&self, space: usize) -> bool {
        self.storage.capacity() - self.storage.len() >= space
    }

    pub fn ensure_space(&mut self, space: usize) {
        self.storage.reserve(space);
    }

    pub fn is_aligned(&self, alignment: usize) -> bool {
        self.storage.len() & (alignment - 1) == 0
    }

    #[inline]
    pub fn put_byte_unchecked(&mut self, value: i32) {
        self.storage.push(value as u8);
    }

    #[inline]
    pub fn put_byte(&mut self, value: i32) {
        self.storage.push(value as u8);
    }

    #[inline]
    pub fn put_short_unchecked(&mut self, value: i32) {
        self.storage.extend_from_slice(&(value as i16).to_le_bytes());
    }

    #[inline]
    pub fn put_short(&mut self, value: i32) {
        self.put_short_unchecked(value);
    }

    #[inline]
    pub fn put_int_unchecked(&mut self, value: i32) {
        self.storage.extend_from_slice(&value.to_le_bytes());
    }

    #[inline]
    pub fn put_int(&mut self, value: i32) {
        self.put_int_unchecked(value);
    }

    #[inline]
    pub fn put_int64_unchecked(&mut self, value: i64) {
        self.storage.extend_from_slice(&value.to_le_bytes());
    }

    #[inline]
    pub fn put_int64(&mut self, value: i64) {
        self.put_int64_unchecked(value);
    }

    #[inline]
    pub fn put_integral_u32(&mut self, value: u32) {
        self.storage.extend_from_slice(&value.to_le_bytes());
    }

    pub fn code_size(&self) -> usize {
        self.storage.len()
    }

    pub fn set_code_size(&mut self, size: usize) {
        self.storage.truncate(size);
    }

    pub fn label(&self) -> AssemblerLabel {
        AssemblerLabel::new(self.storage.len() as u32)
    }

    pub fn debug_offset(&self) -> u32 {
        self.storage.len() as u32
    }

    pub fn data(&self) -> &[u8] {
        &self.storage
    }

    pub fn data_mut(&mut self) -> &mut [u8] {
        &mut self.storage
    }

    pub fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.storage)
    }

    pub fn read_u32(&self, offset: usize) -> u32 {
        u32::from_le_bytes(self.storage[offset..offset + 4].try_into().unwrap())
    }

    pub fn write_u32(&mut self, offset: usize, value: u32) {
        self.storage[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    pub fn read_i32(&self, offset: usize) -> i32 {
        self.read_u32(offset) as i32
    }

    pub fn write_i32(&mut self, offset: usize, value: i32) {
        self.write_u32(offset, value as u32);
    }
}
