use crate::compile::Compiled;
use crate::info::*;
use crate::types::*;
use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::cell::{Cell, RefCell, UnsafeCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) const PAGE: usize = 65536;
pub(crate) const MAX_PAGES: u32 = 65536;
pub(crate) const RET_SLOTS: usize = 16;
pub(crate) const MAX_RESULTS: usize = RET_SLOTS + 1;

pub type HostFn = Rc<dyn Fn(&[Val]) -> Result<Vec<Val>, String>>;

#[repr(C)]
pub(crate) struct MemCell {
    pub base: *mut u8,
    pub len: usize,
}

#[repr(C)]
pub(crate) struct TableCell {
    pub ptr: *mut *const FuncEntry,
    pub len: usize,
}

#[repr(C)]
pub(crate) struct FuncEntry {
    pub code: *const u8,
    pub vmctx: *mut VmCtx,
    pub type_id: u64,
}

#[repr(C)]
pub(crate) struct VmCtx {
    pub trap: u32,
    pub pad: u32,
    pub stack_limit: usize,
    pub core: *const Core,
    pub mem: *const MemCell,
    pub globals: *const *mut u64,
    pub tables: *const *const TableCell,
    pub funcs: *const *const FuncEntry,
    pub ret: [u64; RET_SLOTS],
}

pub(crate) const OFF_TRAP: i32 = std::mem::offset_of!(VmCtx, trap) as i32;
pub(crate) const OFF_STACK_LIMIT: i32 = std::mem::offset_of!(VmCtx, stack_limit) as i32;
pub(crate) const OFF_MEM: i32 = std::mem::offset_of!(VmCtx, mem) as i32;
pub(crate) const OFF_GLOBALS: i32 = std::mem::offset_of!(VmCtx, globals) as i32;
pub(crate) const OFF_TABLES: i32 = std::mem::offset_of!(VmCtx, tables) as i32;
pub(crate) const OFF_FUNCS: i32 = std::mem::offset_of!(VmCtx, funcs) as i32;
pub(crate) const OFF_RET: i32 = std::mem::offset_of!(VmCtx, ret) as i32;
pub(crate) const OFF_MEM_BASE: i32 = std::mem::offset_of!(MemCell, base) as i32;
pub(crate) const OFF_MEM_LEN: i32 = std::mem::offset_of!(MemCell, len) as i32;
pub(crate) const OFF_TABLE_PTR: i32 = std::mem::offset_of!(TableCell, ptr) as i32;
pub(crate) const OFF_TABLE_LEN: i32 = std::mem::offset_of!(TableCell, len) as i32;
pub(crate) const OFF_ENTRY_CODE: i32 = std::mem::offset_of!(FuncEntry, code) as i32;
pub(crate) const OFF_ENTRY_VMCTX: i32 = std::mem::offset_of!(FuncEntry, vmctx) as i32;
pub(crate) const OFF_ENTRY_TYPE: i32 = std::mem::offset_of!(FuncEntry, type_id) as i32;

static STACK_BUDGET: AtomicUsize = AtomicUsize::new(512 * 1024);

pub fn set_stack_budget(bytes: usize) {
    STACK_BUDGET.store(bytes, Ordering::Relaxed);
}

thread_local! {
    static STACK: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    static HOST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

#[cfg(windows)]
extern "system" {
    fn GetCurrentThreadStackLimits(low: *mut usize, high: *mut usize);
}

fn compute_stack_limit() -> usize {
    let marker = 0u8;
    let sp = &marker as *const u8 as usize;
    let budget = STACK_BUDGET.load(Ordering::Relaxed);
    #[allow(unused_mut)]
    let mut limit = sp.saturating_sub(budget);
    #[cfg(windows)]
    {
        let (mut low, mut high) = (0usize, 0usize);
        unsafe { GetCurrentThreadStackLimits(&mut low, &mut high) };
        if low != 0 {
            let floor = low + 160 * 1024;
            if limit < floor {
                limit = floor.min(sp.saturating_sub(16 * 1024));
            }
        }
    }
    limit
}

struct StackGuard;

impl StackGuard {
    fn enter(vmctx: *mut VmCtx) -> StackGuard {
        let (depth, limit) = STACK.with(|s| s.get());
        let limit = if depth == 0 { compute_stack_limit() } else { limit };
        STACK.with(|s| s.set((depth + 1, limit)));
        unsafe { (*vmctx).stack_limit = limit };
        StackGuard
    }
}

impl Drop for StackGuard {
    fn drop(&mut self) {
        STACK.with(|s| {
            let (d, l) = s.get();
            s.set((d.saturating_sub(1), l));
        });
    }
}

pub trait MemoryBacking {
    fn ptr_len(&self) -> (*mut u8, usize);
    fn grow(&self, delta_pages: u32) -> Option<u32>;
}

struct OwnedBacking {
    ptr: Cell<*mut u8>,
    len: Cell<usize>,
    pinned: bool,
}

impl OwnedBacking {
    fn layout(len: usize) -> Layout {
        Layout::from_size_align(len, PAGE).expect("memory layout")
    }

    fn alloc(len: usize) -> Option<*mut u8> {
        if len == 0 {
            return Some(PAGE as *mut u8);
        }
        if len > isize::MAX as usize - PAGE {
            return None;
        }
        let p = unsafe { alloc_zeroed(Self::layout(len)) };
        if p.is_null() {
            None
        } else {
            Some(p)
        }
    }
}

impl MemoryBacking for OwnedBacking {
    fn ptr_len(&self) -> (*mut u8, usize) {
        (self.ptr.get(), self.len.get())
    }

    fn grow(&self, delta_pages: u32) -> Option<u32> {
        let old_pages = self.len.get() / PAGE;
        if delta_pages == 0 {
            return Some(old_pages as u32);
        }
        let new_pages = old_pages.checked_add(delta_pages as usize)?;
        if new_pages > MAX_PAGES as usize {
            return None;
        }
        let new_len = new_pages * PAGE;
        let p = Self::alloc(new_len)?;
        let old = self.len.get();
        unsafe {
            if old > 0 {
                std::ptr::copy_nonoverlapping(self.ptr.get(), p, old);
                if !self.pinned {
                    dealloc(self.ptr.get(), Self::layout(old));
                }
            }
        }
        self.ptr.set(p);
        self.len.set(new_len);
        Some(old_pages as u32)
    }
}

impl Drop for OwnedBacking {
    fn drop(&mut self) {
        let len = self.len.get();
        if len > 0 && !self.pinned {
            unsafe { dealloc(self.ptr.get(), Self::layout(len)) };
        }
    }
}

pub struct Memory {
    cell: Box<UnsafeCell<MemCell>>,
    backing: Rc<dyn MemoryBacking>,
    min: u32,
    max: Option<u32>,
}

impl Memory {
    pub fn new_owned(min_pages: u32, max_pages: Option<u32>) -> Rc<Memory> {
        match Memory::try_new_owned(min_pages, max_pages) {
            Some(m) => m,
            None => panic!("failed to allocate {min_pages} pages of wasm memory"),
        }
    }

    pub fn try_new_owned(min_pages: u32, max_pages: Option<u32>) -> Option<Rc<Memory>> {
        Memory::try_new_with(min_pages, max_pages, false)
    }

    pub fn new_pinned(min_pages: u32, max_pages: Option<u32>) -> Rc<Memory> {
        match Memory::try_new_with(min_pages, max_pages, true) {
            Some(m) => m,
            None => panic!("failed to allocate {min_pages} pages of wasm memory"),
        }
    }

    pub fn try_new_pinned(min_pages: u32, max_pages: Option<u32>) -> Option<Rc<Memory>> {
        Memory::try_new_with(min_pages, max_pages, true)
    }

    fn try_new_with(min_pages: u32, max_pages: Option<u32>, pinned: bool) -> Option<Rc<Memory>> {
        if min_pages > MAX_PAGES {
            return None;
        }
        let len = min_pages as usize * PAGE;
        let ptr = OwnedBacking::alloc(len)?;
        let backing = Rc::new(OwnedBacking { ptr: Cell::new(ptr), len: Cell::new(len), pinned });
        Some(Memory::from_backing(backing, min_pages, max_pages))
    }

    pub fn from_backing(backing: Rc<dyn MemoryBacking>, min: u32, max: Option<u32>) -> Rc<Memory> {
        let (base, len) = backing.ptr_len();
        Rc::new(Memory { cell: Box::new(UnsafeCell::new(MemCell { base, len })), backing, min, max })
    }

    pub(crate) fn cell_ptr(&self) -> *const MemCell {
        self.cell.get()
    }

    pub fn refresh(&self) {
        let (base, len) = self.backing.ptr_len();
        unsafe {
            let c = &mut *self.cell.get();
            c.base = base;
            c.len = len;
        }
    }

    pub fn data_ptr_len(&self) -> (*mut u8, usize) {
        self.refresh();
        unsafe {
            let c = &*self.cell.get();
            (c.base, c.len)
        }
    }

    pub fn size_pages(&self) -> u32 {
        (self.data_ptr_len().1 / PAGE) as u32
    }

    pub fn min_pages(&self) -> u32 {
        self.min
    }

    pub fn max_pages(&self) -> Option<u32> {
        self.max
    }

    pub fn grow(&self, delta: u32) -> Option<u32> {
        let cur = self.size_pages();
        let limit = self.max.unwrap_or(MAX_PAGES).min(MAX_PAGES);
        let want = cur.checked_add(delta)?;
        if want > limit {
            return None;
        }
        let r = self.backing.grow(delta);
        self.refresh();
        r
    }
}

struct TableData {
    refs: Vec<Option<FuncRef>>,
    raw: Vec<*const FuncEntry>,
}

pub struct Table {
    cell: Box<UnsafeCell<TableCell>>,
    data: RefCell<TableData>,
    min: u32,
    max: Option<u32>,
}

impl Table {
    pub fn new(min: u32, max: Option<u32>) -> Rc<Table> {
        let t = Rc::new(Table {
            cell: Box::new(UnsafeCell::new(TableCell { ptr: std::ptr::null_mut(), len: 0 })),
            data: RefCell::new(TableData { refs: Vec::new(), raw: Vec::new() }),
            min,
            max,
        });
        t.resize(min as usize, None);
        t
    }

    pub(crate) fn cell_ptr(&self) -> *const TableCell {
        self.cell.get()
    }

    fn sync(&self, d: &mut TableData) {
        unsafe {
            let c = &mut *self.cell.get();
            c.ptr = d.raw.as_mut_ptr();
            c.len = d.raw.len();
        }
    }

    fn resize(&self, n: usize, init: Option<FuncRef>) {
        let mut d = self.data.borrow_mut();
        let raw = init.as_ref().map(|f| f.entry_ptr()).unwrap_or(std::ptr::null());
        d.refs.resize(n, init);
        d.raw.resize(n, raw);
        self.sync(&mut d);
    }

    pub fn size(&self) -> u32 {
        self.data.borrow().raw.len() as u32
    }

    pub fn min_size(&self) -> u32 {
        self.min
    }

    pub fn max_size(&self) -> Option<u32> {
        self.max
    }

    pub fn get(&self, idx: u32) -> Option<Option<FuncRef>> {
        self.data.borrow().refs.get(idx as usize).cloned()
    }

    pub fn set(&self, idx: u32, v: Option<FuncRef>) -> bool {
        let mut d = self.data.borrow_mut();
        let i = idx as usize;
        if i >= d.raw.len() {
            return false;
        }
        d.raw[i] = v.as_ref().map(|f| f.entry_ptr()).unwrap_or(std::ptr::null());
        d.refs[i] = v;
        true
    }

    pub fn grow(&self, delta: u32, init: Option<FuncRef>) -> Option<u32> {
        let cur = self.size();
        let new = cur.checked_add(delta)?;
        if new > self.max.unwrap_or(10_000_000).min(10_000_000) {
            return None;
        }
        self.resize(new as usize, init);
        Some(cur)
    }

    fn fill(&self, start: u32, n: u32, v: Option<FuncRef>) -> bool {
        let mut d = self.data.borrow_mut();
        let end = start as u64 + n as u64;
        if end > d.raw.len() as u64 {
            return false;
        }
        let raw = v.as_ref().map(|f| f.entry_ptr()).unwrap_or(std::ptr::null());
        for i in start as usize..end as usize {
            d.refs[i] = v.clone();
            d.raw[i] = raw;
        }
        true
    }
}

pub struct Global {
    cell: Box<UnsafeCell<u64>>,
    ty: ValType,
    mutable: bool,
}

impl Global {
    pub fn new(ty: ValType, mutable: bool, init: Val) -> Rc<Global> {
        let v = if init.ty() == ty { init } else { Val::zero(ty) };
        Rc::new(Global { cell: Box::new(UnsafeCell::new(v.to_bits())), ty, mutable })
    }

    pub(crate) fn cell_ptr(&self) -> *mut u64 {
        self.cell.get()
    }

    pub fn ty(&self) -> ValType {
        self.ty
    }

    pub fn mutable(&self) -> bool {
        self.mutable
    }

    pub fn get(&self) -> Val {
        Val::from_bits(self.ty, unsafe { *self.cell.get() })
    }

    pub fn set(&self, v: Val) -> Result<(), String> {
        if !self.mutable {
            return Err("global is immutable".to_string());
        }
        if v.ty() != self.ty {
            return Err("global type mismatch".to_string());
        }
        unsafe { *self.cell.get() = v.to_bits() };
        Ok(())
    }
}

type ArrayCall = unsafe extern "C" fn(*mut VmCtx, *mut u64);

#[repr(C)]
pub(crate) struct FuncInner {
    pub entry: FuncEntry,
    pub ty: FuncType,
    pub array_call: ArrayCall,
    pub core: Cell<*const Core>,
    pub index: u32,
}

#[derive(Clone)]
pub struct FuncRef {
    inner: Rc<FuncInner>,
    _keep: Rc<Core>,
}

impl FuncRef {
    pub(crate) fn entry_ptr(&self) -> *const FuncEntry {
        Rc::as_ptr(&self.inner) as *const FuncEntry
    }

    pub fn ty(&self) -> &FuncType {
        &self.inner.ty
    }

    pub fn id(&self) -> usize {
        Rc::as_ptr(&self.inner) as usize
    }

    pub fn index(&self) -> u32 {
        self.inner.index
    }

    pub fn call(&self, args: &[Val]) -> Result<Vec<Val>, Trap> {
        let ty = &self.inner.ty;
        if args.len() != ty.params.len() || args.iter().zip(&ty.params).any(|(a, t)| a.ty() != *t) {
            return Err(Trap::Host("argument mismatch".to_string()));
        }
        let mut buf = vec![0u64; ty.params.len().max(ty.results.len()).max(1)];
        for (i, a) in args.iter().enumerate() {
            buf[i] = a.to_bits();
        }
        let vmctx = self.inner.entry.vmctx;
        let core = unsafe { &*self.inner.core.get() };
        core.refresh_memories();
        let code = {
            let _g = StackGuard::enter(vmctx);
            unsafe { (self.inner.array_call)(vmctx, buf.as_mut_ptr()) };
            unsafe { (*vmctx).trap }
        };
        if code != 0 {
            unsafe { (*vmctx).trap = 0 };
            let host = if code == TRAP_HOST { HOST_ERROR.with(|h| h.borrow_mut().take()) } else { None };
            return Err(Trap::from_code(code, host));
        }
        Ok(ty.results.iter().enumerate().map(|(i, t)| Val::from_bits(*t, buf[i])).collect())
    }
}

pub enum Extern {
    Func(FuncRef),
    Memory(Rc<Memory>),
    Table(Rc<Table>),
    Global(Rc<Global>),
}

pub enum ImportValue {
    Func(FuncType, HostFn),
    Func2(FuncRef),
    Memory(Rc<Memory>),
    Table(Rc<Table>),
    Global(Rc<Global>),
}

pub(crate) struct ModuleData {
    pub info: ModuleInfo,
    pub compiled: Compiled,
}

pub(crate) struct Core {
    vmctx: Box<UnsafeCell<VmCtx>>,
    data: Rc<ModuleData>,
    memories: Vec<Rc<Memory>>,
    tables: Vec<Rc<Table>>,
    globals: Vec<Rc<Global>>,
    funcs: Vec<Rc<FuncInner>>,
    _func_keep: Vec<FuncRef>,
    hosts: Vec<Option<HostFn>>,
    globals_raw: Vec<*mut u64>,
    tables_raw: Vec<*const TableCell>,
    funcs_raw: Vec<*const FuncEntry>,
    data_dropped: RefCell<Vec<bool>>,
    elem_dropped: RefCell<Vec<bool>>,
}

impl Core {
    fn refresh_memories(&self) {
        for m in &self.memories {
            m.refresh();
        }
    }

    fn func_ref(&self, idx: u32) -> FuncRef {
        let inner = self.funcs[idx as usize].clone();
        unsafe {
            Rc::increment_strong_count(self as *const Core);
            FuncRef { inner, _keep: Rc::from_raw(self as *const Core) }
        }
    }
}

pub struct Instance {
    core: Rc<Core>,
}

fn eval_const(c: &ConstInit, globals: &[Rc<Global>]) -> Result<u64, String> {
    Ok(match *c {
        ConstInit::I32(v) => v as u32 as u64,
        ConstInit::I64(v) => v as u64,
        ConstInit::F32(b) => b as u64,
        ConstInit::F64(b) => b,
        ConstInit::GlobalGet(g) => match globals.get(g as usize) {
            Some(g) => g.get().to_bits(),
            None => return Err("invalid global index".to_string()),
        },
        ConstInit::RefNull | ConstInit::RefFunc(_) => return Err("reference value in numeric context".to_string()),
    })
}

fn link_err<T>(m: String) -> Result<T, InstantiateError> {
    Err(InstantiateError::Link(m))
}

impl Instance {
    pub(crate) fn from_data(data: &Rc<ModuleData>, imports: Vec<ImportValue>, pinned: bool) -> Result<Rc<Instance>, InstantiateError> {
        let info = &data.info;
        if imports.len() != info.imports.len() {
            return link_err(format!("expected {} imports, got {}", info.imports.len(), imports.len()));
        }
        let mut memories: Vec<Rc<Memory>> = Vec::new();
        let mut tables: Vec<Rc<Table>> = Vec::new();
        let mut globals: Vec<Rc<Global>> = Vec::new();
        let mut imported_funcs: Vec<ImportedFunc> = Vec::new();
        for (imp, val) in info.imports.iter().zip(imports) {
            let what = format!("{}.{}", imp.module, imp.name);
            match (&imp.kind, val) {
                (ImportKind::Func(t), ImportValue::Func(ty, f)) => {
                    if ty != info.types[*t as usize] {
                        return link_err(format!("import {what}: function type mismatch"));
                    }
                    imported_funcs.push(ImportedFunc::Host(f));
                }
                (ImportKind::Func(t), ImportValue::Func2(fr)) => {
                    if *fr.ty() != info.types[*t as usize] {
                        return link_err(format!("import {what}: function type mismatch"));
                    }
                    imported_funcs.push(ImportedFunc::Wasm(fr));
                }
                (ImportKind::Memory(mt), ImportValue::Memory(m)) => {
                    if m.size_pages() < mt.min {
                        return link_err(format!("import {what}: memory too small"));
                    }
                    if let Some(max) = mt.max {
                        match m.max_pages() {
                            Some(have) if have <= max => {}
                            _ => return link_err(format!("import {what}: memory maximum mismatch")),
                        }
                    }
                    memories.push(m);
                }
                (ImportKind::Table(tt), ImportValue::Table(t)) => {
                    if t.size() < tt.min {
                        return link_err(format!("import {what}: table too small"));
                    }
                    if let Some(max) = tt.max {
                        match t.max_size() {
                            Some(have) if have <= max => {}
                            _ => return link_err(format!("import {what}: table maximum mismatch")),
                        }
                    }
                    tables.push(t);
                }
                (ImportKind::Global(gt), ImportValue::Global(g)) => {
                    if g.ty() != gt.ty || g.mutable() != gt.mutable {
                        return link_err(format!("import {what}: global type mismatch"));
                    }
                    globals.push(g);
                }
                _ => return link_err(format!("import {what}: kind mismatch")),
            }
        }
        for m in &info.memories[info.n_mem_imports..] {
            match Memory::try_new_with(m.min, m.max, pinned) {
                Some(m) => memories.push(m),
                None => return link_err("out of memory".to_string()),
            }
        }
        for t in &info.tables[info.n_table_imports..] {
            tables.push(Table::new(t.min, t.max));
        }
        for (i, g) in info.globals[info.n_global_imports..].iter().enumerate() {
            let bits = match eval_const(&info.global_inits[i], &globals) {
                Ok(b) => b,
                Err(e) => return link_err(e),
            };
            globals.push(Global::new(g.ty, g.mutable, Val::from_bits(g.ty, bits)));
        }

        let n_funcs = info.func_types.len();
        let compiled = &data.compiled;
        let mut hosts: Vec<Option<HostFn>> = Vec::new();
        let mut func_keep: Vec<FuncRef> = Vec::new();
        let mut inners: Vec<Rc<FuncInner>> = Vec::with_capacity(n_funcs);
        let vmctx_box: Box<UnsafeCell<VmCtx>> = Box::new(UnsafeCell::new(VmCtx {
            trap: 0,
            pad: 0,
            stack_limit: 0,
            core: std::ptr::null(),
            mem: std::ptr::null(),
            globals: std::ptr::null(),
            tables: std::ptr::null(),
            funcs: std::ptr::null(),
            ret: [0; RET_SLOTS],
        }));
        let vmctx_ptr = vmctx_box.get();
        for (i, imp) in imported_funcs.into_iter().enumerate() {
            match imp {
                ImportedFunc::Host(f) => {
                    hosts.push(Some(f));
                    let ty = info.sig_of_func(i as u32).clone();
                    inners.push(Rc::new(FuncInner {
                        entry: FuncEntry { code: compiled.tramps[i], vmctx: vmctx_ptr, type_id: info.type_id_of_func(i as u32) },
                        ty,
                        array_call: unsafe { std::mem::transmute::<*const u8, ArrayCall>(compiled.arrays[i]) },
                        core: Cell::new(std::ptr::null()),
                        index: i as u32,
                    }));
                }
                ImportedFunc::Wasm(fr) => {
                    hosts.push(None);
                    inners.push(fr.inner.clone());
                    func_keep.push(fr);
                }
            }
        }
        for d in 0..(n_funcs - info.n_func_imports) {
            let idx = info.n_func_imports + d;
            inners.push(Rc::new(FuncInner {
                entry: FuncEntry { code: compiled.defined[d], vmctx: vmctx_ptr, type_id: info.type_id_of_func(idx as u32) },
                ty: info.sig_of_func(idx as u32).clone(),
                array_call: unsafe { std::mem::transmute::<*const u8, ArrayCall>(compiled.arrays[idx]) },
                core: Cell::new(std::ptr::null()),
                index: idx as u32,
            }));
        }

        let globals_raw: Vec<*mut u64> = globals.iter().map(|g| g.cell_ptr()).collect();
        let tables_raw: Vec<*const TableCell> = tables.iter().map(|t| t.cell_ptr()).collect();
        let funcs_raw: Vec<*const FuncEntry> = inners.iter().map(|f| Rc::as_ptr(f) as *const FuncEntry).collect();
        let n_imported = info.n_func_imports;

        let core = Rc::new_cyclic(|weak| {
            let cp = weak.as_ptr();
            for (i, f) in inners.iter().enumerate() {
                if i >= n_imported || f.core.get().is_null() {
                    f.core.set(cp);
                }
            }
            let core = Core {
                vmctx: vmctx_box,
                data: data.clone(),
                memories,
                tables,
                globals,
                funcs: inners,
                _func_keep: func_keep,
                hosts,
                globals_raw,
                tables_raw,
                funcs_raw,
                data_dropped: RefCell::new(vec![false; info.datas.len()]),
                elem_dropped: RefCell::new(vec![false; info.elems.len()]),
            };
            unsafe {
                let v = &mut *core.vmctx.get();
                v.core = cp;
                v.mem = core.memories.first().map(|m| m.cell_ptr()).unwrap_or(std::ptr::null());
                v.globals = core.globals_raw.as_ptr();
                v.tables = core.tables_raw.as_ptr();
                v.funcs = core.funcs_raw.as_ptr();
            }
            core
        });
        let inst = Rc::new(Instance { core });
        inst.init_segments().map_err(InstantiateError::Trap)?;
        if let Some(s) = info.start {
            inst.core.func_ref(s).call(&[]).map_err(InstantiateError::Trap)?;
        }
        Ok(inst)
    }

    fn init_segments(&self) -> Result<(), Trap> {
        let core = &*self.core;
        let info = &core.data.info;
        for (si, seg) in info.elems.iter().enumerate() {
            match &seg.mode {
                ElemMode::Active { table, offset } => {
                    let off = eval_const(offset, &core.globals).map_err(Trap::Host)? as u32;
                    let t = &core.tables[*table as usize];
                    let end = off as u64 + seg.items.len() as u64;
                    if end > t.size() as u64 {
                        return Err(Trap::TableOutOfBounds);
                    }
                    for (i, item) in seg.items.iter().enumerate() {
                        let v = match item {
                            Some(ConstInit::RefFunc(f)) => Some(core.func_ref(*f)),
                            _ => None,
                        };
                        t.set(off + i as u32, v);
                    }
                    core.elem_dropped.borrow_mut()[si] = true;
                }
                ElemMode::Declared => core.elem_dropped.borrow_mut()[si] = true,
                ElemMode::Passive => {}
            }
        }
        for (si, seg) in info.datas.iter().enumerate() {
            if let DataMode::Active { memory, offset } = &seg.mode {
                let off = eval_const(offset, &core.globals).map_err(Trap::Host)? as u32 as u64;
                let m = &core.memories[*memory as usize];
                let (base, len) = m.data_ptr_len();
                let end = off + seg.bytes.len() as u64;
                if end > len as u64 {
                    return Err(Trap::MemoryOutOfBounds);
                }
                unsafe { std::ptr::copy_nonoverlapping(seg.bytes.as_ptr(), base.add(off as usize), seg.bytes.len()) };
                core.data_dropped.borrow_mut()[si] = true;
            }
        }
        Ok(())
    }

    pub fn exports(&self) -> Vec<(String, Extern)> {
        let core = &*self.core;
        core.data
            .info
            .exports
            .iter()
            .map(|e| {
                let ext = match e.kind {
                    ExportKind::Func => Extern::Func(core.func_ref(e.index)),
                    ExportKind::Table => Extern::Table(core.tables[e.index as usize].clone()),
                    ExportKind::Memory => Extern::Memory(core.memories[e.index as usize].clone()),
                    ExportKind::Global => Extern::Global(core.globals[e.index as usize].clone()),
                };
                (e.name.clone(), ext)
            })
            .collect()
    }

    pub fn export(&self, name: &str) -> Option<Extern> {
        self.exports().into_iter().find(|(n, _)| n == name).map(|(_, e)| e)
    }
}

enum ImportedFunc {
    Host(HostFn),
    Wasm(FuncRef),
}

unsafe fn core_of<'a>(vmctx: *mut VmCtx) -> &'a Core {
    &*(*vmctx).core
}

unsafe fn set_trap(vmctx: *mut VmCtx, code: u32) {
    if (*vmctx).trap == 0 {
        (*vmctx).trap = code;
    }
}

unsafe fn funcref_from_raw(p: *const FuncEntry) -> Option<FuncRef> {
    if p.is_null() {
        return None;
    }
    Rc::increment_strong_count(p as *const FuncInner);
    let inner = Rc::from_raw(p as *const FuncInner);
    let cp = inner.core.get();
    Rc::increment_strong_count(cp);
    Some(FuncRef { inner, _keep: Rc::from_raw(cp) })
}

pub(crate) unsafe extern "C" fn h_memory_grow(vmctx: *mut VmCtx, delta: u32) -> i32 {
    let core = core_of(vmctx);
    match core.memories[0].grow(delta) {
        Some(p) => p as i32,
        None => -1,
    }
}

pub(crate) unsafe extern "C" fn h_memory_copy(vmctx: *mut VmCtx, dst: u32, src: u32, n: u32) {
    let (base, len) = core_of(vmctx).memories[0].data_ptr_len();
    if dst as u64 + n as u64 > len as u64 || src as u64 + n as u64 > len as u64 {
        return set_trap(vmctx, TRAP_MEMORY_OOB);
    }
    std::ptr::copy(base.add(src as usize), base.add(dst as usize), n as usize);
}

pub(crate) unsafe extern "C" fn h_memory_fill(vmctx: *mut VmCtx, dst: u32, val: u32, n: u32) {
    let (base, len) = core_of(vmctx).memories[0].data_ptr_len();
    if dst as u64 + n as u64 > len as u64 {
        return set_trap(vmctx, TRAP_MEMORY_OOB);
    }
    std::ptr::write_bytes(base.add(dst as usize), val as u8, n as usize);
}

pub(crate) unsafe extern "C" fn h_memory_init(vmctx: *mut VmCtx, seg: u32, dst: u32, src: u32, n: u32) {
    let core = core_of(vmctx);
    let (base, len) = core.memories[0].data_ptr_len();
    let dropped = core.data_dropped.borrow()[seg as usize];
    let bytes: &[u8] = if dropped { &[] } else { &core.data.info.datas[seg as usize].bytes };
    if src as u64 + n as u64 > bytes.len() as u64 || dst as u64 + n as u64 > len as u64 {
        return set_trap(vmctx, TRAP_MEMORY_OOB);
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr().add(src as usize), base.add(dst as usize), n as usize);
}

pub(crate) unsafe extern "C" fn h_data_drop(vmctx: *mut VmCtx, seg: u32) {
    core_of(vmctx).data_dropped.borrow_mut()[seg as usize] = true;
}

pub(crate) unsafe extern "C" fn h_table_get(vmctx: *mut VmCtx, table: u32, idx: u32) -> *const FuncEntry {
    let t = &core_of(vmctx).tables[table as usize];
    match t.get(idx) {
        Some(Some(f)) => f.entry_ptr(),
        Some(None) => std::ptr::null(),
        None => {
            set_trap(vmctx, TRAP_TABLE_OOB);
            std::ptr::null()
        }
    }
}

pub(crate) unsafe extern "C" fn h_table_set(vmctx: *mut VmCtx, table: u32, idx: u32, val: *const FuncEntry) {
    let t = &core_of(vmctx).tables[table as usize];
    if !t.set(idx, funcref_from_raw(val)) {
        set_trap(vmctx, TRAP_TABLE_OOB);
    }
}

pub(crate) unsafe extern "C" fn h_table_size(vmctx: *mut VmCtx, table: u32) -> i32 {
    core_of(vmctx).tables[table as usize].size() as i32
}

pub(crate) unsafe extern "C" fn h_table_grow(vmctx: *mut VmCtx, table: u32, init: *const FuncEntry, delta: u32) -> i32 {
    match core_of(vmctx).tables[table as usize].grow(delta, funcref_from_raw(init)) {
        Some(p) => p as i32,
        None => -1,
    }
}

pub(crate) unsafe extern "C" fn h_table_fill(vmctx: *mut VmCtx, table: u32, idx: u32, val: *const FuncEntry, n: u32) {
    if !core_of(vmctx).tables[table as usize].fill(idx, n, funcref_from_raw(val)) {
        set_trap(vmctx, TRAP_TABLE_OOB);
    }
}

pub(crate) unsafe extern "C" fn h_table_copy(vmctx: *mut VmCtx, dt: u32, st: u32, dst: u32, src: u32, n: u32) {
    let core = core_of(vmctx);
    let dtab = &core.tables[dt as usize];
    let stab = &core.tables[st as usize];
    if dst as u64 + n as u64 > dtab.size() as u64 || src as u64 + n as u64 > stab.size() as u64 {
        return set_trap(vmctx, TRAP_TABLE_OOB);
    }
    let items: Vec<Option<FuncRef>> = (0..n).map(|i| stab.get(src + i).flatten()).collect();
    for (i, v) in items.into_iter().enumerate() {
        dtab.set(dst + i as u32, v);
    }
}

pub(crate) unsafe extern "C" fn h_table_init(vmctx: *mut VmCtx, table: u32, seg: u32, dst: u32, src: u32, n: u32) {
    let core = core_of(vmctx);
    let t = &core.tables[table as usize];
    let dropped = core.elem_dropped.borrow()[seg as usize];
    let items: &[Option<ConstInit>] = if dropped { &[] } else { &core.data.info.elems[seg as usize].items };
    if src as u64 + n as u64 > items.len() as u64 || dst as u64 + n as u64 > t.size() as u64 {
        return set_trap(vmctx, TRAP_TABLE_OOB);
    }
    for i in 0..n {
        let v = match items[(src + i) as usize] {
            Some(ConstInit::RefFunc(f)) => Some(core.func_ref(f)),
            _ => None,
        };
        t.set(dst + i, v);
    }
}

pub(crate) unsafe extern "C" fn h_elem_drop(vmctx: *mut VmCtx, seg: u32) {
    core_of(vmctx).elem_dropped.borrow_mut()[seg as usize] = true;
}

pub(crate) unsafe extern "C" fn h_host_call(vmctx: *mut VmCtx, import: u32, buf: *mut u64) {
    let core = core_of(vmctx);
    let f = match &core.hosts[import as usize] {
        Some(f) => f.clone(),
        None => return set_trap(vmctx, TRAP_HOST),
    };
    let ty = core.data.info.sig_of_func(import);
    let args: Vec<Val> = ty.params.iter().enumerate().map(|(i, t)| Val::from_bits(*t, *buf.add(i))).collect();
    let r = f(&args);
    core.refresh_memories();
    match r {
        Ok(vals) => {
            if vals.len() != ty.results.len() || vals.iter().zip(&ty.results).any(|(v, t)| v.ty() != *t) {
                HOST_ERROR.with(|h| *h.borrow_mut() = Some("host function returned wrong results".to_string()));
                return set_trap(vmctx, TRAP_HOST);
            }
            for (i, v) in vals.iter().enumerate() {
                *buf.add(i) = v.to_bits();
            }
        }
        Err(msg) => {
            HOST_ERROR.with(|h| *h.borrow_mut() = Some(msg));
            set_trap(vmctx, TRAP_HOST);
        }
    }
}
