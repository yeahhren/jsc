use crate::bytecode::{FuncCode, Op, ScopeLayout, Template};
use crate::object::ClosureKind;
use crate::string::JsStr;
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::rc::Rc;

const MAGIC: [u8; 4] = *b"OVTI";
const VERSION: u32 = 3;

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
    selfhost: bool,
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

fn func_out(c: &FuncCode) -> WireFunc {
    WireFunc {
        name: units(&c.name),
        ops: c.ops.clone(),
        strs: c.strs.iter().map(units).collect(),
        funcs: c.funcs.iter().map(|f| func_out(f)).collect(),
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
        positions: c.positions.clone(),
        selfhost: c.selfhost,
    }
}

fn func_in(w: WireFunc, source: &Rc<str>, origin: &Rc<str>) -> Rc<FuncCode> {
    Rc::new(FuncCode {
        name: JsStr::new(w.name),
        ops: w.ops,
        strs: w.strs.into_iter().map(JsStr::new).collect(),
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
        span: (0, 0),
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
        positions: w.positions,
        origin: origin.clone(),
        native: Cell::new(None),
        fast: Cell::new(None),
        resume: Cell::new(None),
        num: Cell::new(0),
        ctor_cap: Cell::new(0),
        hot: Cell::new(0),
        selfhost: w.selfhost,
    })
}

pub fn encode(root: &Rc<FuncCode>) -> Result<Vec<u8>, String> {
    let image = WireImage {
        magic: MAGIC,
        version: VERSION,
        origin: root.origin.to_string(),
        root: func_out(root),
    };
    postcard::to_allocvec(&image).map_err(|e| format!("cannot encode bytecode image: {e}"))
}

pub fn decode(bytes: &[u8]) -> Result<Rc<FuncCode>, String> {
    let image: WireImage = postcard::from_bytes(bytes).map_err(|e| format!("cannot decode bytecode image: {e}"))?;
    if image.magic != MAGIC || image.version != VERSION {
        return Err("bytecode image has an unsupported version".into());
    }
    let source: Rc<str> = Rc::from("");
    let origin: Rc<str> = Rc::from(image.origin);
    Ok(func_in(image.root, &source, &origin))
}
