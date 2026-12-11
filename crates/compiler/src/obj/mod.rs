mod cfi;
pub mod coff;
pub mod elf;
pub mod macho;
#[cfg(test)]
mod tests;

use anyhow::{bail, Result};
use overture_fast::b3emit::backend::{Frame, ObjCode, ObjectRelocationKind as Ork, RelocTarget as B3Target};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Arch {
    X64,
    Arm64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RelocKind {
    Abs64,
    Abs32,
    Rel32,
    Branch32,
    Arm64Branch26,
    Arm64CondBranch19,
    Arm64Page21,
    Arm64AddLo12,
    Arm64LdstLo12 { scale_log2: u8 },
    Arm64MovWide { shift: u8 },
}

impl RelocKind {
    pub fn size(self) -> usize {
        match self {
            RelocKind::Abs64 => 8,
            _ => 4,
        }
    }

    pub fn arm64_imm_mask(self) -> u32 {
        match self {
            RelocKind::Arm64Branch26 => 0x03ff_ffff,
            RelocKind::Arm64CondBranch19 => 0x00ff_ffe0,
            RelocKind::Arm64Page21 => 0x60ff_ffe0,
            RelocKind::Arm64AddLo12 | RelocKind::Arm64LdstLo12 { .. } => 0x003f_fc00,
            RelocKind::Arm64MovWide { .. } => 0x001f_ffe0,
            _ => 0,
        }
    }

    fn arch(self) -> Option<Arch> {
        match self {
            RelocKind::Abs64 | RelocKind::Abs32 => None,
            RelocKind::Rel32 | RelocKind::Branch32 => Some(Arch::X64),
            _ => Some(Arch::Arm64),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Target {
    Symbol(String),
    Rdata(usize),
    Data(usize),
    Text(u32),
}

#[derive(Clone, Debug)]
pub struct Reloc {
    pub offset: u32,
    pub kind: RelocKind,
    pub target: Target,
    pub addend: i64,
}

pub struct Func {
    pub name: String,
    pub global: bool,
    pub code: Vec<u8>,
    pub relocs: Vec<Reloc>,
    pub frame: Option<Frame>,
}

pub struct Blob {
    pub bytes: Vec<u8>,
    pub align: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Coff,
    Elf,
    MachO { platform: u32, minos: u32 },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DataKind {
    Rdata,
    Data,
    Bss,
}

pub struct DataSym {
    pub name: String,
    pub global: bool,
    pub kind: DataKind,
    pub bytes: Vec<u8>,
    pub size: usize,
    pub align: u32,
    pub relocs: Vec<(u32, String, i64)>,
}

pub struct Object {
    pub arch: Arch,
    pub funcs: Vec<Func>,
    pub rdata: Vec<Blob>,
    pub data: Vec<Blob>,
    pub syms: Vec<DataSym>,
}

impl Default for Object {
    fn default() -> Self {
        Object::new(Arch::X64)
    }
}

fn x64_branch_at(code: &[u8], at: usize) -> bool {
    match at.checked_sub(1).and_then(|p| code.get(p)) {
        Some(0xe8) | Some(0xe9) => true,
        Some(b) if b & 0xf0 == 0x80 => at >= 2 && code[at - 2] == 0x0f,
        _ => false,
    }
}

fn reloc_kind(kind: Ork, code: &[u8], offset: u32) -> RelocKind {
    match kind {
        Ork::X86Rel32 | Ork::X86RipRelative32 if x64_branch_at(code, offset as usize) => RelocKind::Branch32,
        Ork::X86Rel32 | Ork::X86RipRelative32 => RelocKind::Rel32,
        Ork::X86Abs64 | Ork::Abs64 => RelocKind::Abs64,
        Ork::Abs32 => RelocKind::Abs32,
        Ork::Arm64Branch26 => RelocKind::Arm64Branch26,
        Ork::Arm64CondBranch19 => RelocKind::Arm64CondBranch19,
        Ork::Arm64AdrpPage21 => RelocKind::Arm64Page21,
        Ork::Arm64AddLo12 => RelocKind::Arm64AddLo12,
        Ork::Arm64LdrLo12 { scale_log2 } => RelocKind::Arm64LdstLo12 { scale_log2 },
        Ork::Arm64MovWide { shift } => RelocKind::Arm64MovWide { shift },
    }
}

impl Object {
    pub fn new(arch: Arch) -> Self {
        Object { arch, funcs: Vec::new(), rdata: Vec::new(), data: Vec::new(), syms: Vec::new() }
    }

    pub fn add_b3(&mut self, name: &str, code: ObjCode) -> Result<()> {
        let mut blobs = overture_fast::fxmap::HashMap::default();
        for (idx, bytes) in code.data {
            blobs.entry(idx).or_insert_with(|| {
                self.rdata.push(Blob { bytes, align: 16 });
                self.rdata.len() - 1
            });
        }
        let mut relocs = Vec::with_capacity(code.relocs.len() + code.locals.len());
        for r in &code.relocs {
            let target = match r.target {
                B3Target::Name(k) => Target::Symbol(code.names[k as usize].clone()),
                B3Target::Data(d) => match blobs.get(&d) {
                    Some(b) => Target::Rdata(*b),
                    None => continue,
                },
            };
            let kind = reloc_kind(r.kind, &code.bytes, r.offset);
            relocs.push(Reloc { offset: r.offset, kind, target, addend: r.addend });
        }
        for l in &code.locals {
            let kind = reloc_kind(l.kind, &code.bytes, l.offset);
            relocs.push(Reloc { offset: l.offset, kind, target: Target::Text(l.target), addend: 0 });
        }
        if let Some(r) = relocs.iter().find(|r| r.kind.arch().is_some_and(|a| a != self.arch)) {
            bail!("b3 output for {name} has a {:?} relocation on {:?}", r.kind, self.arch);
        }
        self.funcs.push(Func { name: name.to_string(), global: true, code: code.bytes, relocs, frame: code.frame });
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.funcs.is_empty() && self.syms.is_empty()
    }

    pub fn add_data(&mut self, name: &str, global: bool, bytes: Vec<u8>, align: u32) {
        self.syms.push(DataSym { name: name.to_string(), global, kind: DataKind::Rdata, size: bytes.len(), bytes, align, relocs: Vec::new() });
    }

    pub fn add_table(&mut self, name: &str, global: bool, bytes: Vec<u8>, align: u32, relocs: Vec<(u32, String, i64)>) {
        self.syms.push(DataSym { name: name.to_string(), global, kind: DataKind::Data, size: bytes.len(), bytes, align, relocs });
    }

    pub fn add_zeroed(&mut self, name: &str, global: bool, size: usize, align: u32) {
        self.syms.push(DataSym { name: name.to_string(), global, kind: DataKind::Bss, bytes: Vec::new(), size: size.max(1), align, relocs: Vec::new() });
    }

    pub fn write(&self, format: Format) -> Result<Vec<u8>> {
        match format {
            Format::Coff => coff::write(self),
            Format::Elf => elf::write(self),
            Format::MachO { platform, minos } => macho::write(self, platform, minos),
        }
    }

    pub(crate) fn layout(&self) -> Result<Layout<'_>> {
        let pad = if self.arch == Arch::X64 { 0xcc } else { 0 };
        let mut text = Vec::new();
        let mut starts = Vec::with_capacity(self.funcs.len());
        for f in &self.funcs {
            align(&mut text, 16, pad);
            starts.push(text.len() as u32);
            text.extend_from_slice(&f.code);
        }
        let (mut rdata, rdata_at, mut rdata_align) = pack(&self.rdata);
        let (mut data, data_at, mut data_align) = pack(&self.data);
        let mut bss = 0usize;
        let mut bss_align = 1u32;
        let mut placed = Vec::with_capacity(self.syms.len());
        let mut data_fixups = Vec::new();
        for d in &self.syms {
            let a = d.align.max(1).next_power_of_two();
            let kind = if d.kind == DataKind::Rdata && !d.relocs.is_empty() { DataKind::Data } else { d.kind };
            let (sec, at) = match kind {
                DataKind::Rdata => {
                    rdata_align = rdata_align.max(a);
                    align(&mut rdata, a as usize, 0);
                    let at = rdata.len() as u32;
                    rdata.extend_from_slice(&d.bytes);
                    (Sec::Rdata, at)
                }
                DataKind::Data => {
                    data_align = data_align.max(a);
                    align(&mut data, a as usize, 0);
                    let at = data.len() as u32;
                    data.extend_from_slice(&d.bytes);
                    (Sec::Data, at)
                }
                DataKind::Bss => {
                    bss_align = bss_align.max(a);
                    bss = bss.div_ceil(a as usize) * a as usize;
                    let at = bss as u32;
                    bss += d.size;
                    (Sec::Bss, at)
                }
            };
            for (off, target, addend) in &d.relocs {
                if *off as usize + 8 > d.bytes.len() {
                    bail!("data relocation outside {}", d.name);
                }
                data_fixups.push(Fixup { at: at + off, kind: RelocKind::Abs64, sym: Sym::Named(target.as_str()), addend: *addend });
            }
            placed.push((sec, at));
        }
        let mut fixups = Vec::new();
        for (i, f) in self.funcs.iter().enumerate() {
            let base = starts[i];
            for r in &f.relocs {
                if r.kind.arch().is_some_and(|a| a != self.arch) {
                    bail!("relocation {:?} in {} does not match {:?}", r.kind, f.name, self.arch);
                }
                let at = base + r.offset;
                if r.offset as usize + r.kind.size() > f.code.len() {
                    bail!("relocation outside {}", f.name);
                }
                let (sym, addend) = match &r.target {
                    Target::Symbol(name) => (Sym::Named(name.as_str()), r.addend),
                    Target::Rdata(b) => match rdata_at.get(*b) {
                        Some(off) => (Sym::Sec(Sec::Rdata), *off as i64 + r.addend),
                        None => bail!("relocation against missing data in {}", f.name),
                    },
                    Target::Data(b) => match data_at.get(*b) {
                        Some(off) => (Sym::Sec(Sec::Data), *off as i64 + r.addend),
                        None => bail!("relocation against missing data in {}", f.name),
                    },
                    Target::Text(to) => (Sym::Sec(Sec::Text), (base + to) as i64 + r.addend),
                };
                fixups.push(Fixup { at, kind: r.kind, sym, addend });
            }
        }
        Ok(Layout { text, starts, rdata, rdata_align, data, data_align, bss, bss_align, placed, fixups, data_fixups })
    }

    pub(crate) fn local_func(&self, name: &str) -> bool {
        self.funcs.iter().any(|f| f.name == name && !f.global)
    }

    pub(crate) fn undefined(&self) -> Vec<&str> {
        let mut defined: overture_fast::fxmap::HashSet<&str> = self.funcs.iter().map(|f| f.name.as_str()).collect();
        defined.extend(self.syms.iter().map(|d| d.name.as_str()));
        let mut out: Vec<&str> = Vec::new();
        for f in &self.funcs {
            for r in &f.relocs {
                if let Target::Symbol(n) = &r.target {
                    if defined.insert(n.as_str()) {
                        out.push(n);
                    }
                }
            }
        }
        for d in &self.syms {
            for (_, n, _) in &d.relocs {
                if defined.insert(n.as_str()) {
                    out.push(n);
                }
            }
        }
        out
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Sec {
    Text,
    Rdata,
    Data,
    Bss,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Sym<'a> {
    Named(&'a str),
    Sec(Sec),
}

pub(crate) struct Fixup<'a> {
    pub at: u32,
    pub kind: RelocKind,
    pub sym: Sym<'a>,
    pub addend: i64,
}

pub(crate) struct Layout<'a> {
    pub text: Vec<u8>,
    pub starts: Vec<u32>,
    pub rdata: Vec<u8>,
    pub rdata_align: u32,
    pub data: Vec<u8>,
    pub data_align: u32,
    pub bss: usize,
    pub bss_align: u32,
    pub placed: Vec<(Sec, u32)>,
    pub fixups: Vec<Fixup<'a>>,
    pub data_fixups: Vec<Fixup<'a>>,
}

impl Layout<'_> {
    pub fn put_data(&mut self, at: u32, v: i64) {
        let p = at as usize;
        self.data[p..p + 8].copy_from_slice(&v.to_le_bytes());
    }

    pub fn clear_imm(&mut self, at: u32, kind: RelocKind) {
        let p = at as usize;
        let mask = kind.arm64_imm_mask();
        if mask != 0 {
            let w = u32::from_le_bytes(self.text[p..p + 4].try_into().unwrap()) & !mask;
            self.text[p..p + 4].copy_from_slice(&w.to_le_bytes());
        } else {
            self.put(at, kind, 0);
        }
    }

    pub fn put(&mut self, at: u32, kind: RelocKind, v: i64) {
        let p = at as usize;
        match kind.size() {
            8 => self.text[p..p + 8].copy_from_slice(&v.to_le_bytes()),
            _ => self.text[p..p + 4].copy_from_slice(&(v as i32).to_le_bytes()),
        }
    }

    pub fn word(&self, at: u32) -> u32 {
        let p = at as usize;
        u32::from_le_bytes(self.text[p..p + 4].try_into().unwrap())
    }
}

pub(crate) fn align(v: &mut Vec<u8>, to: usize, fill: u8) {
    while v.len() % to != 0 {
        v.push(fill);
    }
}

fn pack(blobs: &[Blob]) -> (Vec<u8>, Vec<u32>, u32) {
    let mut out = Vec::new();
    let mut at = Vec::with_capacity(blobs.len());
    let mut max = 1u32;
    for b in blobs {
        let a = b.align.max(1).next_power_of_two();
        max = max.max(a);
        align(&mut out, a as usize, 0);
        at.push(out.len() as u32);
        out.extend_from_slice(&b.bytes);
    }
    (out, at, max)
}

pub const PLATFORM_MACOS: u32 = 1;
pub const PLATFORM_IOS: u32 = 2;

pub fn format_for(triple: &target_lexicon::Triple) -> Result<(Format, Arch)> {
    use target_lexicon::{Architecture, BinaryFormat, OperatingSystem};
    let arch = match triple.architecture {
        Architecture::X86_64 => Arch::X64,
        Architecture::Aarch64(_) => Arch::Arm64,
        a => bail!("the b3 backend has no object writer for {a}"),
    };
    let format = match triple.binary_format {
        BinaryFormat::Coff => Format::Coff,
        BinaryFormat::Elf => Format::Elf,
        BinaryFormat::Macho => {
            let ios = matches!(triple.operating_system, OperatingSystem::IOS(_));
            let minos = match (ios, arch) {
                (true, _) => 14 << 16,
                (false, Arch::Arm64) => 11 << 16,
                (false, Arch::X64) => (10 << 16) | (13 << 8),
            };
            Format::MachO { platform: if ios { PLATFORM_IOS } else { PLATFORM_MACOS }, minos }
        }
        f => bail!("the b3 backend has no object writer for {f}"),
    };
    if format == Format::Coff && arch != Arch::X64 {
        bail!("the b3 backend writes COFF objects for x64 only");
    }
    Ok((format, arch))
}
