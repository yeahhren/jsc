use crate::bytecode::FuncCode;
use crate::string::JsStr;
use std::rc::Rc;

pub struct NamedImport {
    pub request: usize,
    pub name: JsStr,
    pub local: JsStr,
}

pub struct IndirectExport {
    pub export: JsStr,
    pub request: usize,
    pub name: Option<JsStr>,
}

pub struct ModuleCode {
    pub code: Rc<FuncCode>,
    pub requests: Vec<JsStr>,
    pub request_defer: Vec<bool>,
    pub request_type: Vec<Option<JsStr>>,
    pub named_imports: Vec<NamedImport>,
    pub ns_imports: Vec<(usize, JsStr)>,
    pub local_exports: Vec<(JsStr, JsStr)>,
    pub indirect_exports: Vec<IndirectExport>,
    pub star_exports: Vec<usize>,
    pub has_tla: bool,
}
