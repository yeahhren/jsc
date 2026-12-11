use crate::bytecode::{FuncCode, Op, ScopeLayout, Template};
use crate::object::ClosureKind;
use crate::string::JsStr;
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::OnceLock;

const MAGIC: [u8; 4] = *b"OVTI";
const VERSION: u32 = 5;

static TEXT: OnceLock<&'static [u8]> = OnceLock::new();

#[derive(Serialize, Deserialize)]
struct WireLayout {
    konst: Vec<u8>,
    names: Vec<Vec<u16>>,
    tdz: Vec<bool>,
    var_scope: bool,
}

#[derive(Serialize, Deserialize)]
struct WireTemplate {
    cooked: Vec<Option<Vec<u16>>>,
    raw: Vec<Vec<u16>>,
}

#[derive(Serialize, Deserialize)]
struct WireFunc {
    name: Vec<u16>,
    ops: Vec<Op>,
    strs: Vec<Vec<u16>>,
    funcs: Vec<WireFunc>,
    layouts: Vec<WireLayout>,
    templates: Vec<WireTemplate>,
    kind: ClosureKind,
    strict: bool,
    param_count: u32,
    fn_layout: WireLayout,
    has_fields: bool,
    this_slot: Option<u32>,
    new_target_slot: Option<u32>,
    home_slot: Option<u32>,
    func_slot: Option<u32>,
    args_slot: Option<u32>,
    param_slots: Vec<u32>,
    simple_params: bool,
    self_slot: Option<u32>,
    positions: Vec<(u32, u32, u32)>,
    inl: Vec<(u32, u32, u32, u32, u32)>,
    selfhost: bool,
    span: (u32, u32),
}

#[derive(Serialize, Deserialize)]
struct WireImage {
    magic: [u8; 4],
    version: u32,
    origin: String,
    root: WireFunc,
}

fn units(s: &JsStr) -> Vec<u16> {
    s.units().to_vec()
}

fn layout_out(l: &ScopeLayout) -> WireLayout {
    WireLayout { konst: l.konst.clone(), names: l.names.iter().map(units).collect(), tdz: l.tdz.clone(), var_scope: l.var_scope }
}

fn layout_in(l: WireLayout) -> Rc<ScopeLayout> {
    Rc::new(ScopeLayout { konst: l.konst, names: l.names.into_iter().map(JsStr::new).collect(), tdz: l.tdz, var_scope: l.var_scope })
}

struct Text<'a> {
    source: &'a Rc<str>,
    runs: Vec<(u32, u32, u32)>,
}

impl Text<'_> {
    fn keeps(&self, c: &FuncCode) -> bool {
        Rc::ptr_eq(&c.source, self.source) && !c.origin.starts_with("native:") && c.span.0 < c.span.1 && self.source.get(c.span.0 as usize..c.span.1 as usize).is_some()
    }

    fn collect(&self, c: &FuncCode, root: bool, out: &mut Vec<(u32, u32)>) {
        if !root && self.keeps(c) {
            out.push(c.span);
        }
        for f in &c.funcs {
            self.collect(f, false, out);
        }
    }

    fn map(&self, c: &FuncCode) -> (u32, u32) {
        if !self.keeps(c) {
            return (0, 0);
        }
        let (s, e) = c.span;
        let i = self.runs.partition_point(|r| r.0 <= s);
        match i.checked_sub(1).map(|i| self.runs[i]) {
            Some((rs, re, base)) if e <= re => (base + (s - rs), base + (e - rs)),
            _ => (0, 0),
        }
    }
}

fn text_of(root: &FuncCode) -> (Text<'_>, Vec<u8>) {
    let mut t = Text { source: &root.source, runs: Vec::new() };
    let mut spans = Vec::new();
    t.collect(root, true, &mut spans);
    spans.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::new();
    for (s, e) in spans {
        match merged.last_mut() {
            Some(last) if s <= last.1 => last.1 = last.1.max(e),
            _ => merged.push((s, e)),
        }
    }
    let mut bytes = Vec::new();
    for (s, e) in merged {
        t.runs.push((s, e, bytes.len() as u32));
        bytes.extend_from_slice(&root.source.as_bytes()[s as usize..e as usize]);
    }
    (t, bytes)
}

pub fn image_text(span: (u32, u32)) -> Option<&'static str> {
    let bytes = TEXT.get()?.get(span.0 as usize..span.1 as usize)?;
    std::str::from_utf8(bytes).ok()
}

fn func_out(c: &FuncCode, t: &Text) -> WireFunc {
    WireFunc {
        name: units(&c.name),
        ops: c.ops.clone(),
        strs: c.strs.iter().map(units).collect(),
        funcs: c.funcs.iter().map(|f| func_out(f, t)).collect(),
        layouts: c.layouts.iter().map(|l| layout_out(l)).collect(),
        templates: c
            .templates
            .iter()
            .map(|t| WireTemplate { cooked: t.cooked.iter().map(|x| x.as_ref().map(units)).collect(), raw: t.raw.iter().map(units).collect() })
            .collect(),
        kind: c.kind,
        strict: c.strict,
        param_count: c.param_count,
        fn_layout: layout_out(&c.fn_layout),
        has_fields: c.has_fields,
        this_slot: c.this_slot,
        new_target_slot: c.new_target_slot,
        home_slot: c.home_slot,
        func_slot: c.func_slot,
        args_slot: c.args_slot,
        param_slots: c.param_slots.clone(),
        simple_params: c.simple_params,
        self_slot: c.self_slot,
        positions: pack_positions(&c.positions),
        inl: c.inl.iter().map(|r| (r.pc, r.fi, r.line, r.col, r.site)).collect(),
        selfhost: c.selfhost,
        span: t.map(c),
    }
}

fn func_in(w: WireFunc, source: &Rc<str>, origin: &Rc<str>) -> Rc<FuncCode> {
    let code = Rc::new(FuncCode {
        name: JsStr::new(w.name),
        ops: w.ops,
        strs: w.strs.into_iter().map(|u| JsStr::new(u).atomize()).collect(),
        funcs: w.funcs.into_iter().map(|f| func_in(f, source, origin)).collect(),
        layouts: w.layouts.into_iter().map(layout_in).collect(),
        templates: w
            .templates
            .into_iter()
            .map(|t| Template { cooked: t.cooked.into_iter().map(|x| x.map(JsStr::new)).collect(), raw: t.raw.into_iter().map(JsStr::new).collect() })
            .collect(),
        kind: w.kind,
        strict: w.strict,
        param_count: w.param_count,
        fn_layout: layout_in(w.fn_layout),
        source: source.clone(),
        span: w.span,
        is_class_constructor: matches!(w.kind, ClosureKind::ClassConstructor | ClosureKind::DerivedConstructor),
        has_fields: w.has_fields,
        this_slot: w.this_slot,
        new_target_slot: w.new_target_slot,
        home_slot: w.home_slot,
        func_slot: w.func_slot,
        args_slot: w.args_slot,
        param_slots: w.param_slots,
        simple_params: w.simple_params,
        self_slot: w.self_slot,
        positions: unpack_positions(w.positions),
        inl: w.inl.into_iter().map(|(pc, fi, line, col, site)| crate::bytecode::InlRow { pc, fi, line, col, site }).collect(),
        origin: origin.clone(),
        native: Cell::new(None),
        fast: Cell::new(None),
        resume: Cell::new(None),
        num: Cell::new(0),
        ctor_cap: Cell::new(0),
        hot: Cell::new(0),
        selfhost: w.selfhost,
    });
    code.perm_strs();
    code
}

fn pack_positions(p: &[(u32, u32, u32)]) -> Vec<(u32, u32, u32)> {
    let (mut pc, mut line) = (0u32, 0u32);
    p.iter()
        .map(|&(a, l, c)| {
            let d = l.wrapping_sub(line) as i32;
            let r = (a.wrapping_sub(pc), ((d << 1) ^ (d >> 31)) as u32, c);
            pc = a;
            line = l;
            r
        })
        .collect()
}

fn unpack_positions(p: Vec<(u32, u32, u32)>) -> Vec<(u32, u32, u32)> {
    let (mut pc, mut line) = (0u32, 0u32);
    p.into_iter()
        .map(|(a, d, c)| {
            pc = pc.wrapping_add(a);
            line = line.wrapping_add(((d >> 1) as i32 ^ -((d & 1) as i32)) as u32);
            (pc, line, c)
        })
        .collect()
}

pub fn encode(root: &Rc<FuncCode>) -> Result<Vec<u8>, String> {
    let (t, text) = text_of(root);
    let image = WireImage {
        magic: MAGIC,
        version: VERSION,
        origin: root.origin.to_string(),
        root: func_out(root, &t),
    };
    let mut out = postcard::to_allocvec(&image).map_err(|e| format!("cannot encode bytecode image: {e}"))?;
    out.extend_from_slice(&text);
    Ok(out)
}

pub fn decode(bytes: &'static [u8]) -> Result<Rc<FuncCode>, String> {
    let (image, text): (WireImage, &'static [u8]) = postcard::take_from_bytes(bytes).map_err(|e| format!("cannot decode bytecode image: {e}"))?;
    if image.magic != MAGIC || image.version != VERSION {
        return Err("bytecode image has an unsupported version".into());
    }
    let _ = TEXT.set(text);
    let source: Rc<str> = Rc::from("");
    let origin: Rc<str> = Rc::from(image.origin);
    Ok(func_in(image.root, &source, &origin))
}
