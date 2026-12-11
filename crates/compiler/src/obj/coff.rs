use super::{Object, RelocKind, Target};
use anyhow::{bail, Result};
use std::collections::HashMap;

const MACHINE_AMD64: u16 = 0x8664;
const REL_ADDR64: u16 = 0x0001;
const REL_ADDR32NB: u16 = 0x0003;
const REL_REL32: u16 = 0x0004;
const SCN_TEXT: u32 = 0x6050_0020;
const SCN_RDATA: u32 = 0x4050_0040;
const SCN_XDATA: u32 = 0x4030_0040;
const SCN_NRELOC_OVFL: u32 = 0x0100_0000;
const CLASS_EXTERNAL: u8 = 2;
const CLASS_STATIC: u8 = 3;
const TYPE_FUNCTION: u16 = 0x20;

struct Section {
    name: &'static str,
    flags: u32,
    data: Vec<u8>,
    relocs: Vec<(u32, u32, u16)>,
}

struct Symbols {
    table: Vec<u8>,
    strings: Vec<u8>,
    count: u32,
    by_name: HashMap<String, u32>,
}

impl Symbols {
    fn new() -> Self {
        Symbols { table: Vec::new(), strings: Vec::new(), count: 0, by_name: HashMap::new() }
    }

    fn name(&mut self, name: &str) -> [u8; 8] {
        let mut out = [0u8; 8];
        if name.len() <= 8 {
            out[..name.len()].copy_from_slice(name.as_bytes());
        } else {
            let off = 4 + self.strings.len() as u32;
            self.strings.extend_from_slice(name.as_bytes());
            self.strings.push(0);
            out[4..].copy_from_slice(&off.to_le_bytes());
        }
        out
    }

    fn add(&mut self, name: &str, value: u32, section: i16, ty: u16, class: u8, aux: Option<[u8; 18]>) -> u32 {
        let idx = self.count;
        let n = self.name(name);
        self.table.extend_from_slice(&n);
        self.table.extend_from_slice(&value.to_le_bytes());
        self.table.extend_from_slice(&section.to_le_bytes());
        self.table.extend_from_slice(&ty.to_le_bytes());
        self.table.push(class);
        self.table.push(aux.is_some() as u8);
        self.count += 1;
        if let Some(a) = aux {
            self.table.extend_from_slice(&a);
            self.count += 1;
        }
        idx
    }

    fn external(&mut self, name: &str) -> u32 {
        if let Some(i) = self.by_name.get(name) {
            return *i;
        }
        let i = self.add(name, 0, 0, TYPE_FUNCTION, CLASS_EXTERNAL, None);
        self.by_name.insert(name.to_string(), i);
        i
    }
}

fn align(v: &mut Vec<u8>, to: usize, fill: u8) {
    while v.len() % to != 0 {
        v.push(fill);
    }
}

fn section_aux(sec: &Section) -> [u8; 18] {
    let mut a = [0u8; 18];
    a[0..4].copy_from_slice(&(sec.data.len() as u32).to_le_bytes());
    a[4..6].copy_from_slice(&(sec.relocs.len().min(0xffff) as u16).to_le_bytes());
    a
}

pub fn write(obj: &Object) -> Result<Vec<u8>> {
    let mut text = Section { name: ".text", flags: SCN_TEXT, data: Vec::new(), relocs: Vec::new() };
    let mut rdata = Section { name: ".rdata", flags: SCN_RDATA, data: Vec::new(), relocs: Vec::new() };
    let mut xdata = Section { name: ".xdata", flags: SCN_XDATA, data: Vec::new(), relocs: Vec::new() };
    let pdata = Section { name: ".pdata", flags: SCN_XDATA, data: Vec::new(), relocs: Vec::new() };
    let mut starts = Vec::with_capacity(obj.funcs.len());
    for f in &obj.funcs {
        align(&mut text.data, 16, 0xcc);
        starts.push(text.data.len() as u32);
        text.data.extend_from_slice(&f.code);
    }
    let mut blob_at = Vec::with_capacity(obj.rdata.len());
    for b in &obj.rdata {
        align(&mut rdata.data, b.align.max(1) as usize, 0);
        blob_at.push(rdata.data.len() as u32);
        rdata.data.extend_from_slice(&b.bytes);
    }
    let mut unwinds: Vec<(usize, u32)> = Vec::new();
    for (i, f) in obj.funcs.iter().enumerate() {
        if let Some(info) = f.frame.as_ref().and_then(overture_fast::b3emit::unwind::win64) {
            align(&mut xdata.data, 4, 0);
            unwinds.push((i, xdata.data.len() as u32));
            xdata.data.extend_from_slice(&info);
        }
    }
    let mut sections: Vec<Section> = vec![text];
    let rdata_idx = if rdata.data.is_empty() { None } else { sections.push(rdata); Some(sections.len() - 1) };
    let unwind_idx = if unwinds.is_empty() {
        None
    } else {
        sections.push(xdata);
        sections.push(pdata);
        Some(sections.len() - 2)
    };
    let mut syms = Symbols::new();
    let mut sec_sym = Vec::with_capacity(sections.len());
    for (n, s) in sections.iter().enumerate() {
        sec_sym.push(syms.add(s.name, 0, n as i16 + 1, 0, CLASS_STATIC, Some([0; 18])));
    }
    let mut fn_sym = Vec::with_capacity(obj.funcs.len());
    for (i, f) in obj.funcs.iter().enumerate() {
        let class = if f.global { CLASS_EXTERNAL } else { CLASS_STATIC };
        let idx = syms.add(&f.name, starts[i], 1, TYPE_FUNCTION, class, None);
        syms.by_name.insert(f.name.clone(), idx);
        fn_sym.push(idx);
    }
    for (i, f) in obj.funcs.iter().enumerate() {
        let base = starts[i];
        for r in &f.relocs {
            let at = base + r.offset;
            let (sym, addend) = match &r.target {
                Target::Symbol(name) => (syms.external(name), r.addend),
                Target::Rdata(b) => match (rdata_idx, blob_at.get(*b)) {
                    (Some(ri), Some(off)) => (sec_sym[ri], *off as i64 + r.addend),
                    _ => bail!("relocation against missing data in {}", f.name),
                },
                Target::Text(to) => (sec_sym[0], (base + to) as i64 + r.addend),
            };
            let p = at as usize;
            let ty = match r.kind {
                RelocKind::Abs64 => {
                    if p + 8 > sections[0].data.len() {
                        bail!("relocation outside {}", f.name);
                    }
                    sections[0].data[p..p + 8].copy_from_slice(&addend.to_le_bytes());
                    REL_ADDR64
                }
                RelocKind::Rel32 => {
                    if p + 4 > sections[0].data.len() {
                        bail!("relocation outside {}", f.name);
                    }
                    sections[0].data[p..p + 4].copy_from_slice(&(addend as i32).to_le_bytes());
                    REL_REL32
                }
            };
            sections[0].relocs.push((at, sym, ty));
        }
    }
    if let Some(xi) = unwind_idx {
        let pi = xi + 1;
        for (i, xoff) in &unwinds {
            let f = &obj.funcs[*i];
            let begin = starts[*i];
            let end = begin + f.code.len() as u32;
            let at = sections[pi].data.len() as u32;
            for v in [begin, end, *xoff] {
                sections[pi].data.extend_from_slice(&v.to_le_bytes());
            }
            sections[pi].relocs.push((at, sec_sym[0], REL_ADDR32NB));
            sections[pi].relocs.push((at + 4, sec_sym[0], REL_ADDR32NB));
            sections[pi].relocs.push((at + 8, sec_sym[xi], REL_ADDR32NB));
        }
    }
    let mut symtab = std::mem::take(&mut syms.table);
    for (n, s) in sections.iter().enumerate() {
        let at = (sec_sym[n] as usize + 1) * 18;
        symtab[at..at + 18].copy_from_slice(&section_aux(s));
    }
    let nsec = sections.len();
    let mut out = Vec::new();
    let header_end = 20 + 40 * nsec;
    let mut cursor = header_end;
    let mut layout = Vec::with_capacity(nsec);
    for s in &sections {
        let raw = cursor;
        cursor += s.data.len();
        let rel = cursor;
        let nrel = s.relocs.len() + (s.relocs.len() > 0xffff) as usize;
        cursor += nrel * 10;
        layout.push((raw, rel, nrel));
    }
    let symptr = cursor;
    out.extend_from_slice(&MACHINE_AMD64.to_le_bytes());
    out.extend_from_slice(&(nsec as u16).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(symptr as u32).to_le_bytes());
    out.extend_from_slice(&syms.count.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    for (n, s) in sections.iter().enumerate() {
        let (raw, rel, nrel) = layout[n];
        let mut name = [0u8; 8];
        name[..s.name.len()].copy_from_slice(s.name.as_bytes());
        out.extend_from_slice(&name);
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(s.data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(if s.data.is_empty() { 0 } else { raw as u32 }).to_le_bytes());
        out.extend_from_slice(&(if nrel == 0 { 0 } else { rel as u32 }).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(nrel.min(0xffff) as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        let flags = if nrel > 0xffff { s.flags | SCN_NRELOC_OVFL } else { s.flags };
        out.extend_from_slice(&flags.to_le_bytes());
    }
    for (n, s) in sections.iter().enumerate() {
        debug_assert_eq!(out.len(), layout[n].0);
        out.extend_from_slice(&s.data);
        if s.relocs.len() > 0xffff {
            out.extend_from_slice(&(layout[n].2 as u32).to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
        }
        for (at, sym, ty) in &s.relocs {
            out.extend_from_slice(&at.to_le_bytes());
            out.extend_from_slice(&sym.to_le_bytes());
            out.extend_from_slice(&ty.to_le_bytes());
        }
    }
    out.extend_from_slice(&symtab);
    out.extend_from_slice(&(4 + syms.strings.len() as u32).to_le_bytes());
    out.extend_from_slice(&syms.strings);
    Ok(out)
}
