use crate::object::{Class, FuncKind, NativeFunc, Obj};
use crate::realm::RealmState;
use crate::property::{PropKey, HIDDEN};
use crate::string::JsStr;
use crate::symbol::Symbol;
use crate::value::{JsResult, Value};
use rustc_hash::FxHashMap;
use std::collections::VecDeque;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ErrorKind {
    Error,
    Type,
    Range,
    Reference,
    Syntax,
    Eval,
    Uri,
}

pub struct Intrinsics {
    pub object_proto: Obj,
    pub function_proto: Obj,
    pub array_proto: Obj,
    pub string_proto: Obj,
    pub number_proto: Obj,
    pub boolean_proto: Obj,
    pub symbol_proto: Obj,
    pub error_protos: FxHashMap<u8, Obj>,
    pub protos: FxHashMap<&'static str, Obj>,
    pub ctors: FxHashMap<&'static str, Obj>,
    pub legacy_regexp: crate::builtins::LegacyRegExp,
}

pub struct WellKnown {
    pub iterator: Symbol,
    pub async_iterator: Symbol,
    pub has_instance: Symbol,
    pub to_primitive: Symbol,
    pub to_string_tag: Symbol,
    pub species: Symbol,
    pub is_concat_spreadable: Symbol,
    pub unscopables: Symbol,
    pub match_: Symbol,
    pub match_all: Symbol,
    pub replace: Symbol,
    pub search: Symbol,
    pub split: Symbol,
    pub dispose: Symbol,
    pub async_dispose: Symbol,
}

impl WellKnown {
    fn new() -> WellKnown {
        let s = |n: &str| Symbol::new(Some(JsStr::from(format!("Symbol.{n}"))));
        WellKnown {
            iterator: s("iterator"),
            async_iterator: s("asyncIterator"),
            has_instance: s("hasInstance"),
            to_primitive: s("toPrimitive"),
            to_string_tag: s("toStringTag"),
            species: s("species"),
            is_concat_spreadable: s("isConcatSpreadable"),
            unscopables: s("unscopables"),
            match_: s("match"),
            match_all: s("matchAll"),
            replace: s("replace"),
            search: s("search"),
            split: s("split"),
            dispose: s("dispose"),
            async_dispose: s("asyncDispose"),
        }
    }
}

pub struct LexBinding {
    pub value: Value,
    pub mutable: bool,
}

pub type Job = Box<dyn FnOnce(&mut Vm) -> JsResult<()>>;

#[repr(C)]
pub struct Vm {
    pub depth: usize,
    pub max_depth: usize,
    pub realm: u32,
    pub lex_epoch: u32,
    pub global: Obj,
    pub intr: Intrinsics,
    pub sym: WellKnown,
    pub global_lex: FxHashMap<JsStr, LexBinding>,
    pub realms: Vec<Option<RealmState>>,
    pub symbol_registry: FxHashMap<JsStr, Symbol>,
    pub jobs: VecDeque<Job>,
    pub template_cache: FxHashMap<(usize, u32), Obj>,
    pub cycle_guard: Vec<usize>,
    pub timers: crate::timers::Timers,
    pub deadline: Option<std::time::Instant>,
    pub ticks: u32,
    pub aborted: bool,
    pub modules: FxHashMap<Rc<str>, Rc<crate::module::Module>>,
    pub script_origin: Rc<str>,
}

pub fn blank_realm() -> RealmState {
    let object_proto = Obj::new(None, Class::Ordinary);
    let function_proto = Obj::new(
        Some(object_proto.clone()),
        Class::Function(Box::new(FuncKind::Native(NativeFunc {
            call: Rc::new(|_, _, _, _| Ok(Value::Undefined)),
            constructor: false,
            realm: 0,
            html_dda: false,
        }))),
    );
    let make = |class: Class| Obj::new(Some(object_proto.clone()), class);
    let intr = Intrinsics {
        array_proto: make(Class::Array),
        string_proto: make(Class::String(JsStr::empty())),
        number_proto: make(Class::Number(0.0)),
        boolean_proto: make(Class::Boolean(false)),
        symbol_proto: make(Class::Ordinary),
        error_protos: FxHashMap::default(),
        protos: FxHashMap::default(),
        ctors: FxHashMap::default(),
        legacy_regexp: Default::default(),
        object_proto: object_proto.clone(),
        function_proto,
    };
    let global = Obj::new(Some(object_proto), Class::Ordinary);
    RealmState { global, intr, global_lex: FxHashMap::default() }
}

impl Vm {
    pub fn new() -> Vm {
        let RealmState { global, intr, global_lex } = blank_realm();
        let mut vm = Vm {
            global,
            intr,
            realm: 0,
            realms: vec![None],
            sym: WellKnown::new(),
            global_lex,
            symbol_registry: FxHashMap::default(),
            jobs: VecDeque::new(),
            lex_epoch: 0,
            depth: 0,
            max_depth: 600,
            template_cache: FxHashMap::default(),
            cycle_guard: Vec::new(),
            timers: Default::default(),
            deadline: None,
            ticks: 0,
            aborted: false,
            modules: FxHashMap::default(),
            script_origin: Rc::from(""),
        };
        vm.intr.array_proto.set_raw("length", Value::Num(0.0), crate::property::WRITABLE);
        crate::builtins::init(&mut vm);
        vm
    }

    pub fn deadline_exceeded(&mut self) -> bool {
        if self.aborted {
            return true;
        }
        if self.deadline.is_some_and(|d| std::time::Instant::now() >= d) {
            self.aborted = true;
        }
        self.aborted
    }

    pub fn error_proto(&self, kind: ErrorKind) -> Obj {
        self.intr.error_protos.get(&(kind as u8)).cloned().unwrap_or_else(|| self.intr.object_proto.clone())
    }

    pub fn make_error(&mut self, kind: ErrorKind, msg: &str) -> Value {
        let proto = self.error_proto(kind);
        let e = Obj::new(Some(proto), Class::Error);
        e.set_raw("message", Value::str(msg), HIDDEN);
        Value::Obj(e)
    }

    pub fn throw<T>(&mut self, kind: ErrorKind, msg: &str) -> JsResult<T> {
        Err(self.make_error(kind, msg))
    }

    pub fn type_error<T>(&mut self, msg: &str) -> JsResult<T> {
        self.throw(ErrorKind::Type, msg)
    }

    pub fn range_error<T>(&mut self, msg: &str) -> JsResult<T> {
        self.throw(ErrorKind::Range, msg)
    }

    pub fn reference_error<T>(&mut self, msg: &str) -> JsResult<T> {
        self.throw(ErrorKind::Reference, msg)
    }

    pub fn syntax_error<T>(&mut self, msg: &str) -> JsResult<T> {
        self.throw(ErrorKind::Syntax, msg)
    }

    pub fn new_object(&self) -> Obj {
        Obj::new(Some(self.intr.object_proto.clone()), Class::Ordinary)
    }

    pub fn new_array(&self, items: Vec<Value>) -> Obj {
        let arr = Obj::new(Some(self.intr.array_proto.clone()), Class::Array);
        let len = items.len();
        {
            let mut d = arr.borrow_mut();
            for (i, v) in items.into_iter().enumerate() {
                d.props.insert(PropKey::Index(i as u32), crate::property::Prop::data(v, crate::property::ALL));
            }
            d.props.insert(
                PropKey::name("length"),
                crate::property::Prop::data(Value::Num(len as f64), crate::property::WRITABLE),
            );
        }
        arr
    }

    pub fn run_jobs(&mut self) {
        while let Some(job) = self.jobs.pop_front() {
            let _ = job(self);
        }
    }

    pub fn enqueue(&mut self, job: Job) {
        self.jobs.push_back(job);
    }
}

impl Default for Vm {
    fn default() -> Self {
        Vm::new()
    }
}
