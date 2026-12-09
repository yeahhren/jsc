use crate::types::*;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use wasmparser as wp;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Ty {
    I32,
    I64,
    F32,
    F64,
    FuncRef,
}

impl Ty {
    pub(crate) fn public(self) -> Option<ValType> {
        match self {
            Ty::I32 => Some(ValType::I32),
            Ty::I64 => Some(ValType::I64),
            Ty::F32 => Some(ValType::F32),
            Ty::F64 => Some(ValType::F64),
            Ty::FuncRef => None,
        }
    }
}

pub(crate) fn intern_type(ft: &FuncType) -> u64 {
    static TABLE: OnceLock<Mutex<HashMap<FuncType, u64>>> = OnceLock::new();
    let m = TABLE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut g = match m.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    };
    let next = g.len() as u64 + 1;
    *g.entry(ft.clone()).or_insert(next)
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum ConstInit {
    I32(i32),
    I64(i64),
    F32(u32),
    F64(u64),
    GlobalGet(u32),
    RefNull,
    RefFunc(u32),
}

#[derive(Clone, Debug)]
pub(crate) struct TableTy {
    pub min: u32,
    pub max: Option<u32>,
}

#[derive(Clone, Debug)]
pub(crate) struct MemTy {
    pub min: u32,
    pub max: Option<u32>,
}

#[derive(Clone, Debug)]
pub(crate) struct GlobalTy {
    pub ty: ValType,
    pub mutable: bool,
}

pub(crate) enum ElemMode {
    Active { table: u32, offset: ConstInit },
    Passive,
    Declared,
}

pub(crate) struct ElemSeg {
    pub mode: ElemMode,
    pub items: Vec<Option<ConstInit>>,
}

pub(crate) enum DataMode {
    Active { memory: u32, offset: ConstInit },
    Passive,
}

pub(crate) struct DataSeg {
    pub mode: DataMode,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ExportKind {
    Func,
    Table,
    Memory,
    Global,
}

pub(crate) struct ExportInfo {
    pub name: String,
    pub kind: ExportKind,
    pub index: u32,
}

pub(crate) enum ImportKind {
    Func(u32),
    Table(TableTy),
    Memory(MemTy),
    Global(GlobalTy),
}

pub(crate) struct ImportInfo {
    pub module: String,
    pub name: String,
    pub kind: ImportKind,
}

#[derive(Default)]
pub(crate) struct ModuleInfo {
    pub types: Vec<FuncType>,
    pub type_ids: Vec<u64>,
    pub func_types: Vec<u32>,
    pub n_func_imports: usize,
    pub tables: Vec<TableTy>,
    pub n_table_imports: usize,
    pub memories: Vec<MemTy>,
    pub n_mem_imports: usize,
    pub globals: Vec<GlobalTy>,
    pub n_global_imports: usize,
    pub global_inits: Vec<ConstInit>,
    pub imports: Vec<ImportInfo>,
    pub exports: Vec<ExportInfo>,
    pub start: Option<u32>,
    pub elems: Vec<ElemSeg>,
    pub datas: Vec<DataSeg>,
    pub customs: Vec<(String, Vec<u8>)>,
    pub declared_funcs: Vec<u32>,
}

impl ModuleInfo {
    pub(crate) fn sig_of_func(&self, f: u32) -> &FuncType {
        &self.types[self.func_types[f as usize] as usize]
    }

    pub(crate) fn type_id_of_func(&self, f: u32) -> u64 {
        self.type_ids[self.func_types[f as usize] as usize]
    }
}

pub(crate) fn features() -> wp::WasmFeatures {
    let mut f = wp::WasmFeatures::WASM2;
    f.remove(wp::WasmFeatures::SIMD);
    f
}

fn cerr<E: std::fmt::Display>(e: E) -> CompileError {
    CompileError(e.to_string())
}

fn conv_valtype(t: wp::ValType) -> Result<Ty, CompileError> {
    match t {
        wp::ValType::I32 => Ok(Ty::I32),
        wp::ValType::I64 => Ok(Ty::I64),
        wp::ValType::F32 => Ok(Ty::F32),
        wp::ValType::F64 => Ok(Ty::F64),
        wp::ValType::Ref(r) if r.is_func_ref() => Ok(Ty::FuncRef),
        other => Err(CompileError(format!("unsupported value type {other:?}"))),
    }
}

fn conv_public(t: wp::ValType) -> Result<ValType, CompileError> {
    conv_valtype(t)?.public().ok_or_else(|| CompileError("funcref globals are unsupported".to_string()))
}

fn const_init(e: &wp::ConstExpr<'_>) -> Result<ConstInit, CompileError> {
    let mut r = e.get_operators_reader();
    let mut out = None;
    loop {
        let op = r.read().map_err(cerr)?;
        match op {
            wp::Operator::End => break,
            wp::Operator::I32Const { value } => out = Some(ConstInit::I32(value)),
            wp::Operator::I64Const { value } => out = Some(ConstInit::I64(value)),
            wp::Operator::F32Const { value } => out = Some(ConstInit::F32(value.bits())),
            wp::Operator::F64Const { value } => out = Some(ConstInit::F64(value.bits())),
            wp::Operator::GlobalGet { global_index } => out = Some(ConstInit::GlobalGet(global_index)),
            wp::Operator::RefNull { .. } => out = Some(ConstInit::RefNull),
            wp::Operator::RefFunc { function_index } => out = Some(ConstInit::RefFunc(function_index)),
            other => return Err(CompileError(format!("unsupported constant expression operator {other:?}"))),
        }
    }
    out.ok_or_else(|| CompileError("empty constant expression".to_string()))
}

fn lim32(v: u64) -> Result<u32, CompileError> {
    u32::try_from(v).map_err(|_| CompileError("limit too large".to_string()))
}

fn table_ty(t: &wp::TableType) -> Result<TableTy, CompileError> {
    if !t.element_type.is_func_ref() {
        return Err(CompileError("only funcref tables are supported".to_string()));
    }
    if t.table64 {
        return Err(CompileError("64-bit tables are unsupported".to_string()));
    }
    Ok(TableTy { min: lim32(t.initial)?, max: t.maximum.map(lim32).transpose()? })
}

fn mem_ty(m: &wp::MemoryType) -> Result<MemTy, CompileError> {
    if m.memory64 || m.shared || m.page_size_log2.is_some() {
        return Err(CompileError("unsupported memory type".to_string()));
    }
    Ok(MemTy { min: lim32(m.initial)?, max: m.maximum.map(lim32).transpose()? })
}

pub(crate) fn parse(bytes: &[u8]) -> Result<(ModuleInfo, Vec<wp::FunctionBody<'_>>), CompileError> {
    let mut info = ModuleInfo::default();
    let mut bodies = Vec::new();
    let mut defined_funcs: Vec<u32> = Vec::new();
    for payload in wp::Parser::new(0).parse_all(bytes) {
        match payload.map_err(cerr)? {
            wp::Payload::TypeSection(r) => {
                for rg in r {
                    for st in rg.map_err(cerr)?.into_types() {
                        match st.composite_type.inner {
                            wp::CompositeInnerType::Func(ft) => {
                                let mut params = Vec::new();
                                for t in ft.params() {
                                    params.push(conv_public(*t)?);
                                }
                                let mut results = Vec::new();
                                for t in ft.results() {
                                    results.push(conv_public(*t)?);
                                }
                                let sig = FuncType { params, results };
                                if sig.results.len() > crate::runtime::MAX_RESULTS {
                                    return Err(CompileError("too many results".to_string()));
                                }
                                let id = intern_type(&sig);
                                info.type_ids.push(id);
                                info.types.push(sig);
                            }
                            _ => return Err(CompileError("unsupported composite type".to_string())),
                        }
                    }
                }
            }
            wp::Payload::ImportSection(r) => {
                {
                    for imp in r.into_imports() {
                        let imp = imp.map_err(cerr)?;
                        let kind = match imp.ty {
                            wp::TypeRef::Func(t) | wp::TypeRef::FuncExact(t) => {
                                info.func_types.push(t);
                                info.n_func_imports += 1;
                                ImportKind::Func(t)
                            }
                            wp::TypeRef::Table(t) => {
                                let tt = table_ty(&t)?;
                                info.tables.push(tt.clone());
                                info.n_table_imports += 1;
                                ImportKind::Table(tt)
                            }
                            wp::TypeRef::Memory(m) => {
                                let mt = mem_ty(&m)?;
                                info.memories.push(mt.clone());
                                info.n_mem_imports += 1;
                                ImportKind::Memory(mt)
                            }
                            wp::TypeRef::Global(g) => {
                                let gt = GlobalTy { ty: conv_public(g.content_type)?, mutable: g.mutable };
                                info.globals.push(gt.clone());
                                info.n_global_imports += 1;
                                ImportKind::Global(gt)
                            }
                            wp::TypeRef::Tag(_) => return Err(CompileError("tags are unsupported".to_string())),
                        };
                        info.imports.push(ImportInfo { module: imp.module.to_string(), name: imp.name.to_string(), kind });
                    }
                }
            }
            wp::Payload::FunctionSection(r) => {
                for t in r {
                    let t = t.map_err(cerr)?;
                    info.func_types.push(t);
                    defined_funcs.push(t);
                }
            }
            wp::Payload::TableSection(r) => {
                for t in r {
                    let t = t.map_err(cerr)?;
                    info.tables.push(table_ty(&t.ty)?);
                }
            }
            wp::Payload::MemorySection(r) => {
                for m in r {
                    info.memories.push(mem_ty(&m.map_err(cerr)?)?);
                }
            }
            wp::Payload::GlobalSection(r) => {
                for g in r {
                    let g = g.map_err(cerr)?;
                    info.globals.push(GlobalTy { ty: conv_public(g.ty.content_type)?, mutable: g.ty.mutable });
                    info.global_inits.push(const_init(&g.init_expr)?);
                }
            }
            wp::Payload::ExportSection(r) => {
                for e in r {
                    let e = e.map_err(cerr)?;
                    let kind = match e.kind {
                        wp::ExternalKind::Func | wp::ExternalKind::FuncExact => ExportKind::Func,
                        wp::ExternalKind::Table => ExportKind::Table,
                        wp::ExternalKind::Memory => ExportKind::Memory,
                        wp::ExternalKind::Global => ExportKind::Global,
                        wp::ExternalKind::Tag => return Err(CompileError("tags are unsupported".to_string())),
                    };
                    info.exports.push(ExportInfo { name: e.name.to_string(), kind, index: e.index });
                }
            }
            wp::Payload::StartSection { func, .. } => info.start = Some(func),
            wp::Payload::ElementSection(r) => {
                for e in r {
                    let e = e.map_err(cerr)?;
                    let mode = match e.kind {
                        wp::ElementKind::Passive => ElemMode::Passive,
                        wp::ElementKind::Declared => ElemMode::Declared,
                        wp::ElementKind::Active { table_index, offset_expr } => {
                            ElemMode::Active { table: table_index.unwrap_or(0), offset: const_init(&offset_expr)? }
                        }
                    };
                    let mut items = Vec::new();
                    match e.items {
                        wp::ElementItems::Functions(r) => {
                            for f in r {
                                let f = f.map_err(cerr)?;
                                info.declared_funcs.push(f);
                                items.push(Some(ConstInit::RefFunc(f)));
                            }
                        }
                        wp::ElementItems::Expressions(rt, r) => {
                            if !rt.is_func_ref() {
                                return Err(CompileError("only funcref element segments are supported".to_string()));
                            }
                            for x in r {
                                let c = const_init(&x.map_err(cerr)?)?;
                                match c {
                                    ConstInit::RefNull => items.push(None),
                                    ConstInit::RefFunc(f) => {
                                        info.declared_funcs.push(f);
                                        items.push(Some(c));
                                    }
                                    _ => return Err(CompileError("unsupported element expression".to_string())),
                                }
                            }
                        }
                    }
                    info.elems.push(ElemSeg { mode, items });
                }
            }
            wp::Payload::DataSection(r) => {
                for d in r {
                    let d = d.map_err(cerr)?;
                    let mode = match d.kind {
                        wp::DataKind::Passive => DataMode::Passive,
                        wp::DataKind::Active { memory_index, offset_expr } => {
                            DataMode::Active { memory: memory_index, offset: const_init(&offset_expr)? }
                        }
                    };
                    info.datas.push(DataSeg { mode, bytes: d.data.to_vec() });
                }
            }
            wp::Payload::CodeSectionEntry(b) => bodies.push(b),
            wp::Payload::CustomSection(c) => {
                info.customs.push((c.name().to_string(), c.data().to_vec()));
            }
            _ => {}
        }
    }
    Ok((info, bodies))
}
