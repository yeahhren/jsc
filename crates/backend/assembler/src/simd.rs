// Ported from JavaScriptCore jit/SIMDInfo.h, BSD-2-Clause, Copyright Apple Inc.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum SIMDLane {
    #[default]
    V128 = 0,
    I8x16,
    I16x8,
    I32x4,
    I64x2,
    F32x4,
    F64x2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum SIMDSignMode {
    #[default]
    None = 0,
    Signed,
    Unsigned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct SIMDInfo {
    pub lane: SIMDLane,
    pub sign_mode: SIMDSignMode,
}

pub const fn element_count(lane: SIMDLane) -> u8 {
    match lane {
        SIMDLane::I8x16 => 16,
        SIMDLane::I16x8 => 8,
        SIMDLane::F32x4 | SIMDLane::I32x4 => 4,
        SIMDLane::F64x2 | SIMDLane::I64x2 => 2,
        SIMDLane::V128 => panic!("element_count of v128"),
    }
}

pub const fn scalar_type_is_floating_point(lane: SIMDLane) -> bool {
    matches!(lane, SIMDLane::F32x4 | SIMDLane::F64x2)
}

pub const fn scalar_type_is_integral(lane: SIMDLane) -> bool {
    matches!(lane, SIMDLane::I8x16 | SIMDLane::I16x8 | SIMDLane::I32x4 | SIMDLane::I64x2)
}

pub const fn narrowed_lane(lane: SIMDLane) -> SIMDLane {
    match lane {
        SIMDLane::I16x8 => SIMDLane::I8x16,
        SIMDLane::I32x4 => SIMDLane::I16x8,
        SIMDLane::I64x2 => SIMDLane::I32x4,
        SIMDLane::F64x2 => SIMDLane::F32x4,
        _ => panic!("narrowed_lane"),
    }
}

pub const fn promoted_lane(lane: SIMDLane) -> SIMDLane {
    match lane {
        SIMDLane::I8x16 => SIMDLane::I16x8,
        SIMDLane::I16x8 => SIMDLane::I32x4,
        SIMDLane::I32x4 => SIMDLane::I64x2,
        SIMDLane::F32x4 => SIMDLane::F64x2,
        _ => panic!("promoted_lane"),
    }
}

pub const fn element_byte_size(lane: SIMDLane) -> u32 {
    match lane {
        SIMDLane::I8x16 => 1,
        SIMDLane::I16x8 => 2,
        SIMDLane::I32x4 | SIMDLane::F32x4 => 4,
        SIMDLane::I64x2 | SIMDLane::F64x2 => 8,
        SIMDLane::V128 => 16,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct V128 {
    pub u64x2: [u64; 2],
}
