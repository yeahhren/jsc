use crate::object::{Class, Obj};
use crate::property::{Prop, PropKey, Slot, ALL};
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
    pub array: u32,
    pub plain: u32,
    pub extensible: u32,
    pub proto: u32,
    pub prop_size: u32,
    pub prop_flags: u32,
    pub rc_hdr: u32,
}

pub const SIZE: usize = std::mem::size_of::<Layout>();

impl Layout {
    pub fn to_bytes(&self) -> Vec<u8> {
        let p = self as *const Layout as *const u8;
        unsafe { std::slice::from_raw_parts(p, SIZE).to_vec() }
    }
}

fn vec_words<T>(v: &Vec<T>) -> Option<(u32, u32, u32)> {
    let words = unsafe { std::slice::from_raw_parts(v as *const Vec<T> as *const usize, 3) };
    let ptr = words.iter().position(|w| *w == v.as_ptr() as usize)?;
    let len = words.iter().enumerate().position(|(i, w)| i != ptr && *w == v.len())?;
    if v.capacity() == v.len() {
        return None;
    }
    Some((ptr as u32 * 8, len as u32 * 8, (3 - ptr - len) as u32 * 8))
}

fn measure_env() -> Option<(u32, u32)> {
    use crate::bytecode::ScopeLayout;
    use crate::env::Env;
    use crate::string::JsStr;
    let names: Vec<JsStr> = (0..3).map(|i| JsStr::from(format!("v{i}").as_str())).collect();
    let parent = Env::new(ScopeLayout::empty(), None);
    let e = Env::new(ScopeLayout::new(names, vec![false; 3], vec![0; 3]), Some(parent));
    e.borrow_mut().vars.reserve(5);
    let raw = unsafe { *(&e as *const Env as *const usize) };
    let d = e.borrow();
    let dbase = &*d as *const _ as usize;
    let hdr = e.0.as_ptr() as usize - raw;
    let (vp, _, _) = vec_words(&d.vars)?;
    let vars_off = hdr + std::ptr::addr_of!(d.vars) as usize - dbase + vp as usize;
    let par_off = hdr + std::ptr::addr_of!(d.parent) as usize - dbase;
    let pw = unsafe { *((e.0.as_ptr() as usize + (std::ptr::addr_of!(d.parent) as usize - dbase)) as *const usize) };
    let prm = d.parent.as_ref().map(|p| unsafe { *(p as *const Env as *const usize) });
    if prm != Some(pw) {
        return None;
    }
    Some((vars_off as u32, par_off as u32))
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
    let raw = unsafe { *(&o as *const Obj as *const usize) };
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
    let (ep, el, ec, ek) = elems.offsets();
    let (ep, el, ec, ek) = (ep as u32, el as u32, ec as u32, ek as u32);
    let env = measure_env()?;
    let sample = Prop::data(Value::Num(1.5), ALL);
    let pb = &sample as *const Prop as usize;
    let tag = unsafe { *(pb as *const u8) };
    let num = unsafe { *((pb + 8) as *const f64) };
    if tag != 3 || num != 1.5 || !matches!(sample.slot, Slot::Data(_)) {
        return None;
    }
    let acc = Slot::Accessor(Box::new(crate::property::Accessor { get: None, set: None }));
    let acc_tag = unsafe { *(&acc as *const Slot as *const u8) };
    if acc_tag < 9 {
        return None;
    }
    let base = (hdr + props_off) as u32;
    let rel = |x: usize| (hdr + props_off + x) as u32;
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
        array: (hdr + std::ptr::addr_of!(d.props.array) as usize - dbase) as u32,
        plain: (hdr + std::ptr::addr_of!(d.props.plain) as usize - dbase) as u32,
        extensible: (hdr + std::ptr::addr_of!(d.props.extensible) as usize - dbase) as u32,
        proto: (hdr + std::ptr::addr_of!(d.proto) as usize - dbase) as u32,
        prop_size: std::mem::size_of::<Prop>() as u32,
        prop_flags: std::ptr::addr_of!(sample.flags) as usize as u32 - pb as u32,
        rc_hdr: crate::property::RC_HDR as u32,
    };
    if l.rc_hdr != 16 {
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
