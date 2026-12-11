pub mod coff;

use anyhow::{bail, Result};
use overture_fast::b3emit::backend::{Frame, ObjCode, RelocTarget as B3Target};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RelocKind {
    Abs64,
    Rel32,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Target {
    Symbol(String),
    Rdata(usize),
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
}

#[derive(Default)]
pub struct Object {
    pub funcs: Vec<Func>,
    pub rdata: Vec<Blob>,
}

impl Object {
    pub fn add_b3(&mut self, name: &str, code: ObjCode) {
        let mut blobs = std::collections::HashMap::new();
        for (idx, bytes) in code.data {
            blobs.entry(idx).or_insert_with(|| {
                self.rdata.push(Blob { bytes, align: 16 });
                self.rdata.len() - 1
            });
        }
        let mut relocs = Vec::with_capacity(code.relocs.len() + code.local_abs.len());
        for r in &code.relocs {
            let target = match r.target {
                B3Target::Name(k) => Target::Symbol(code.names[k as usize].clone()),
                B3Target::Data(d) => match blobs.get(&d) {
                    Some(b) => Target::Rdata(*b),
                    None => continue,
                },
            };
            let kind = if r.pc_relative { RelocKind::Rel32 } else { RelocKind::Abs64 };
            relocs.push(Reloc { offset: r.offset, kind, target, addend: r.addend });
        }
        for (at, to) in &code.local_abs {
            relocs.push(Reloc { offset: *at, kind: RelocKind::Abs64, target: Target::Text(*to), addend: 0 });
        }
        self.funcs.push(Func { name: name.to_string(), global: true, code: code.bytes, relocs, frame: code.frame });
    }

    pub fn is_empty(&self) -> bool {
        self.funcs.is_empty()
    }

    pub fn write(&self, format: Format) -> Result<Vec<u8>> {
        match format {
            Format::Coff => coff::write(self),
        }
    }
}

pub fn host_format() -> Result<Format> {
    if cfg!(all(windows, target_arch = "x86_64")) {
        Ok(Format::Coff)
    } else {
        bail!("the b3 backend writes COFF objects for Windows x64 only so far")
    }
}
