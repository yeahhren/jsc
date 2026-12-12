use super::{align, Arch, Object, RelocKind, Sec, Sym};
use anyhow::{bail, Result};
use overture_fast::fxmap::HashMap;

const MACHINE_AMD64: u16 = 0x8664;
const REL_ADDR64: u16 = 0x0001;
const REL_ADDR32: u16 = 0x0002;
const REL_ADDR32NB: u16 = 0x0003;
const REL_REL32: u16 = 0x0004;
const SCN_TEXT: u32 = 0x6050_0020;
const SCN_RDATA: u32 = 0x4000_0040;
const SCN_XDATA: u32 = 0x4030_0040;
const SCN_DATA: u32 = 0xc000_0040;
const SCN_BSS: u32 = 0xc000_0080;
const SCN_NRELOC_OVFL: u32 = 0x0100_0000;
const CLASS_EXTERNAL: u8 = 2;
const CLASS_STATIC: u8 = 3;
const TYPE_FUNCTION: u16 = 0x20;

struct Section {
    name: &'static str,
    flags: u32,
    data: Vec<u8>,
    size: u32,
    relocs: Vec<(u32, u32, u16)>,
}

fn section(name: &'static str, flags: u32, data: Vec<u8>) -> Section {
    Section { name, flags, size: data.len() as u32, data, relocs: Vec::new() }
}

struct Symbols {
    table: Vec<u8>,
    strings: Vec<u8>,
    count: u32,
    by_name: HashMap<String, u32>,
}

impl Symbols {
    fn new() -> Self {
        Symbols { table: Vec::new(), strings: Vec::new(), count: 0, by_name: HashMap::default() }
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

fn align_flag(a: u32) -> u32 {
    (a.clamp(1, 8192).trailing_zeros() + 1) << 20
}

fn section_aux(sec: &Section) -> [u8; 18] {
    let mut a = [0u8; 18];
    a[0..4].copy_from_slice(&sec.size.to_le_bytes());
    a[4..6].copy_from_slice(&(sec.relocs.len().min(0xffff) as u16).to_le_bytes());
    a
}

pub fn write(obj: &Object) -> Result<Vec<u8>> {
    if obj.arch != Arch::X64 {
        bail!("the COFF writer supports x64 only");
    }
    let mut lay = obj.layout()?;
    let mut xdata = section(".xdata", SCN_XDATA, Vec::new());
    let pdata = section(".pdata", SCN_XDATA, Vec::new());
    let starts = lay.starts.clone();
    let mut unwinds: Vec<(usize, u32)> = Vec::new();
    for (i, f) in obj.funcs.iter().enumerate() {
        if let Some(info) = f.frame.as_ref().and_then(overture_fast::r6emit::unwind::win64) {
            align(&mut xdata.data, 4, 0);
            unwinds.push((i, xdata.data.len() as u32));
            xdata.data.extend_from_slice(&info);
        }
    }
    let fixups = std::mem::take(&mut lay.fixups);
    let mut text_relocs = Vec::with_capacity(fixups.len());
    let data_fixups = std::mem::take(&mut lay.data_fixups);
    for fx in &data_fixups {
        lay.put_data(fx.at, fx.addend);
    }
    let mut used = [true, false, !data_fixups.is_empty()];
    for fx in &fixups {
        match fx.sym {
            Sym::Sec(Sec::Rdata) => used[1] = true,
            Sym::Sec(Sec::Data) => used[2] = true,
            _ => {}
        }
        let ty = match fx.kind {
            RelocKind::Abs64 => REL_ADDR64,
            RelocKind::Abs32 => REL_ADDR32,
            RelocKind::Rel32 | RelocKind::Branch32 => REL_REL32,
            k => bail!("relocation {k:?} is not valid in a COFF x64 object"),
        };
        lay.put(fx.at, fx.kind, fx.addend);
        text_relocs.push((fx.at, fx.sym, ty));
    }
    let mut sections: Vec<Section> = vec![section(".text", SCN_TEXT, std::mem::take(&mut lay.text))];
    let rdata_idx = if used[1] || !lay.rdata.is_empty() {
        sections.push(section(".rdata", SCN_RDATA | align_flag(lay.rdata_align), std::mem::take(&mut lay.rdata)));
        Some(sections.len() - 1)
    } else {
        None
    };
    let data_idx = if used[2] || !lay.data.is_empty() {
        sections.push(section(".data", SCN_DATA | align_flag(lay.data_align), std::mem::take(&mut lay.data)));
        Some(sections.len() - 1)
    } else {
        None
    };
    let bss_idx = if lay.bss > 0 {
        let mut b = section(".bss", SCN_BSS | align_flag(lay.bss_align), Vec::new());
        b.size = lay.bss as u32;
        sections.push(b);
        Some(sections.len() - 1)
    } else {
        None
    };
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
    for (i, f) in obj.funcs.iter().enumerate() {
        let class = if f.global { CLASS_EXTERNAL } else { CLASS_STATIC };
        let idx = syms.add(&f.name, starts[i], 1, TYPE_FUNCTION, class, None);
        syms.by_name.insert(f.name.clone(), idx);
    }
    for (d, (sec, at)) in obj.syms.iter().zip(lay.placed.iter()) {
        let n = match sec {
            Sec::Rdata => rdata_idx,
            Sec::Data => data_idx,
            Sec::Bss => bss_idx,
            Sec::Text => None,
        };
        let Some(n) = n else { bail!("data symbol {} has no section", d.name) };
        let class = if d.global { CLASS_EXTERNAL } else { CLASS_STATIC };
        let idx = syms.add(&d.name, *at, n as i16 + 1, 0, class, None);
        syms.by_name.insert(d.name.clone(), idx);
    }
    let sec_index = |s: Sec| match s {
        Sec::Text => Some(0),
        Sec::Rdata => rdata_idx,
        Sec::Data => data_idx,
        Sec::Bss => bss_idx,
    };
    for (at, sym, ty) in text_relocs {
        let idx = match sym {
            Sym::Named(n) => syms.external(n),
            Sym::Sec(s) => sec_sym[sec_index(s).unwrap()],
        };
        sections[0].relocs.push((at, idx, ty));
    }
    if let Some(di) = data_idx {
        for fx in &data_fixups {
            let idx = match fx.sym {
                Sym::Named(n) => syms.external(n),
                Sym::Sec(s) => sec_sym[sec_index(s).unwrap()],
            };
            sections[di].relocs.push((fx.at, idx, REL_ADDR64));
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
    for s in sections.iter_mut().filter(|s| s.flags & SCN_BSS != SCN_BSS) {
        s.size = s.data.len() as u32;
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
        out.extend_from_slice(&s.size.to_le_bytes());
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
