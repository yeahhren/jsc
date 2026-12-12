use super::{cfi, Arch, Object, RelocKind, Sec, Sym};
use anyhow::{bail, Result};
use overture_fast::fxmap::HashMap;

pub const EM_X86_64: u16 = 62;
pub const EM_AARCH64: u16 = 183;
const SHT_PROGBITS: u32 = 1;
const SHT_SYMTAB: u32 = 2;
const SHT_STRTAB: u32 = 3;
const SHT_RELA: u32 = 4;
const SHT_NOBITS: u32 = 8;
const SHT_X86_64_UNWIND: u32 = 0x7000_0001;
const SHF_WRITE: u64 = 1;
const SHF_ALLOC: u64 = 2;
const SHF_EXECINSTR: u64 = 4;
const SHF_INFO_LINK: u64 = 0x40;
const STB_LOCAL: u8 = 0;
const STB_GLOBAL: u8 = 1;
const STT_NOTYPE: u8 = 0;
const STT_OBJECT: u8 = 1;
const STT_FUNC: u8 = 2;
const STT_SECTION: u8 = 3;

pub const R_X86_64_64: u32 = 1;
pub const R_X86_64_PC32: u32 = 2;
pub const R_X86_64_PLT32: u32 = 4;
pub const R_X86_64_32: u32 = 10;
pub const R_AARCH64_ABS64: u32 = 257;
pub const R_AARCH64_ABS32: u32 = 258;
pub const R_AARCH64_PREL32: u32 = 261;
pub const R_AARCH64_MOVW_UABS_G0_NC: u32 = 264;
pub const R_AARCH64_MOVW_UABS_G1_NC: u32 = 266;
pub const R_AARCH64_MOVW_UABS_G2_NC: u32 = 268;
pub const R_AARCH64_MOVW_UABS_G3: u32 = 269;
pub const R_AARCH64_ADR_PREL_PG_HI21: u32 = 275;
pub const R_AARCH64_ADD_ABS_LO12_NC: u32 = 277;
pub const R_AARCH64_LDST8_ABS_LO12_NC: u32 = 278;
pub const R_AARCH64_CONDBR19: u32 = 280;
pub const R_AARCH64_JUMP26: u32 = 282;
pub const R_AARCH64_CALL26: u32 = 283;
pub const R_AARCH64_LDST16_ABS_LO12_NC: u32 = 284;
pub const R_AARCH64_LDST32_ABS_LO12_NC: u32 = 285;
pub const R_AARCH64_LDST64_ABS_LO12_NC: u32 = 286;
pub const R_AARCH64_LDST128_ABS_LO12_NC: u32 = 299;

struct Section {
    name: &'static str,
    ty: u32,
    flags: u64,
    data: Vec<u8>,
    align: u64,
    link: u32,
    info: u32,
    entsize: u64,
    nobits: u64,
}

impl Section {
    fn new(name: &'static str, ty: u32, flags: u64, data: Vec<u8>, align: u64) -> Self {
        Section { name, ty, flags, data, align, link: 0, info: 0, entsize: 0, nobits: 0 }
    }
}

struct Strings {
    bytes: Vec<u8>,
}

impl Strings {
    fn add(&mut self, s: &str) -> u32 {
        let at = self.bytes.len() as u32;
        self.bytes.extend_from_slice(s.as_bytes());
        self.bytes.push(0);
        at
    }
}

fn sym(out: &mut Vec<u8>, name: u32, bind: u8, ty: u8, shndx: u16, value: u64, size: u64) {
    out.extend_from_slice(&name.to_le_bytes());
    out.push((bind << 4) | ty);
    out.push(0);
    out.extend_from_slice(&shndx.to_le_bytes());
    out.extend_from_slice(&value.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
}

fn rela(out: &mut Vec<u8>, at: u64, sym: u32, ty: u32, addend: i64) {
    out.extend_from_slice(&at.to_le_bytes());
    out.extend_from_slice(&(((sym as u64) << 32) | ty as u64).to_le_bytes());
    out.extend_from_slice(&addend.to_le_bytes());
}

fn reloc_type(arch: Arch, kind: RelocKind, word: u32, local: bool) -> Result<(u32, i64)> {
    Ok(match (arch, kind) {
        (Arch::X64, RelocKind::Abs64) => (R_X86_64_64, 0),
        (Arch::X64, RelocKind::Abs32) => (R_X86_64_32, 0),
        (Arch::X64, RelocKind::Rel32) => (R_X86_64_PC32, -4),
        (Arch::X64, RelocKind::Branch32) => (if local { R_X86_64_PC32 } else { R_X86_64_PLT32 }, -4),
        (Arch::Arm64, RelocKind::Abs64) => (R_AARCH64_ABS64, 0),
        (Arch::Arm64, RelocKind::Abs32) => (R_AARCH64_ABS32, 0),
        (Arch::Arm64, RelocKind::Arm64Branch26) => (if word >> 31 == 1 { R_AARCH64_CALL26 } else { R_AARCH64_JUMP26 }, 0),
        (Arch::Arm64, RelocKind::Arm64CondBranch19) => (R_AARCH64_CONDBR19, 0),
        (Arch::Arm64, RelocKind::Arm64Page21) => (R_AARCH64_ADR_PREL_PG_HI21, 0),
        (Arch::Arm64, RelocKind::Arm64AddLo12) => (R_AARCH64_ADD_ABS_LO12_NC, 0),
        (Arch::Arm64, RelocKind::Arm64LdstLo12 { scale_log2 }) => match scale_log2 {
            0 => (R_AARCH64_LDST8_ABS_LO12_NC, 0),
            1 => (R_AARCH64_LDST16_ABS_LO12_NC, 0),
            2 => (R_AARCH64_LDST32_ABS_LO12_NC, 0),
            3 => (R_AARCH64_LDST64_ABS_LO12_NC, 0),
            4 => (R_AARCH64_LDST128_ABS_LO12_NC, 0),
            s => bail!("no ELF relocation for a lo12 load scaled by 2^{s}"),
        },
        (Arch::Arm64, RelocKind::Arm64MovWide { shift }) => match shift {
            0 => (R_AARCH64_MOVW_UABS_G0_NC, 0),
            16 => (R_AARCH64_MOVW_UABS_G1_NC, 0),
            32 => (R_AARCH64_MOVW_UABS_G2_NC, 0),
            48 => (R_AARCH64_MOVW_UABS_G3, 0),
            s => bail!("no ELF relocation for a movw chunk at bit {s}"),
        },
        (a, k) => bail!("relocation {k:?} is not valid on {a:?}"),
    })
}

pub fn write(obj: &Object) -> Result<Vec<u8>> {
    let mut lay = obj.layout()?;
    let eh = cfi::build(obj);
    let (machine, eh_ty, eh_reloc, abs64) = match obj.arch {
        Arch::X64 => (EM_X86_64, SHT_X86_64_UNWIND, R_X86_64_PC32, R_X86_64_64),
        Arch::Arm64 => (EM_AARCH64, SHT_PROGBITS, R_AARCH64_PREL32, R_AARCH64_ABS64),
    };
    const TEXT: u16 = 1;
    const RODATA: u16 = 2;
    const DATA: u16 = 3;
    const BSS: u16 = 4;
    let has_eh = !eh.bytes.is_empty();
    let mut strtab = Strings { bytes: vec![0] };
    let mut syms = Vec::new();
    sym(&mut syms, 0, 0, 0, 0, 0, 0);
    let shndx = |s: Sec| match s {
        Sec::Text => TEXT,
        Sec::Rdata => RODATA,
        Sec::Data => DATA,
        Sec::Bss => BSS,
    };
    let sec_sym = |s: Sec| shndx(s) as u32;
    for idx in [TEXT, RODATA, DATA, BSS] {
        sym(&mut syms, 0, STB_LOCAL, STT_SECTION, idx, 0, 0);
    }
    let mut count = 5u32;
    let mut by_name: HashMap<&str, u32> = HashMap::default();
    for pass in [false, true] {
        for (i, f) in obj.funcs.iter().enumerate().filter(|(_, f)| f.global == pass) {
            let n = strtab.add(&f.name);
            sym(&mut syms, n, if pass { STB_GLOBAL } else { STB_LOCAL }, STT_FUNC, TEXT, lay.starts[i] as u64, f.code.len() as u64);
            by_name.insert(&f.name, count);
            count += 1;
        }
        for (d, (sec, at)) in obj.syms.iter().zip(lay.placed.iter()).filter(|(d, _)| d.global == pass) {
            let n = strtab.add(&d.name);
            sym(&mut syms, n, if pass { STB_GLOBAL } else { STB_LOCAL }, STT_OBJECT, shndx(*sec), *at as u64, d.size as u64);
            by_name.insert(&d.name, count);
            count += 1;
        }
    }
    let first_global = 5 + obj.funcs.iter().filter(|f| !f.global).count() as u32 + obj.syms.iter().filter(|d| !d.global).count() as u32;
    for name in obj.undefined() {
        let n = strtab.add(name);
        sym(&mut syms, n, STB_GLOBAL, STT_NOTYPE, 0, 0, 0);
        by_name.insert(name, count);
        count += 1;
    }
    let mut rela_text = Vec::new();
    let fixups = std::mem::take(&mut lay.fixups);
    for fx in &fixups {
        let (idx, local) = match fx.sym {
            Sym::Named(n) => (by_name[n], obj.local_func(n)),
            Sym::Sec(s) => (sec_sym(s), true),
        };
        let word = lay.word(fx.at);
        let (ty, bias) = reloc_type(obj.arch, fx.kind, word, local)?;
        lay.clear_imm(fx.at, fx.kind);
        rela(&mut rela_text, fx.at as u64, idx, ty, fx.addend + bias);
    }
    let mut rela_data = Vec::new();
    let data_fixups = std::mem::take(&mut lay.data_fixups);
    for fx in &data_fixups {
        let idx = match fx.sym {
            Sym::Named(n) => by_name[n],
            Sym::Sec(s) => sec_sym(s),
        };
        lay.put_data(fx.at, 0);
        rela(&mut rela_data, fx.at as u64, idx, abs64, fx.addend);
    }
    let mut rela_eh = Vec::new();
    for f in &eh.fdes {
        rela(&mut rela_eh, f.pc_field as u64, sec_sym(Sec::Text), eh_reloc, lay.starts[f.func] as i64);
    }
    let mut bss = Section::new(".bss", SHT_NOBITS, SHF_ALLOC | SHF_WRITE, Vec::new(), lay.bss_align as u64);
    bss.nobits = lay.bss as u64;
    let mut sections = vec![
        Section::new(".text", SHT_PROGBITS, SHF_ALLOC | SHF_EXECINSTR, std::mem::take(&mut lay.text), 16),
        Section::new(".rodata", SHT_PROGBITS, SHF_ALLOC, std::mem::take(&mut lay.rdata), lay.rdata_align as u64),
        Section::new(".data", SHT_PROGBITS, SHF_ALLOC | SHF_WRITE, std::mem::take(&mut lay.data), lay.data_align as u64),
        bss,
    ];
    let eh_idx = if has_eh {
        sections.push(Section::new(".eh_frame", eh_ty, SHF_ALLOC, eh.bytes, 8));
        Some(sections.len() as u32)
    } else {
        None
    };
    let mut relas = Vec::new();
    let mut rt = Section::new(".rela.text", SHT_RELA, SHF_INFO_LINK, rela_text, 8);
    rt.info = TEXT as u32;
    relas.push(sections.len());
    sections.push(rt);
    if !rela_data.is_empty() {
        let mut rd = Section::new(".rela.data", SHT_RELA, SHF_INFO_LINK, rela_data, 8);
        rd.info = DATA as u32;
        relas.push(sections.len());
        sections.push(rd);
    }
    if let Some(e) = eh_idx {
        let mut re = Section::new(".rela.eh_frame", SHT_RELA, SHF_INFO_LINK, rela_eh, 8);
        re.info = e;
        relas.push(sections.len());
        sections.push(re);
    }
    sections.push(Section::new(".note.GNU-stack", SHT_PROGBITS, 0, Vec::new(), 1));
    let symtab_idx = sections.len() as u32 + 1;
    for r in relas {
        sections[r].link = symtab_idx;
        sections[r].entsize = 24;
    }
    let _ = count;
    let mut st = Section::new(".symtab", SHT_SYMTAB, 0, syms, 8);
    st.link = symtab_idx + 1;
    st.info = first_global;
    st.entsize = 24;
    sections.push(st);
    sections.push(Section::new(".strtab", SHT_STRTAB, 0, strtab.bytes, 1));
    let mut shstr = Strings { bytes: vec![0] };
    let names: Vec<u32> = sections.iter().map(|s| shstr.add(s.name)).collect();
    let shstr_name = shstr.add(".shstrtab");
    sections.push(Section::new(".shstrtab", SHT_STRTAB, 0, shstr.bytes, 1));
    let shnum = sections.len() + 1;
    let mut out = vec![0u8; 64];
    let mut offsets = Vec::with_capacity(sections.len());
    for s in &sections {
        super::align(&mut out, s.align.max(1) as usize, 0);
        offsets.push(out.len() as u64);
        out.extend_from_slice(&s.data);
    }
    super::align(&mut out, 8, 0);
    let shoff = out.len() as u64;
    out.extend_from_slice(&[0u8; 64]);
    for (n, s) in sections.iter().enumerate() {
        let name = if n + 1 == shnum - 1 { shstr_name } else { names[n] };
        out.extend_from_slice(&name.to_le_bytes());
        out.extend_from_slice(&s.ty.to_le_bytes());
        out.extend_from_slice(&s.flags.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        out.extend_from_slice(&offsets[n].to_le_bytes());
        out.extend_from_slice(&(if s.ty == SHT_NOBITS { s.nobits } else { s.data.len() as u64 }).to_le_bytes());
        out.extend_from_slice(&s.link.to_le_bytes());
        out.extend_from_slice(&s.info.to_le_bytes());
        out.extend_from_slice(&s.align.max(1).to_le_bytes());
        out.extend_from_slice(&s.entsize.to_le_bytes());
    }
    let mut h = Vec::with_capacity(64);
    h.extend_from_slice(&[0x7f, b'E', b'L', b'F', 2, 1, 1, 0]);
    h.extend_from_slice(&[0u8; 8]);
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&machine.to_le_bytes());
    h.extend_from_slice(&1u32.to_le_bytes());
    h.extend_from_slice(&0u64.to_le_bytes());
    h.extend_from_slice(&0u64.to_le_bytes());
    h.extend_from_slice(&shoff.to_le_bytes());
    h.extend_from_slice(&0u32.to_le_bytes());
    h.extend_from_slice(&64u16.to_le_bytes());
    h.extend_from_slice(&0u16.to_le_bytes());
    h.extend_from_slice(&0u16.to_le_bytes());
    h.extend_from_slice(&64u16.to_le_bytes());
    h.extend_from_slice(&(shnum as u16).to_le_bytes());
    h.extend_from_slice(&((shnum - 1) as u16).to_le_bytes());
    out[..64].copy_from_slice(&h);
    Ok(out)
}
