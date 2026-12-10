use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, ALL};
use crate::value::Value;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layout {
    pub shape: u32,
    pub vals_ptr: u32,
    pub vals_len: u32,
    pub vals_cap: u32,
    pub dict: u32,
    pub gen: u32,
    pub env_vars_ptr: u32,
    pub env_parent: u32,
    pub elems_ptr: u32,
    pub elems_len: u32,
    pub elems_cap: u32,
    pub elems_kind: u32,
    pub elems_lo: u32,
    pub array: u32,
    pub plain: u32,
    pub named: u32,
    pub extensible: u32,
    pub proto: u32,
    pub prop_size: u32,
    pub prop_flags: u32,
    pub rc_hdr: u32,
    pub sparse: u32,
    pub has_ro: u32,
    pub ta_tag_off: u32,
    pub ta_tag: u32,
    pub ta_view: u32,
    pub v_kind: u32,
    pub v_w: u32,
    pub v_epoch: u32,
    pub v_ptr: u32,
    pub v_len: u32,
    pub obj_base: u32,
    pub obj_inline: u32,
    pub vm_object_proto: u32,
    pub vm_array_proto: u32,
    pub fn_cls: u32,
    pub fn_tag: u32,
    pub fn_box: u32,
    pub rc_val: u32,
    pub ty_cls: u32,
    pub ty_fn: u32,
    pub ty_px: u32,
    pub code_strs: u32,
}

pub const SIZE: usize = std::mem::size_of::<Layout>();

impl Layout {
    pub fn to_bytes(&self) -> Vec<u8> {
        let p = self as *const Layout as *const u8;
        unsafe { std::slice::from_raw_parts(p, SIZE).to_vec() }
    }
}

fn measure_strs() -> u32 {
    use crate::string::JsStr;
    if std::mem::size_of::<JsStr>() != 8 {
        return 0;
    }
    let s = JsStr::from("ab");
    if Value::Str(s.clone()).to_bits() != s.word() {
        return 0;
    }
    let mut v: Vec<JsStr> = Vec::with_capacity(4);
    v.push(s);
    let w = unsafe { std::slice::from_raw_parts(&v as *const Vec<JsStr> as *const usize, 3) };
    match w.iter().position(|x| *x == v.as_ptr() as usize) {
        Some(p) => (std::mem::offset_of!(crate::bytecode::FuncCode, strs) + p * 8) as u32,
        None => 0,
    }
}

fn measure_env() -> Option<(u32, u32)> {
    use crate::bytecode::ScopeLayout;
    use crate::env::Env;
    use crate::string::JsStr;
    let names: Vec<JsStr> = (0..3).map(|i| JsStr::from(format!("v{i}").as_str())).collect();
    let parent = Env::new(ScopeLayout::empty(), None);
    let e = Env::new(ScopeLayout::new(names, vec![false; 3], vec![0; 3]), Some(parent));
    let raw = e.cell_ptr() as usize;
    let d = e.borrow();
    let dbase = &*d as *const _ as usize;
    let hdr = dbase - raw;
    let vars_off = hdr + std::ptr::addr_of!(d.vars) as usize - dbase;
    let vp = unsafe { *(dbase as *const usize).byte_add(vars_off - hdr) };
    if vp != d.vars.as_ptr() as usize || vp != raw + crate::env::ENV_INLINE - crate::env::ENV_HEADER {
        return None;
    }
    let par_off = hdr + std::ptr::addr_of!(d.parent) as usize - dbase;
    let pw = unsafe { *((dbase + (std::ptr::addr_of!(d.parent) as usize - dbase)) as *const usize) };
    let prm = d.parent.as_ref().map(|p| unsafe { *(p as *const Env as *const usize) });
    if prm != Some(pw) {
        return None;
    }
    Some((vars_off as u32, par_off as u32))
}

fn measure_ta(hdr_of: impl Fn(&crate::object::ObjData, usize) -> usize) -> Option<[u32; 8]> {
    use crate::builtins::arraybuffer::{BufferData, ViewData};
    use crate::builtins::typedarray::Kind;
    let buf = Obj::new(None, Class::ArrayBuffer(Box::new(BufferData { bytes: vec![0; 16], max: None, detached: false, shared: false, immutable: false, foreign: false, untransferable: false })));
    let view = Box::new(ViewData::new(Kind::Uint8, buf.clone(), 0, Some(16)));
    let vp = &*view as *const ViewData as usize;
    let ta = Obj::new(None, Class::TypedArray(view));
    let d = ta.borrow();
    let base = &*d as *const _ as usize;
    let cls = &d.class as *const Class as usize;
    if std::mem::size_of::<Class>() > 24 {
        return None;
    }
    let tag = unsafe { *(cls as *const u8) };
    let mut slot = None;
    for w in 0..std::mem::size_of::<Class>() / 8 {
        if unsafe { *((cls + w * 8) as *const usize) } == vp {
            slot = Some(w * 8);
        }
    }
    let slot = slot?;
    let other = |c: Class| -> u8 {
        let o = Obj::new(None, c);
        let od = o.borrow();
        unsafe { *(&od.class as *const Class as *const u8) }
    };
    let dv = Box::new(ViewData::new(Kind::Uint8, buf.clone(), 0, Some(16)));
    if other(Class::Ordinary) == tag || other(Class::Array) == tag || other(Class::DataView(dv)) == tag || other(Class::ArrayBuffer(Box::new(BufferData { bytes: Vec::new(), max: None, detached: false, shared: false, immutable: false, foreign: false, untransferable: false }))) == tag {
        return None;
    }
    let h = hdr_of(&d, base);
    let class_off = h + (cls - base);
    Some([
        class_off as u32,
        tag as u32,
        (class_off + slot) as u32,
        std::mem::offset_of!(ViewData, kind) as u32,
        std::mem::offset_of!(ViewData, fast_w) as u32,
        std::mem::offset_of!(ViewData, fast_epoch) as u32,
        std::mem::offset_of!(ViewData, fast_ptr) as u32,
        std::mem::offset_of!(ViewData, fast_len) as u32,
    ])
}

fn measure_fn(hdr: usize) -> [u32; 4] {
    use crate::object::{FuncKind, NativeFunc};
    let rc = std::rc::Rc::new(0u64);
    let rc_val = std::rc::Rc::as_ptr(&rc) as usize - unsafe { *(&rc as *const std::rc::Rc<u64> as *const usize) };
    let native = || FuncKind::Native(NativeFunc {
        call: std::rc::Rc::new(|_: &mut crate::vm::Vm, _: &Value, _: &[Value], _: Option<&Obj>| Ok(Value::Undefined)),
        constructor: false,
        realm: 0,
        html_dda: false,
        intr: std::cell::Cell::new(0),
        fast: std::cell::Cell::new(0),
        roots: None,
    });
    let f = Obj::new_function(None, native());
    let d = f.borrow();
    let kp = match &d.class {
        Class::Function(k) => &**k as *const FuncKind as usize,
        _ => return [0; 4],
    };
    if unsafe { *(kp as *const u8) } != 1 || rc_val > 64 || kp & 1 != 0 {
        return [0; 4];
    }
    let base = &*d as *const _ as usize;
    let cls = &d.class as *const Class as usize;
    if std::mem::size_of::<Class>() > 24 {
        return [0; 4];
    }
    let tag = unsafe { *(cls as *const u8) };
    let mut slot = None;
    for w in 0..std::mem::size_of::<Class>() / 8 {
        if unsafe { *((cls + w * 8) as *const usize) } & !1 == kp {
            slot = Some(w * 8);
        }
    }
    let Some(slot) = slot else { return [0; 4] };
    if slot == 0 {
        return [0; 4];
    }
    let other = |c: Class| -> u8 {
        let o = Obj::new(None, c);
        let od = o.borrow();
        unsafe { *(&od.class as *const Class as *const u8) }
    };
    let others = [
        other(Class::Ordinary),
        other(Class::Array),
        other(Class::Arguments),
        other(Class::Error(None)),
        other(Class::Boolean(true)),
        other(Class::Number(1.0)),
        other(Class::Date(0.0)),
        other(Class::Proxy(Box::new(crate::object::ProxyData { target: None, handler: None }))),
    ];
    if others.contains(&tag) {
        return [0; 4];
    }
    let class_off = hdr + (cls - base);
    [class_off as u32, tag as u32, (class_off + slot) as u32, rc_val as u32]
}

fn measure_cls(hdr: usize) -> Option<[u32; 3]> {
    use crate::object::{BoundFunc, FuncKind, ProxyData};
    if std::mem::size_of::<Class>() > 24 {
        return None;
    }
    let tag_of = |c: Class| -> (usize, u8) {
        let o = Obj::new(None, c);
        let d = o.borrow();
        let base = &*d as *const _ as usize;
        let cls = &d.class as *const Class as usize;
        (cls - base, unsafe { *(cls as *const u8) })
    };
    let target = Obj::new(None, Class::Ordinary);
    let (off, f) = tag_of(Class::Function(crate::object::FuncBox::new(FuncKind::Bound(BoundFunc { target, this: Value::Undefined, args: Vec::new() }))));
    let (off2, p) = tag_of(Class::Proxy(Box::new(ProxyData { target: None, handler: None })));
    if off != off2 || f == p {
        return None;
    }
    let spread = |t: u8| f64::from_bits(t as u64 * 0x0101_0101_0101_0101);
    for c in [Class::Ordinary, Class::Array, Class::Error(None), Class::Arguments, Class::Boolean(true), Class::Number(spread(f)), Class::Number(spread(p)), Class::Date(spread(f))] {
        let (o2, t) = tag_of(c);
        if o2 != off || t == f || t == p {
            return None;
        }
    }
    Some([(hdr + off) as u32, f as u32, p as u32])
}

pub fn measure() -> Option<Layout> {
    let o = Obj::new(None, Class::Ordinary);
    {
        let mut d = o.borrow_mut();
        for i in 0..3 {
            d.props.insert(PropKey::name(&format!("p{i}")), Prop::data(Value::Num(1.5 + i as f64), ALL));
        }
        for i in 0..5u32 {
            d.props.insert(PropKey::Index(i), Prop::data(Value::Num(i as f64), ALL));
        }
    }
    let raw = o.0.as_ptr() as usize;
    let d = o.borrow();
    let dbase = &*d as *const _ as usize;
    let cell = o.0.data.as_ptr() as usize;
    if cell != dbase {
        return None;
    }
    let hdr = cell - raw;
    let (shape_off, vals_off, elems_off, dict_off, gen_off) = d.props.probe();
    let props_off = std::ptr::addr_of!(d.props) as usize - dbase;
    let (vals, elems) = d.props.probe_vecs();
    let _ = vals;
    let (vp, vl, vc) = (crate::propvec::PTR_OFF, crate::propvec::LEN_OFF, crate::propvec::CAP_OFF);
    let (ep, el, ec, ek, elo) = elems.offsets();
    let (ep, el, ec, ek, elo) = (ep as u32, el as u32, ec as u32, ek as u32, elo as u32);
    let env = measure_env()?;
    let sample = Prop::data(Value::Num(1.5), ALL);
    let pb = &sample as *const Prop as usize;
    let word = unsafe { *(pb as *const u64) };
    if word != Value::Num(1.5).to_bits() || sample.val().is_none() {
        return None;
    }
    let acc = Prop::accessor(None, None, 0);
    if unsafe { *(&acc as *const Prop as *const u64) } >> 48 != crate::property::T_ACC {
        return None;
    }
    let base = (hdr + props_off) as u32;
    let rel = |x: usize| (hdr + props_off + x) as u32;
    let ta = measure_ta(|_, _| hdr).unwrap_or([0; 8]);
    let fnl = measure_fn(hdr);
    let cl = measure_cls(hdr).unwrap_or([0, u32::MAX, u32::MAX]);
    let l = Layout {
        shape: base + shape_off as u32,
        vals_ptr: rel(vals_off) + vp,
        vals_len: rel(vals_off) + vl,
        vals_cap: rel(vals_off) + vc,
        dict: base + dict_off as u32,
        gen: base + gen_off as u32,
        env_vars_ptr: env.0,
        env_parent: env.1,
        elems_ptr: rel(elems_off) + ep,
        elems_len: rel(elems_off) + el,
        elems_cap: rel(elems_off) + ec,
        elems_kind: rel(elems_off) + ek,
        elems_lo: rel(elems_off) + elo,
        array: (hdr + std::ptr::addr_of!(d.props.array) as usize - dbase) as u32,
        plain: (hdr + std::ptr::addr_of!(d.props.plain) as usize - dbase) as u32,
        named: (hdr + std::ptr::addr_of!(d.props.named) as usize - dbase) as u32,
        extensible: (hdr + std::ptr::addr_of!(d.props.extensible) as usize - dbase) as u32,
        proto: (hdr + std::ptr::addr_of!(d.proto) as usize - dbase) as u32,
        prop_size: std::mem::size_of::<Prop>() as u32,
        prop_flags: std::ptr::addr_of!(sample.flags) as usize as u32 - pb as u32,
        rc_hdr: crate::property::RC_HDR as u32,
        sparse: (hdr + d.props.sparse_ptr() as usize - dbase) as u32,
        has_ro: (hdr + d.props.has_ro_ptr() as usize - dbase) as u32,
        ta_tag_off: ta[0],
        ta_tag: ta[1],
        ta_view: ta[2],
        v_kind: ta[3],
        v_w: ta[4],
        v_epoch: ta[5],
        v_ptr: ta[6],
        v_len: ta[7],
        obj_base: (crate::objref::OBJ_BASE - crate::objref::HEADER) as u32,
        obj_inline: (crate::objref::OBJ_INLINE - crate::objref::HEADER) as u32,
        vm_object_proto: (std::mem::offset_of!(crate::vm::Vm, intr) + std::mem::offset_of!(crate::vm::Intrinsics, object_proto)) as u32,
        vm_array_proto: (std::mem::offset_of!(crate::vm::Vm, intr) + std::mem::offset_of!(crate::vm::Intrinsics, array_proto)) as u32,
        fn_cls: fnl[0],
        fn_tag: fnl[1],
        fn_box: fnl[2],
        rc_val: fnl[3],
        ty_cls: cl[0],
        ty_fn: cl[1],
        ty_px: cl[2],
        code_strs: measure_strs(),
    };
    if l.rc_hdr != 0 {
        return None;
    }
    Some(l)
}

#[cfg(test)]
mod tests {
    #[test]
    fn measures() {
        let l = super::measure().expect("layout");
        eprintln!("{l:?}");
        assert_eq!(l.prop_size % 8, 0);
    }
}
