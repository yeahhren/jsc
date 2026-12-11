// Ported from JavaScriptCore assembler/CPU.h, BSD-2-Clause, Copyright Apple Inc.

use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CpuFeatures {
    pub sse3: bool,
    pub ssse3: bool,
    pub sse4_1: bool,
    pub sse4_2: bool,
    pub avx: bool,
    pub avx2: bool,
    pub fma: bool,
    pub lzcnt: bool,
    pub bmi1: bool,
    pub bmi2: bool,
    pub popcnt: bool,
    pub f16c: bool,
    pub lse: bool,
    pub fp16: bool,
    pub jscvt: bool,
    pub crc32: bool,
    pub dotprod: bool,
    pub frint: bool,
    pub sha3: bool,
}

impl CpuFeatures {
    pub const fn baseline_x86_64() -> Self {
        CpuFeatures {
            sse3: false,
            ssse3: false,
            sse4_1: false,
            sse4_2: false,
            avx: false,
            avx2: false,
            fma: false,
            lzcnt: false,
            bmi1: false,
            bmi2: false,
            popcnt: false,
            f16c: false,
            lse: false,
            fp16: false,
            jscvt: false,
            crc32: false,
            dotprod: false,
            frint: false,
            sha3: false,
        }
    }

    pub const fn x86_64_v3() -> Self {
        CpuFeatures {
            sse3: true,
            ssse3: true,
            sse4_1: true,
            sse4_2: true,
            avx: true,
            avx2: true,
            fma: true,
            lzcnt: true,
            bmi1: true,
            bmi2: true,
            popcnt: true,
            f16c: true,
            lse: false,
            fp16: false,
            jscvt: false,
            crc32: false,
            dotprod: false,
            frint: false,
            sha3: false,
        }
    }

    pub const fn baseline_arm64() -> Self {
        Self::baseline_x86_64()
    }

    pub fn host() -> CpuFeatures {
        static HOST: OnceLock<CpuFeatures> = OnceLock::new();
        *HOST.get_or_init(detect)
    }
}

#[cfg(target_arch = "x86_64")]
fn detect() -> CpuFeatures {
    CpuFeatures {
        sse3: is_x86_feature_detected!("sse3"),
        ssse3: is_x86_feature_detected!("ssse3"),
        sse4_1: is_x86_feature_detected!("sse4.1"),
        sse4_2: is_x86_feature_detected!("sse4.2"),
        avx: is_x86_feature_detected!("avx"),
        avx2: is_x86_feature_detected!("avx2"),
        fma: is_x86_feature_detected!("fma"),
        lzcnt: is_x86_feature_detected!("lzcnt"),
        bmi1: is_x86_feature_detected!("bmi1"),
        bmi2: is_x86_feature_detected!("bmi2"),
        popcnt: is_x86_feature_detected!("popcnt"),
        f16c: is_x86_feature_detected!("f16c"),
        ..CpuFeatures::default()
    }
}

#[cfg(target_arch = "aarch64")]
fn detect() -> CpuFeatures {
    CpuFeatures {
        lse: std::arch::is_aarch64_feature_detected!("lse"),
        fp16: std::arch::is_aarch64_feature_detected!("fp16"),
        jscvt: std::arch::is_aarch64_feature_detected!("jsconv"),
        crc32: std::arch::is_aarch64_feature_detected!("crc"),
        dotprod: std::arch::is_aarch64_feature_detected!("dotprod"),
        frint: std::arch::is_aarch64_feature_detected!("frintts"),
        sha3: std::arch::is_aarch64_feature_detected!("sha3"),
        ..CpuFeatures::default()
    }
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
fn detect() -> CpuFeatures {
    CpuFeatures::default()
}

pub const fn is_x86_64() -> bool {
    cfg!(target_arch = "x86_64")
}

pub const fn is_arm64() -> bool {
    cfg!(target_arch = "aarch64")
}

pub const fn is_windows() -> bool {
    cfg!(windows)
}

pub fn is_x86_64_avx() -> bool {
    is_x86_64() && CpuFeatures::host().avx
}

pub fn is_arm64_lse() -> bool {
    is_arm64() && CpuFeatures::host().lse
}

pub const fn has_64bit_registers() -> bool {
    true
}

pub const fn is_address_64bit() -> bool {
    true
}
