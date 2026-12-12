// Ported from JavaScriptCore assembler/AssemblerCommon.h, BSD-2-Clause, Copyright Apple Inc.

#[inline]
pub const fn is_int8(v: i64) -> bool {
    v == v as i8 as i64
}

#[inline]
pub const fn is_int16(v: i64) -> bool {
    v == v as i16 as i64
}

#[inline]
pub const fn is_int32(v: i64) -> bool {
    v == v as i32 as i64
}

#[inline]
pub const fn is_int(bits: u32, v: i64) -> bool {
    let shift = 64 - bits;
    ((v << shift) >> shift) == v
}

#[inline]
pub const fn can_sign_extend_8_32(v: i32) -> bool {
    v == v as i8 as i32
}

#[inline]
pub const fn is_int9(value: i32) -> bool {
    value == ((value << 23) >> 23)
}

#[inline]
pub const fn is_uint12(value: i64) -> bool {
    value & !0xfff == 0
}

#[inline]
pub const fn is_valid_scaled_uimm12(datasize: i32, offset: i32) -> bool {
    let max_pimm = 4095 * (datasize / 8);
    if offset < 0 || offset > max_pimm {
        return false;
    }
    offset & ((datasize / 8) - 1) == 0
}

#[inline]
pub const fn is_valid_signed_imm9(value: i32) -> bool {
    is_int9(value)
}

#[inline]
pub const fn is_valid_signed_imm7(value: i32, alignment_shift_amount: i32) -> bool {
    let disallowed_high_bits = 32 - 7;
    let shifted_value = value >> alignment_shift_amount;
    let fits = shifted_value == ((shifted_value << disallowed_high_bits) >> disallowed_high_bits);
    let aligned = value == (shifted_value << alignment_shift_amount);
    fits && aligned
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ARM64LogicalImmediate {
    value: i32,
}

impl ARM64LogicalImmediate {
    const INVALID: i32 = -1;

    pub fn create32(mut value: u32) -> Self {
        if value == 0 || !value == 0 {
            return Self::invalid();
        }
        if let Some(r) = Self::try_width(value as u64, 32) {
            return r;
        }
        if (value & 0xffff) != (value >> 16) {
            return Self::invalid();
        }
        value &= 0xffff;
        if let Some(r) = Self::try_width(value as u64, 16) {
            return r;
        }
        if (value & 0xff) != (value >> 8) {
            return Self::invalid();
        }
        value &= 0xff;
        if let Some(r) = Self::try_width(value as u64, 8) {
            return r;
        }
        if (value & 0xf) != (value >> 4) {
            return Self::invalid();
        }
        value &= 0xf;
        if let Some(r) = Self::try_width(value as u64, 4) {
            return r;
        }
        if (value & 0x3) != (value >> 2) {
            return Self::invalid();
        }
        value &= 0x3;
        if let Some(r) = Self::try_width(value as u64, 2) {
            return r;
        }
        Self::invalid()
    }

    pub fn create64(value: u64) -> Self {
        if value == 0 || !value == 0 {
            return Self::invalid();
        }
        if let Some(r) = Self::try_width(value, 64) {
            return r;
        }
        if value as u32 == (value >> 32) as u32 {
            return Self::create32(value as u32);
        }
        Self::invalid()
    }

    fn try_width(value: u64, width: u32) -> Option<Self> {
        let (ok, hsb, lsb, inverted) = Self::find_bit_range(value, width);
        if ok {
            Some(ARM64LogicalImmediate { value: Self::encode_logical_immediate(width, hsb, lsb, inverted) })
        } else {
            None
        }
    }

    const fn invalid() -> Self {
        ARM64LogicalImmediate { value: Self::INVALID }
    }

    pub fn value(&self) -> i32 {
        debug_assert!(self.is_valid());
        self.value
    }

    pub fn is_valid(&self) -> bool {
        self.value != Self::INVALID
    }

    pub fn is64bit(&self) -> bool {
        self.value & (1 << 12) != 0
    }

    fn mask(hsb: u32) -> u64 {
        u64::MAX >> (63 - hsb)
    }

    fn highest_set_bit(value: u64) -> u32 {
        63 - value.leading_zeros()
    }

    fn find_bit_range(mut value: u64, width: u32) -> (bool, u32, u32, bool) {
        let msb = 1u64 << (width - 1);
        let inverted = value & msb != 0;
        if inverted {
            value ^= Self::mask(width - 1);
        }
        let hsb = Self::highest_set_bit(value);
        value ^= Self::mask(hsb);
        if value == 0 {
            return (true, hsb, 0, inverted);
        }
        let mut lsb = Self::highest_set_bit(value);
        value ^= Self::mask(lsb);
        if value == 0 {
            lsb += 1;
            return (true, hsb, lsb, inverted);
        }
        (false, hsb, lsb, inverted)
    }

    fn encode_logical_immediate(width: u32, hsb: u32, lsb: u32, inverted: bool) -> i32 {
        let mut imm_n = 0;
        let mut imms: u32 = 0;
        let immr: u32;
        if width == 64 {
            imm_n = 1;
        } else {
            imms = 63 & !(width + width - 1);
        }
        if inverted {
            immr = (width - 1) - hsb;
            imms |= (width - ((hsb - lsb) + 1)) - 1;
        } else {
            immr = (width - lsb) & (width - 1);
            imms |= hsb - lsb;
        }
        (imm_n << 12 | immr << 6 | imms) as i32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ARM64FPImmediate {
    value: Option<u8>,
}

impl ARM64FPImmediate {
    pub fn create64(value: u64) -> Self {
        let mut result = 0u8;
        for i in 0..8 {
            let slice = (value >> (8 * i)) as u8;
            if slice == 0 {
                continue;
            }
            if slice == u8::MAX {
                result |= 1 << i;
                continue;
            }
            return ARM64FPImmediate { value: None };
        }
        ARM64FPImmediate { value: Some(result) }
    }

    pub fn is_valid(&self) -> bool {
        self.value.is_some()
    }

    pub fn value(&self) -> u8 {
        self.value.unwrap()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct X86ContiguousBitPattern32 {
    pub left_shift: u8,
    pub right_shift: u8,
}

impl X86ContiguousBitPattern32 {
    pub fn create(value: u32) -> Option<Self> {
        if value == 0 || value == u32::MAX {
            return None;
        }
        let tz = value.trailing_zeros();
        let shifted = value >> tz;
        if shifted & shifted.wrapping_add(1) != 0 {
            return None;
        }
        let ones = 32 - shifted.leading_zeros();
        Some(X86ContiguousBitPattern32 { left_shift: (32 - ones) as u8, right_shift: value.leading_zeros() as u8 })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct X86ContiguousBitPattern64 {
    pub left_shift: u8,
    pub right_shift: u8,
}

impl X86ContiguousBitPattern64 {
    pub fn create(value: u64) -> Option<Self> {
        if value == 0 || value == u64::MAX {
            return None;
        }
        let tz = value.trailing_zeros();
        let shifted = value >> tz;
        if shifted & shifted.wrapping_add(1) != 0 {
            return None;
        }
        let ones = 64 - shifted.leading_zeros();
        Some(X86ContiguousBitPattern64 { left_shift: (64 - ones) as u8, right_shift: value.leading_zeros() as u8 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_immediates() {
        assert!(!ARM64LogicalImmediate::create32(0).is_valid());
        assert!(!ARM64LogicalImmediate::create32(u32::MAX).is_valid());
        assert_eq!(ARM64LogicalImmediate::create32(0xff).value(), 0x007);
        assert_eq!(ARM64LogicalImmediate::create64(0xff).value(), 0x1007);
        assert_eq!(ARM64LogicalImmediate::create32(0x5555_5555).value(), 0x03c);
        assert_eq!(ARM64LogicalImmediate::create64(0xffff_ffff_0000_0000).value(), 0x181f);
        assert!(!ARM64LogicalImmediate::create32(0x1234).is_valid());
    }

    #[test]
    fn helpers() {
        assert!(is_valid_scaled_uimm12(64, 32760));
        assert!(!is_valid_scaled_uimm12(64, 32761));
        assert!(is_valid_signed_imm9(-256));
        assert!(!is_valid_signed_imm9(256));
        assert!(is_valid_signed_imm7(-512, 3));
        assert!(!is_valid_signed_imm7(4, 3));
        assert_eq!(X86ContiguousBitPattern64::create(0x0ff0), Some(X86ContiguousBitPattern64 { left_shift: 56, right_shift: 52 }));
    }
}
