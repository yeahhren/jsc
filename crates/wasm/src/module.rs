use crate::compile;
use crate::info::{self, ExportKind, ImportKind};
use crate::runtime::{Instance, ImportValue, ModuleData};
use crate::types::*;
use std::rc::Rc;
use wasmparser as wp;

#[derive(Clone)]
pub struct Module {
    data: Rc<ModuleData>,
    imports: Vec<ImportDesc>,
    exports: Vec<ExportDesc>,
}

impl Module {
    pub fn new(bytes: &[u8]) -> Result<Module, CompileError> {
        Module::with_verifier(bytes, false)
    }

    pub fn with_verifier(bytes: &[u8], verify: bool) -> Result<Module, CompileError> {
        let mut v = wp::Validator::new_with_features(info::features());
        v.validate_all(bytes).map_err(|e| CompileError(e.to_string()))?;
        let (info, bodies) = info::parse(bytes)?;
        let compiled = compile::compile(&info, &bodies, verify)?;
        let imports = info
            .imports
            .iter()
            .map(|i| ImportDesc {
                module: i.module.clone(),
                name: i.name.clone(),
                ty: match &i.kind {
                    ImportKind::Func(t) => ExternType::Func(info.types[*t as usize].clone()),
                    ImportKind::Table(t) => ExternType::Table { elem_funcref: true, min: t.min, max: t.max },
                    ImportKind::Memory(m) => ExternType::Memory { min: m.min, max: m.max },
                    ImportKind::Global(g) => ExternType::Global { ty: g.ty, mutable: g.mutable },
                },
            })
            .collect();
        let exports = info
            .exports
            .iter()
            .map(|e| ExportDesc {
                name: e.name.clone(),
                ty: match e.kind {
                    ExportKind::Func => ExternType::Func(info.sig_of_func(e.index).clone()),
                    ExportKind::Table => {
                        let t = &info.tables[e.index as usize];
                        ExternType::Table { elem_funcref: true, min: t.min, max: t.max }
                    }
                    ExportKind::Memory => {
                        let m = &info.memories[e.index as usize];
                        ExternType::Memory { min: m.min, max: m.max }
                    }
                    ExportKind::Global => {
                        let g = &info.globals[e.index as usize];
                        ExternType::Global { ty: g.ty, mutable: g.mutable }
                    }
                },
            })
            .collect();
        Ok(Module { data: Rc::new(ModuleData { info, compiled }), imports, exports })
    }

    pub fn validate(bytes: &[u8]) -> bool {
        wp::Validator::new_with_features(info::features()).validate_all(bytes).is_ok()
    }

    pub fn imports(&self) -> &[ImportDesc] {
        &self.imports
    }

    pub fn exports(&self) -> &[ExportDesc] {
        &self.exports
    }

    pub fn custom_sections(&self, name: &str) -> Vec<&[u8]> {
        self.data.info.customs.iter().filter(|(n, _)| n == name).map(|(_, d)| d.as_slice()).collect()
    }
}

impl Instance {
    pub fn new(module: &Module, imports: Vec<ImportValue>) -> Result<Rc<Instance>, InstantiateError> {
        Instance::from_data(&module.data, imports, false)
    }

    pub fn new_pinned(module: &Module, imports: Vec<ImportValue>) -> Result<Rc<Instance>, InstantiateError> {
        Instance::from_data(&module.data, imports, true)
    }
}
