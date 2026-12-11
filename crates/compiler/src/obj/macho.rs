use super::{cfi, Arch, Object, RelocKind, Sec, Sym};
use anyhow::{bail, Result};
use overture_fast::fxmap::HashMap;

pub const MH_MAGIC_64: u32 = 0xfeed_facf;
pub const CPU_TYPE_X86_64: u32 = 0x0100_0007;
pub const CPU_TYPE_ARM64: u32 = 0x0100_000c;
const CPU_SUBTYPE_X86_64_ALL: u32 = 3;
const MH_OBJECT: u32 = 1;
pub const LC_SEGMENT_64: u32 = 0x19;
pub const LC_SYMTAB: u32 = 0x2;
pub const LC_DYSYMTAB: u32 = 0xb;
pub const LC_BUILD_VERSION: u32 = 0x32;
const S_ATTR_PURE_INSTRUCTIONS: u32 = 0x8000_0000;
const S_ATTR_SOME_INSTRUCTIONS: u32 = 0x400;
const S_EH_FRAME: u32 = 0x6800_000b;
const S_ZEROFILL: u32 = 0x1;
const N_SECT: u8 = 0xe;
const N_EXT: u8 = 0x1;
pub const X86_64_RELOC_UNSIGNED: u8 = 0;
pub const X86_64_RELOC_SIGNED: u8 = 1;
pub const X86_64_RELOC_BRANCH: u8 = 2;
pub const ARM64_RELOC_UNSIGNED: u8 = 0;
pub const ARM64_RELOC_BRANCH26: u8 = 2;
pub const ARM64_RELOC_PAGE21: u8 = 3;
pub const ARM64_RELOC_PAGEOFF12: u8 = 4;
pub const ARM64_RELOC_ADDEND: u8 = 10;

struct Section {
    sect: &'static str,
    seg: &'static str,
    data: Vec<u8>,
    align: u32,
    flags: u32,
    addr: u64,
    relocs: Vec<u8>,
    nreloc: u32,
}

fn name16(s: &str) -> [u8; 16] {
    let mut out = [0u8; 16];
    out[..s.len()].copy_from_slice(s.as_bytes());
    out
}

fn reloc(out: &mut Vec<u8>, at: u32, sym: u32, pcrel: bool, len: u8, ext: bool, ty: u8) {
    out.extend_from_slice(&at.to_le_bytes());
    let w = (sym & 0x00ff_ffff) | (pcrel as u32) << 24 | (len as u32) << 25 | (ext as u32) << 27 | (ty as u32) << 28;
    out.extend_from_slice(&w.to_le_bytes());
}

fn nlist(out: &mut Vec<u8>, strx: u32, ty: u8, sect: u8, value: u64) {
    out.extend_from_slice(&strx.to_le_bytes());
    out.push(ty);
    out.push(sect);
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&value.to_le_bytes());
}

fn u32s(out: &mut Vec<u8>, vs: &[u32]) {
    for v in vs {
        out.extend_from_slice(&v.to_le_bytes());
    }
}

pub fn write(obj: &Object, platform: u32, minos: u32) -> Result<Vec<u8>> {
    let mut lay = obj.layout()?;
    let eh = cfi::build(obj);
    let (cputype, subtype) = match obj.arch {
        Arch::X64 => (CPU_TYPE_X86_64, CPU_SUBTYPE_X86_64_ALL),
        Arch::Arm64 => (CPU_TYPE_ARM64, 0),
    };
    let mut sections = vec![
        Section { sect: "__text", seg: "__TEXT", data: Vec::new(), align: 4, flags: S_ATTR_PURE_INSTRUCTIONS | S_ATTR_SOME_INSTRUCTIONS, addr: 0, relocs: Vec::new(), nreloc: 0 },
        Section { sect: "__const", seg: "__TEXT", data: std::mem::take(&mut lay.rdata), align: lay.rdata_align.trailing_zeros(), flags: 0, addr: 0, relocs: Vec::new(), nreloc: 0 },
        Section { sect: "__data", seg: "__DATA", data: lay.data.clone(), align: lay.data_align.trailing_zeros(), flags: 0, addr: 0, relocs: Vec::new(), nreloc: 0 },
    ];
    let eh_at = if !eh.bytes.is_empty() {
        sections.push(Section { sect: "__eh_frame", seg: "__TEXT", data: Vec::new(), align: 3, flags: S_EH_FRAME, addr: 0, relocs: Vec::new(), nreloc: 0 });
        Some(sections.len() - 1)
    } else {
        None
    };
    let bss_at = sections.len();
    let has_bss = lay.bss > 0;
    if has_bss {
        sections.push(Section { sect: "__bss", seg: "__DATA", data: Vec::new(), align: lay.bss_align.trailing_zeros(), flags: S_ZEROFILL, addr: 0, relocs: Vec::new(), nreloc: 0 });
    }
    let mut addr = 0u64;
    let text_len = lay.text.len();
    for (n, s) in sections.iter_mut().enumerate() {
        let a = 1u64 << s.align;
        addr = addr.div_ceil(a) * a;
        s.addr = addr;
        addr += if n == 0 {
            text_len
        } else if Some(n) == eh_at {
            eh.bytes.len()
        } else if n == bss_at {
            lay.bss
        } else {
            s.data.len()
        } as u64;
    }
    let vmsize = addr;
    let sec_no = |s: Sec| match s {
        Sec::Text => 0usize,
        Sec::Rdata => 1,
        Sec::Data => 2,
        Sec::Bss => bss_at,
    };
    let sec_addr = |s: Sec| sections[sec_no(s)].addr;
    let mut strtab = vec![0u8];
    let mut add_str = |s: &str| {
        let at = strtab.len() as u32;
        strtab.extend_from_slice(s.as_bytes());
        strtab.push(0);
        at
    };
    let mut symbols = Vec::new();
    let mut by_name: HashMap<&str, u32> = HashMap::default();
    let mut count = 0u32;
    let local_secs: &[Sec] = if has_bss { &[Sec::Text, Sec::Rdata, Sec::Data, Sec::Bss] } else { &[Sec::Text, Sec::Rdata, Sec::Data] };
    for (k, s) in local_secs.iter().copied().enumerate() {
        let n = add_str(&format!("ltmp{k}"));
        nlist(&mut symbols, n, N_SECT, sec_no(s) as u8 + 1, sec_addr(s));
        count += 1;
    }
    let sec_sym = |s: Sec| match s {
        Sec::Text => 0u32,
        Sec::Rdata => 1,
        Sec::Data => 2,
        Sec::Bss => 3,
    };
    let mut defs: Vec<(&str, bool, usize, u64)> = Vec::with_capacity(obj.funcs.len() + obj.syms.len());
    for (i, f) in obj.funcs.iter().enumerate() {
        defs.push((f.name.as_str(), f.global, 0, sections[0].addr + lay.starts[i] as u64));
    }
    for (d, (sec, at)) in obj.syms.iter().zip(lay.placed.iter()) {
        let k = sec_no(*sec);
        defs.push((d.name.as_str(), d.global, k, sections[k].addr + *at as u64));
    }
    for (name, _, k, value) in defs.iter().filter(|d| !d.1) {
        let n = add_str(&format!("_{name}"));
        nlist(&mut symbols, n, N_SECT, *k as u8 + 1, *value);
        by_name.insert(name, count);
        count += 1;
    }
    let nlocal = count;
    let mut globals: Vec<&(&str, bool, usize, u64)> = defs.iter().filter(|d| d.1).collect();
    globals.sort_by(|a, b| a.0.cmp(b.0));
    for (name, _, k, value) in globals {
        let n = add_str(&format!("_{name}"));
        nlist(&mut symbols, n, N_SECT | N_EXT, *k as u8 + 1, *value);
        by_name.insert(name, count);
        count += 1;
    }
    let nextdef = count - nlocal;
    let mut undef = obj.undefined();
    undef.sort();
    for name in &undef {
        let n = add_str(&format!("_{name}"));
        nlist(&mut symbols, n, N_EXT, 0, 0);
        by_name.insert(name, count);
        count += 1;
    }
    let nundef = undef.len() as u32;
    let fixups = std::mem::take(&mut lay.fixups);
    let mut text_relocs = Vec::new();
    let mut nreloc = 0u32;
    for fx in fixups.iter().rev() {
        let idx = match fx.sym {
            Sym::Named(n) => by_name[n],
            Sym::Sec(s) => sec_sym(s),
        };
        let mut addend_reloc = false;
        let (ty, pcrel, len, inline) = match (obj.arch, fx.kind) {
            (Arch::X64, RelocKind::Abs64) => (X86_64_RELOC_UNSIGNED, false, 3, true),
            (Arch::X64, RelocKind::Abs32) => (X86_64_RELOC_UNSIGNED, false, 2, true),
            (Arch::X64, RelocKind::Rel32) => (X86_64_RELOC_SIGNED, true, 2, true),
            (Arch::X64, RelocKind::Branch32) => (X86_64_RELOC_BRANCH, true, 2, true),
            (Arch::Arm64, RelocKind::Abs64) => (ARM64_RELOC_UNSIGNED, false, 3, true),
            (Arch::Arm64, RelocKind::Abs32) => (ARM64_RELOC_UNSIGNED, false, 2, true),
            (Arch::Arm64, RelocKind::Arm64Branch26) => {
                addend_reloc = true;
                (ARM64_RELOC_BRANCH26, true, 2, false)
            }
            (Arch::Arm64, RelocKind::Arm64Page21) => {
                addend_reloc = true;
                (ARM64_RELOC_PAGE21, true, 2, false)
            }
            (Arch::Arm64, RelocKind::Arm64AddLo12 | RelocKind::Arm64LdstLo12 { .. }) => {
                addend_reloc = true;
                (ARM64_RELOC_PAGEOFF12, false, 2, false)
            }
            (Arch::Arm64, RelocKind::Arm64CondBranch19) => bail!("Mach-O has no relocation for a conditional branch to a symbol, the assembler must branch around an unconditional b"),
            (Arch::Arm64, RelocKind::Arm64MovWide { .. }) => bail!("Mach-O has no relocation for a movz/movk chunk, the assembler must use adrp+add or a literal pool"),
            (a, k) => bail!("relocation {k:?} is not valid on {a:?}"),
        };
        if inline {
            lay.put(fx.at, fx.kind, fx.addend);
        } else {
            lay.clear_imm(fx.at, fx.kind);
        }
        if addend_reloc && fx.addend != 0 {
            if !(-(1 << 23)..(1 << 23)).contains(&fx.addend) {
                bail!("relocation addend {} is out of range for Mach-O arm64", fx.addend);
            }
            reloc(&mut text_relocs, fx.at, fx.addend as u32, false, 2, false, ARM64_RELOC_ADDEND);
            nreloc += 1;
        }
        reloc(&mut text_relocs, fx.at, idx, pcrel, len, true, ty);
        nreloc += 1;
    }
    sections[0].data = std::mem::take(&mut lay.text);
    sections[0].relocs = text_relocs;
    sections[0].nreloc = nreloc;
    let data_fixups = std::mem::take(&mut lay.data_fixups);
    let mut data_relocs = Vec::new();
    for fx in data_fixups.iter().rev() {
        let idx = match fx.sym {
            Sym::Named(n) => by_name[n],
            Sym::Sec(s) => sec_sym(s),
        };
        lay.put_data(fx.at, fx.addend);
        let ty = if obj.arch == Arch::X64 { X86_64_RELOC_UNSIGNED } else { ARM64_RELOC_UNSIGNED };
        reloc(&mut data_relocs, fx.at, idx, false, 3, true, ty);
    }
    sections[2].data = std::mem::take(&mut lay.data);
    sections[2].nreloc = data_fixups.len() as u32;
    sections[2].relocs = data_relocs;
    if let Some(s) = eh_at.map(|k| &mut sections[k]) {
        let mut bytes = eh.bytes;
        for f in &eh.fdes {
            let target = lay.starts[f.func] as i64;
            let field = (s.addr + f.pc_field as u64) as i64;
            let p = f.pc_field as usize;
            bytes[p..p + 4].copy_from_slice(&((target - field) as i32).to_le_bytes());
        }
        s.data = bytes;
    }
    let nsect = sections.len() as u32;
    let seg_size = 72 + 80 * nsect;
    let sizeofcmds = seg_size + 24 + 24 + 80;
    let header = 32 + sizeofcmds;
    let mut cursor = header as u64;
    let mut offs = Vec::with_capacity(sections.len());
    for s in &sections {
        if s.flags == S_ZEROFILL {
            offs.push(0);
            continue;
        }
        let a = 1u64 << s.align;
        cursor = cursor.div_ceil(a) * a;
        offs.push(cursor);
        cursor += s.data.len() as u64;
    }
    let first = offs.first().copied().unwrap_or(header as u64);
    let filesize = cursor - first;
    cursor = cursor.div_ceil(8) * 8;
    let mut reloffs = Vec::with_capacity(sections.len());
    for s in &sections {
        reloffs.push(if s.nreloc == 0 { 0 } else { cursor as u32 });
        cursor += s.relocs.len() as u64;
    }
    cursor = cursor.div_ceil(8) * 8;
    let symoff = cursor;
    cursor += symbols.len() as u64;
    let stroff = cursor;
    let mut out = Vec::new();
    u32s(&mut out, &[MH_MAGIC_64, cputype, subtype, MH_OBJECT, 4, sizeofcmds, 0, 0]);
    u32s(&mut out, &[LC_SEGMENT_64, seg_size]);
    out.extend_from_slice(&[0u8; 16]);
    for v in [0, vmsize, first, filesize] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    u32s(&mut out, &[7, 7, nsect, 0]);
    for (n, s) in sections.iter().enumerate() {
        out.extend_from_slice(&name16(s.sect));
        out.extend_from_slice(&name16(s.seg));
        out.extend_from_slice(&s.addr.to_le_bytes());
        let size = if s.flags == S_ZEROFILL { lay.bss as u64 } else { s.data.len() as u64 };
        out.extend_from_slice(&size.to_le_bytes());
        u32s(&mut out, &[offs[n] as u32, s.align, reloffs[n], s.nreloc, s.flags, 0, 0, 0]);
    }
    u32s(&mut out, &[LC_BUILD_VERSION, 24, platform, minos, 0, 0]);
    u32s(&mut out, &[LC_SYMTAB, 24, symoff as u32, count, stroff as u32, strtab.len() as u32]);
    u32s(&mut out, &[LC_DYSYMTAB, 80, 0, nlocal, nlocal, nextdef, nlocal + nextdef, nundef]);
    u32s(&mut out, &[0; 12]);
    debug_assert_eq!(out.len(), header as usize);
    for (n, s) in sections.iter().enumerate() {
        if s.flags == S_ZEROFILL {
            continue;
        }
        out.resize(offs[n] as usize, 0);
        out.extend_from_slice(&s.data);
    }
    for (n, s) in sections.iter().enumerate() {
        if s.nreloc != 0 {
            out.resize(reloffs[n] as usize, 0);
            out.extend_from_slice(&s.relocs);
        }
    }
    out.resize(symoff as usize, 0);
    out.extend_from_slice(&symbols);
    out.extend_from_slice(&strtab);
    super::align(&mut out, 8, 0);
    Ok(out)
}

