use super::*;
use overture_fast::b3emit::backend::{Epilogue, Save};

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap())
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

fn cstr(b: &[u8], o: usize) -> &str {
    let end = b[o..].iter().position(|c| *c == 0).unwrap() + o;
    std::str::from_utf8(&b[o..end]).unwrap()
}

fn frame(arm: bool) -> Frame {
    let s = if arm { 4 } else { 1 };
    let ends = if arm { [1, 2, 3, 4] } else { [1, 4, 8, 12] };
    let save = Save { gpr: true, reg: 3, fp_offset: -8, wide: false, pushed: false, end: s * ends[3] };
    let epilogue = Epilogue { begin: s * ends[3] + s * 4, end: Some(s * ends[3] + s * 5) };
    Frame { push_end: s * ends[0], set_end: s * ends[1], alloc_end: s * ends[2], size: 16, saves: vec![save], epilogues: vec![epilogue] }
}

#[test]
fn eh_frame_brackets_epilogues_with_remembered_state() {
    for (arch, fp) in [(Arch::X64, 6u8), (Arch::Arm64, 29u8)] {
        let mut o = Object::new(arch);
        o.funcs.push(Func { name: "f".into(), global: true, code: vec![0; 64], relocs: Vec::new(), frame: Some(frame(arch == Arch::Arm64)) });
        let eh = cfi::build(&o);
        let fde = &eh.bytes[eh.fdes[0].pc_field as usize + 9..];
        let remember = fde.iter().position(|b| *b == 0x0a).unwrap();
        assert_eq!(fde[remember + 1], 0x0c);
        assert_eq!(fde[remember + 4], 0xc0 | fp);
        let restore = fde.iter().position(|b| *b == 0x0b).unwrap();
        assert!(restore > remember + 4);
        assert_eq!(fde[restore - 1] & 0xc0, 0x40);
    }
}

fn x64_object() -> Object {
    let mut code = vec![0xe8, 0, 0, 0, 0, 0x48, 0x8d, 0x05, 0, 0, 0, 0, 0x48, 0xb8];
    code.extend_from_slice(&[0; 8]);
    code.extend_from_slice(&[0xb8, 0, 0, 0, 0, 0xc3]);
    let relocs = vec![
        Reloc { offset: 1, kind: RelocKind::Branch32, target: Target::Symbol("g".into()), addend: 0 },
        Reloc { offset: 8, kind: RelocKind::Rel32, target: Target::Rdata(1), addend: 0 },
        Reloc { offset: 14, kind: RelocKind::Abs64, target: Target::Text(5), addend: 0 },
        Reloc { offset: 23, kind: RelocKind::Abs32, target: Target::Data(0), addend: 4 },
    ];
    let mut o = Object::new(Arch::X64);
    o.funcs.push(Func { name: "h".into(), global: false, code: vec![0xc3], relocs: Vec::new(), frame: None });
    o.funcs.push(Func { name: "f".into(), global: true, code, relocs, frame: Some(frame(false)) });
    o.rdata.push(Blob { bytes: vec![1; 3], align: 1 });
    o.rdata.push(Blob { bytes: vec![2; 8], align: 8 });
    o.data.push(Blob { bytes: vec![3; 8], align: 8 });
    o
}

fn arm64_words() -> Vec<u32> {
    vec![0x9400_0000, 0x1400_0000, 0x5400_0000, 0x9000_0000, 0x9100_0400, 0xf940_0001, 0xd280_0010, 0xf2a0_0010, 0xf2c0_0010, 0xf2e0_0010]
}

fn arm64_object(kinds: &[RelocKind]) -> Object {
    let mut code = Vec::new();
    for w in arm64_words() {
        code.extend_from_slice(&w.to_le_bytes());
    }
    code.extend_from_slice(&[0xff; 12]);
    let mut relocs = Vec::new();
    for (k, kind) in kinds.iter().enumerate() {
        let offset = match kind {
            RelocKind::Abs64 => 40,
            RelocKind::Abs32 => 48,
            _ => 4 * k as u32,
        };
        let target = if k % 2 == 0 { Target::Symbol("ext".into()) } else { Target::Rdata(0) };
        relocs.push(Reloc { offset, kind: *kind, target, addend: 8 });
    }
    let mut o = Object::new(Arch::Arm64);
    o.funcs.push(Func { name: "f".into(), global: true, code, relocs, frame: Some(frame(true)) });
    o.rdata.push(Blob { bytes: vec![9; 16], align: 16 });
    o
}

const ARM64_ALL: [RelocKind; 12] = [
    RelocKind::Arm64Branch26,
    RelocKind::Arm64Branch26,
    RelocKind::Arm64CondBranch19,
    RelocKind::Arm64Page21,
    RelocKind::Arm64AddLo12,
    RelocKind::Arm64LdstLo12 { scale_log2: 3 },
    RelocKind::Arm64MovWide { shift: 0 },
    RelocKind::Arm64MovWide { shift: 16 },
    RelocKind::Arm64MovWide { shift: 32 },
    RelocKind::Arm64MovWide { shift: 48 },
    RelocKind::Abs64,
    RelocKind::Abs32,
];

struct ElfSec {
    name: String,
    ty: u32,
    off: usize,
    size: usize,
    link: u32,
    info: u32,
}

fn elf_sections(b: &[u8]) -> Vec<ElfSec> {
    let shoff = u64_at(b, 0x28) as usize;
    let n = u16_at(b, 0x3c) as usize;
    let shstr = u16_at(b, 0x3e) as usize;
    let raw: Vec<(u32, u32, usize, usize, u32, u32)> = (0..n)
        .map(|i| {
            let h = shoff + 64 * i;
            (u32_at(b, h), u32_at(b, h + 4), u64_at(b, h + 24) as usize, u64_at(b, h + 32) as usize, u32_at(b, h + 40), u32_at(b, h + 44))
        })
        .collect();
    let stroff = raw[shstr].2;
    raw.iter().map(|r| ElfSec { name: cstr(b, stroff + r.0 as usize).to_string(), ty: r.1, off: r.2, size: r.3, link: r.4, info: r.5 }).collect()
}

fn elf_find<'a>(s: &'a [ElfSec], name: &str) -> &'a ElfSec {
    s.iter().find(|x| x.name == name).unwrap()
}

fn elf_relas(b: &[u8], s: &ElfSec) -> Vec<(u64, u32, u32, i64)> {
    (0..s.size / 24).map(|i| {
        let o = s.off + 24 * i;
        let info = u64_at(b, o + 8);
        (u64_at(b, o), (info >> 32) as u32, info as u32, u64_at(b, o + 16) as i64)
    }).collect()
}

fn elf_symbols(b: &[u8], secs: &[ElfSec]) -> Vec<(String, u8, u16, u64)> {
    let st = elf_find(secs, ".symtab");
    let strs = &secs[st.link as usize];
    (0..st.size / 24).map(|i| {
        let o = st.off + 24 * i;
        (cstr(b, strs.off + u32_at(b, o) as usize).to_string(), b[o + 4], u16_at(b, o + 6), u64_at(b, o + 8))
    }).collect()
}

#[test]
fn elf_x64_sections_symbols_and_relocations() {
    let b = x64_object().write(Format::Elf).unwrap();
    assert_eq!(&b[..6], &[0x7f, b'E', b'L', b'F', 2, 1]);
    assert_eq!(u16_at(&b, 0x10), 1);
    assert_eq!(u16_at(&b, 0x12), elf::EM_X86_64);
    let secs = elf_sections(&b);
    for n in [".text", ".rodata", ".data", ".eh_frame", ".rela.text", ".rela.eh_frame", ".symtab", ".strtab", ".shstrtab"] {
        elf_find(&secs, n);
    }
    assert_eq!(elf_find(&secs, ".eh_frame").ty, 0x7000_0001);
    let syms = elf_symbols(&b, &secs);
    let st = elf_find(&secs, ".symtab");
    let first_global = st.info as usize;
    let f = syms.iter().position(|s| s.0 == "f").unwrap();
    let h = syms.iter().position(|s| s.0 == "h").unwrap();
    let g = syms.iter().position(|s| s.0 == "g").unwrap();
    assert!(h < first_global && f >= first_global && g >= first_global);
    assert_eq!(syms[f].1, 0x12);
    assert_eq!(syms[f].3, 16);
    assert_eq!(syms[g].2, 0);
    let rt = elf_find(&secs, ".rela.text");
    assert_eq!(rt.info, 1);
    let r = elf_relas(&b, rt);
    assert_eq!(r.len(), 4);
    assert_eq!(r[0], (17, g as u32, elf::R_X86_64_PLT32, -4));
    assert_eq!((r[1].0, r[1].1, r[1].2, r[1].3), (24, 2, elf::R_X86_64_PC32, 8 - 4));
    assert_eq!((r[2].0, r[2].1, r[2].2, r[2].3), (30, 1, elf::R_X86_64_64, 21));
    assert_eq!((r[3].0, r[3].1, r[3].2, r[3].3), (39, 3, elf::R_X86_64_32, 4));
    let text = elf_find(&secs, ".text");
    assert_eq!(&b[text.off + 30..text.off + 38], &[0; 8]);
    assert_eq!(b[text.off + 1], 0xcc);
    let re = elf_relas(&b, elf_find(&secs, ".rela.eh_frame"));
    assert_eq!(re.len(), 1);
    assert_eq!((re[0].1, re[0].2, re[0].3), (1, elf::R_X86_64_PC32, 16));
    let eh = elf_find(&secs, ".eh_frame");
    let e = &b[eh.off..eh.off + eh.size];
    assert_eq!(u32_at(e, 4), 0);
    assert_eq!(&e[9..12], b"zR\0");
    let cie_len = u32_at(e, 0) as usize + 4;
    assert_eq!(cie_len % 8, 0);
    let fde = &e[cie_len..];
    assert_eq!(u32_at(fde, 4) as usize, cie_len + 4);
    assert_eq!(re[0].0 as usize, cie_len + 8);
    assert_eq!(u32_at(fde, 12), 28);
    assert_eq!(&fde[17..27], &[0x41, 0x0e, 16, 0x86, 2, 0x43, 0x0d, 6, 0x48, 0x83]);
    assert_eq!(fde[27], 3);
}

#[test]
fn elf_arm64_relocation_types() {
    let b = arm64_object(&ARM64_ALL).write(Format::Elf).unwrap();
    assert_eq!(u16_at(&b, 0x12), elf::EM_AARCH64);
    let secs = elf_sections(&b);
    assert_eq!(elf_find(&secs, ".eh_frame").ty, 1);
    let r = elf_relas(&b, elf_find(&secs, ".rela.text"));
    let types: Vec<u32> = r.iter().map(|x| x.2).collect();
    assert_eq!(types, vec![283, 282, 280, 275, 277, 286, 264, 266, 268, 269, 257, 258]);
    assert!(r.iter().all(|x| x.3 == 8 || x.1 == 2));
    let text = elf_find(&secs, ".text");
    assert_eq!(u32_at(&b, text.off + 16), 0x9100_0000);
    assert_eq!(u64_at(&b, text.off + 40), 0);
    let re = elf_relas(&b, elf_find(&secs, ".rela.eh_frame"));
    assert_eq!(re[0].2, elf::R_AARCH64_PREL32);
    let eh = elf_find(&secs, ".eh_frame");
    let e = &b[eh.off..];
    assert_eq!(e[12], 4);
    let cie_len = u32_at(e, 0) as usize + 4;
    assert_eq!(&e[cie_len + 17..cie_len + 30], &[0x41, 0x0e, 16, 0x9d, 2, 0x9e, 1, 0x41, 0x0d, 29, 0x42, 0x83, 3]);
}

struct MachSec {
    name: String,
    addr: u64,
    off: usize,
    size: usize,
    reloff: usize,
    nreloc: usize,
}

struct MachO {
    cputype: u32,
    sections: Vec<MachSec>,
    syms: Vec<(String, u8, u8, u64)>,
    dysym: [u32; 6],
    build: (u32, u32),
}

fn parse_macho(b: &[u8]) -> MachO {
    assert_eq!(u32_at(b, 0), macho::MH_MAGIC_64);
    assert_eq!(u32_at(b, 12), 1);
    let ncmds = u32_at(b, 16);
    assert_eq!(ncmds, 4);
    let mut at = 32;
    let mut m = MachO { cputype: u32_at(b, 4), sections: Vec::new(), syms: Vec::new(), dysym: [0; 6], build: (0, 0) };
    for _ in 0..ncmds {
        let cmd = u32_at(b, at);
        let size = u32_at(b, at + 4) as usize;
        match cmd {
            macho::LC_SEGMENT_64 => {
                let n = u32_at(b, at + 64) as usize;
                assert_eq!(size, 72 + 80 * n);
                for k in 0..n {
                    let s = at + 72 + 80 * k;
                    let name = format!("{},{}", cstr(&b[s + 16..s + 32], 0), cstr(&b[s..s + 16], 0));
                    m.sections.push(MachSec { name, addr: u64_at(b, s + 32), size: u64_at(b, s + 40) as usize, off: u32_at(b, s + 48) as usize, reloff: u32_at(b, s + 56) as usize, nreloc: u32_at(b, s + 60) as usize });
                }
            }
            macho::LC_SYMTAB => {
                let (symoff, nsyms, stroff) = (u32_at(b, at + 8) as usize, u32_at(b, at + 12) as usize, u32_at(b, at + 16) as usize);
                for i in 0..nsyms {
                    let o = symoff + 16 * i;
                    m.syms.push((cstr(b, stroff + u32_at(b, o) as usize).to_string(), b[o + 4], b[o + 5], u64_at(b, o + 8)));
                }
            }
            macho::LC_DYSYMTAB => {
                assert_eq!(size, 80);
                for k in 0..6 {
                    m.dysym[k] = u32_at(b, at + 8 + 4 * k);
                }
            }
            macho::LC_BUILD_VERSION => m.build = (u32_at(b, at + 8), u32_at(b, at + 12)),
            c => panic!("unexpected load command {c:#x}"),
        }
        at += size;
    }
    m
}

fn mach_relocs(b: &[u8], s: &MachSec) -> Vec<(u32, u32, bool, u8, bool, u8)> {
    (0..s.nreloc).map(|i| {
        let o = s.reloff + 8 * i;
        let w = u32_at(b, o + 4);
        (u32_at(b, o), w & 0xff_ffff, (w >> 24) & 1 == 1, ((w >> 25) & 3) as u8, (w >> 27) & 1 == 1, (w >> 28) as u8)
    }).collect()
}

#[test]
fn macho_x64_layout_symbols_and_relocations() {
    let b = x64_object().write(Format::MachO { platform: PLATFORM_MACOS, minos: 11 << 16 }).unwrap();
    let m = parse_macho(&b);
    assert_eq!(m.cputype, macho::CPU_TYPE_X86_64);
    assert_eq!(m.build, (PLATFORM_MACOS, 11 << 16));
    let names: Vec<&str> = m.sections.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["__TEXT,__text", "__TEXT,__const", "__DATA,__data", "__TEXT,__eh_frame"]);
    let [_, nlocal, iext, next, iundef, nundef] = m.dysym;
    assert_eq!((nlocal, iext, next, iundef, nundef), (4, 4, 1, 5, 1));
    assert_eq!(m.syms[3].0, "_h");
    assert_eq!((m.syms[4].0.as_str(), m.syms[4].1, m.syms[4].3), ("_f", 0x0f, 16));
    assert_eq!((m.syms[5].0.as_str(), m.syms[5].1), ("_g", 0x01));
    let text = &m.sections[0];
    let mut r = mach_relocs(&b, text);
    r.sort();
    assert_eq!(r[0], (17, 5, true, 2, true, macho::X86_64_RELOC_BRANCH));
    assert_eq!(r[1], (24, 1, true, 2, true, macho::X86_64_RELOC_SIGNED));
    assert_eq!(r[2], (30, 0, false, 3, true, macho::X86_64_RELOC_UNSIGNED));
    assert_eq!(r[3], (39, 2, false, 2, true, macho::X86_64_RELOC_UNSIGNED));
    assert_eq!(u32_at(&b, text.off + 24), 8);
    assert_eq!(u64_at(&b, text.off + 30), 21);
    assert_eq!(u32_at(&b, text.off + 39), 4);
    assert_eq!(m.syms[1].3, m.sections[1].addr);
    let eh = &m.sections[3];
    let e = &b[eh.off..eh.off + eh.size];
    let cie_len = u32_at(e, 0) as usize + 4;
    let field = cie_len + 8;
    let v = u32_at(e, field) as i32 as i64;
    assert_eq!(eh.addr as i64 + field as i64 + v, 16);
}

#[test]
fn macho_arm64_relocations_with_addends() {
    let kinds = [RelocKind::Arm64Branch26, RelocKind::Arm64Branch26, RelocKind::Abs64, RelocKind::Arm64Page21, RelocKind::Arm64AddLo12, RelocKind::Arm64LdstLo12 { scale_log2: 3 }];
    let b = arm64_object(&kinds).write(Format::MachO { platform: PLATFORM_MACOS, minos: 11 << 16 }).unwrap();
    let m = parse_macho(&b);
    assert_eq!(m.cputype, macho::CPU_TYPE_ARM64);
    let text = &m.sections[0];
    let r = mach_relocs(&b, text);
    let addends = r.iter().filter(|x| x.5 == macho::ARM64_RELOC_ADDEND).count();
    assert_eq!(addends, 5);
    for (i, x) in r.iter().enumerate() {
        if x.5 == macho::ARM64_RELOC_ADDEND {
            assert_eq!((x.1, x.4), (8, false));
            assert_eq!(r[i + 1].0, x.0);
            assert_ne!(r[i + 1].5, macho::ARM64_RELOC_ADDEND);
        }
    }
    let mut types: Vec<(u32, u8, bool)> = r.iter().filter(|x| x.5 != macho::ARM64_RELOC_ADDEND).map(|x| (x.0, x.5, x.2)).collect();
    types.sort();
    assert_eq!(types, vec![(0, 2, true), (4, 2, true), (12, 3, true), (16, 4, false), (20, 4, false), (40, 0, false)]);
    assert_eq!(u32_at(&b, text.off + 16), 0x9100_0000);
    assert_eq!(u64_at(&b, text.off + 40), 8);
    let undef = m.syms.iter().find(|s| s.0 == "_ext").unwrap();
    assert_eq!(undef.1, 0x01);
    for bad in [RelocKind::Arm64MovWide { shift: 0 }, RelocKind::Arm64CondBranch19] {
        let mut o = arm64_object(&[]);
        o.funcs[0].relocs.push(Reloc { offset: 24, kind: bad, target: Target::Symbol("x".into()), addend: 0 });
        assert!(o.write(Format::MachO { platform: PLATFORM_MACOS, minos: 0 }).is_err());
    }
}

#[test]
fn coff_x64_still_writes_data_and_abs32() {
    let b = x64_object().write(Format::Coff).unwrap();
    assert_eq!(u16_at(&b, 0), 0x8664);
    let nsec = u16_at(&b, 2) as usize;
    let names: Vec<&str> = (0..nsec).map(|i| cstr(&b[20 + 40 * i..20 + 40 * i + 8], 0)).collect();
    assert_eq!(names, [".text", ".rdata", ".data", ".xdata", ".pdata"]);
    let rel = u32_at(&b, 20 + 24) as usize;
    let n = u16_at(&b, 20 + 32) as usize;
    let types: Vec<u16> = (0..n).map(|i| u16_at(&b, rel + 10 * i + 8)).collect();
    assert_eq!(types, [4, 4, 1, 2]);
}

#[test]
fn writers_reject_foreign_relocations() {
    let mut o = x64_object();
    o.funcs[1].relocs.push(Reloc { offset: 0, kind: RelocKind::Arm64Branch26, target: Target::Symbol("g".into()), addend: 0 });
    assert!(o.write(Format::Elf).is_err());
    assert!(arm64_object(&[]).write(Format::Coff).is_err());
}

#[test]
fn format_follows_target_triple() {
    let f = |t: &str| format_for(&t.parse().unwrap()).unwrap();
    assert_eq!(f("x86_64-pc-windows-msvc"), (Format::Coff, Arch::X64));
    assert_eq!(f("x86_64-unknown-linux-gnu"), (Format::Elf, Arch::X64));
    assert_eq!(f("aarch64-unknown-linux-gnu"), (Format::Elf, Arch::Arm64));
    assert_eq!(f("aarch64-linux-android"), (Format::Elf, Arch::Arm64));
    assert_eq!(f("aarch64-apple-darwin"), (Format::MachO { platform: PLATFORM_MACOS, minos: 11 << 16 }, Arch::Arm64));
    assert_eq!(f("x86_64-apple-darwin").0, Format::MachO { platform: PLATFORM_MACOS, minos: (10 << 16) | (13 << 8) });
    assert_eq!(f("aarch64-apple-ios").0, Format::MachO { platform: PLATFORM_IOS, minos: 14 << 16 });
    assert!(format_for(&"aarch64-pc-windows-msvc".parse().unwrap()).is_err());
}
