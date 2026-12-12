use super::{Arch, Object};
use overture_fast::r6emit::backend::Frame;

const ADVANCE_LOC: u8 = 0x40;
const OFFSET: u8 = 0x80;
const ADVANCE_LOC1: u8 = 0x02;
const ADVANCE_LOC2: u8 = 0x03;
const ADVANCE_LOC4: u8 = 0x04;
const OFFSET_EXTENDED_SF: u8 = 0x11;
const DEF_CFA: u8 = 0x0c;
const DEF_CFA_REGISTER: u8 = 0x0d;
const DEF_CFA_OFFSET: u8 = 0x0e;
const REMEMBER_STATE: u8 = 0x0a;
const RESTORE_STATE: u8 = 0x0b;
const RESTORE: u8 = 0xc0;
const RESTORE_EXTENDED: u8 = 0x06;
const PE_PCREL_SDATA4: u8 = 0x1b;

pub(crate) struct Fde {
    pub func: usize,
    pub pc_field: u32,
}

pub(crate) struct EhFrame {
    pub bytes: Vec<u8>,
    pub fdes: Vec<Fde>,
}

fn uleb(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn sleb(out: &mut Vec<u8>, mut v: i64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if (v == 0 && b & 0x40 == 0) || (v == -1 && b & 0x40 != 0) {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

struct Regs {
    fp: u8,
    sp: u8,
    ra: u8,
}

fn regs(arch: Arch) -> Regs {
    match arch {
        Arch::X64 => Regs { fp: 6, sp: 7, ra: 16 },
        Arch::Arm64 => Regs { fp: 29, sp: 31, ra: 30 },
    }
}

fn dwarf_reg(arch: Arch, gpr: bool, reg: u8) -> Option<u8> {
    const X64_GPR: [u8; 16] = [0, 2, 1, 3, 7, 6, 4, 5, 8, 9, 10, 11, 12, 13, 14, 15];
    match (arch, gpr) {
        (Arch::X64, true) => X64_GPR.get(reg as usize).copied(),
        (Arch::X64, false) => (reg < 16).then_some(17 + reg),
        (Arch::Arm64, true) => (reg < 31).then_some(reg),
        (Arch::Arm64, false) => (reg < 32).then_some(64 + reg),
    }
}

fn advance(out: &mut Vec<u8>, from: &mut u32, to: u32, ca: u32) {
    if to <= *from {
        return;
    }
    let d = (to - *from) / ca;
    *from += d * ca;
    if d < 64 {
        out.push(ADVANCE_LOC | d as u8);
    } else if d < 0x100 {
        out.push(ADVANCE_LOC1);
        out.push(d as u8);
    } else if d < 0x10000 {
        out.push(ADVANCE_LOC2);
        out.extend_from_slice(&(d as u16).to_le_bytes());
    } else {
        out.push(ADVANCE_LOC4);
        out.extend_from_slice(&d.to_le_bytes());
    }
}

fn saved(out: &mut Vec<u8>, reg: u8, cfa_off: i64) {
    if cfa_off <= 0 && cfa_off % 8 == 0 && reg < 64 {
        out.push(OFFSET | reg);
        uleb(out, (-cfa_off / 8) as u64);
    } else {
        out.push(OFFSET_EXTENDED_SF);
        uleb(out, reg as u64);
        sleb(out, cfa_off / -8);
    }
}

fn restore(out: &mut Vec<u8>, reg: u8) {
    if reg < 64 {
        out.push(RESTORE | reg);
    } else {
        out.push(RESTORE_EXTENDED);
        uleb(out, reg as u64);
    }
}

fn program(arch: Arch, frame: &Frame) -> Vec<u8> {
    let r = regs(arch);
    let ca = code_align(arch);
    let mut out = Vec::new();
    let mut pc = 0u32;
    advance(&mut out, &mut pc, frame.push_end, ca);
    out.push(DEF_CFA_OFFSET);
    uleb(&mut out, 16);
    saved(&mut out, r.fp, -16);
    if arch == Arch::Arm64 {
        saved(&mut out, r.ra, -8);
    }
    advance(&mut out, &mut pc, frame.set_end, ca);
    out.push(DEF_CFA_REGISTER);
    uleb(&mut out, r.fp as u64);
    let mut saves: Vec<_> = frame.saves.iter().collect();
    saves.sort_by_key(|s| s.end);
    let mut described = Vec::new();
    for s in saves {
        let Some(reg) = dwarf_reg(arch, s.gpr, s.reg) else { continue };
        let off = s.fp_offset as i64 - 16;
        if off % 8 != 0 {
            continue;
        }
        advance(&mut out, &mut pc, s.end, ca);
        saved(&mut out, reg, off);
        described.push(reg);
    }
    let entry_cfa = if arch == Arch::X64 { 8 } else { 0 };
    let mut epilogues = frame.epilogues.clone();
    epilogues.sort_by_key(|e| e.begin);
    for e in epilogues {
        if e.begin < pc {
            continue;
        }
        advance(&mut out, &mut pc, e.begin, ca);
        out.push(REMEMBER_STATE);
        out.push(DEF_CFA);
        uleb(&mut out, r.sp as u64);
        uleb(&mut out, entry_cfa);
        restore(&mut out, r.fp);
        if arch == Arch::Arm64 {
            restore(&mut out, r.ra);
        }
        for reg in &described {
            restore(&mut out, *reg);
        }
        match e.end {
            Some(end) if end > pc => {
                advance(&mut out, &mut pc, end, ca);
                out.push(RESTORE_STATE);
            }
            Some(_) => out.push(RESTORE_STATE),
            None => {}
        }
    }
    out
}

fn code_align(arch: Arch) -> u32 {
    if arch == Arch::Arm64 { 4 } else { 1 }
}

fn pad8(v: &mut Vec<u8>, start: usize) {
    while (v.len() - start) % 8 != 0 {
        v.push(0);
    }
}

fn cie(arch: Arch) -> Vec<u8> {
    let r = regs(arch);
    let mut body = Vec::new();
    body.extend_from_slice(&0u32.to_le_bytes());
    body.push(1);
    body.extend_from_slice(b"zR\0");
    uleb(&mut body, code_align(arch) as u64);
    sleb(&mut body, -8);
    uleb(&mut body, r.ra as u64);
    uleb(&mut body, 1);
    body.push(PE_PCREL_SDATA4);
    body.push(DEF_CFA);
    uleb(&mut body, r.sp as u64);
    match arch {
        Arch::X64 => {
            uleb(&mut body, 8);
            saved(&mut body, r.ra, -8);
        }
        Arch::Arm64 => uleb(&mut body, 0),
    }
    while (body.len() + 4) % 8 != 0 {
        body.push(0);
    }
    let mut out = (body.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(&body);
    out
}

pub(crate) fn build(obj: &Object) -> EhFrame {
    let mut bytes = Vec::new();
    let mut fdes = Vec::new();
    if !obj.funcs.iter().any(|f| f.frame.is_some()) {
        return EhFrame { bytes, fdes };
    }
    bytes.extend_from_slice(&cie(obj.arch));
    for (i, f) in obj.funcs.iter().enumerate() {
        let Some(frame) = f.frame.as_ref() else { continue };
        let prog = program(obj.arch, frame);
        let start = bytes.len();
        bytes.extend_from_slice(&0u32.to_le_bytes());
        let cie_ptr = bytes.len() as u32;
        bytes.extend_from_slice(&cie_ptr.to_le_bytes());
        let pc_field = bytes.len() as u32;
        bytes.extend_from_slice(&0i32.to_le_bytes());
        bytes.extend_from_slice(&(f.code.len() as u32).to_le_bytes());
        uleb(&mut bytes, 0);
        bytes.extend_from_slice(&prog);
        pad8(&mut bytes, start);
        let len = (bytes.len() - start - 4) as u32;
        bytes[start..start + 4].copy_from_slice(&len.to_le_bytes());
        fdes.push(Fde { func: i, pc_field });
    }
    EhFrame { bytes, fdes }
}
