use super::breaks::{compute, Breaks};
use crate::builtins::intl::host::{new_instance, this_slot};
use crate::builtins::iterator::{define_iterator_proto, host_state};
use crate::native::arg;
use crate::object::Obj;
use crate::property::{Prop, PropKey, ALL, HIDDEN};
use crate::string::JsStr;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

const SEGMENTS: &str = "Intl.Segments.prototype";
const ITERATOR: &str = "Intl.SegmentIterator.prototype";

pub struct SegmentsData {
    string: JsStr,
    word: bool,
    breaks: Breaks,
}

struct IteratorState {
    segments: Rc<SegmentsData>,
    next: usize,
}

pub fn create_segments(vm: &mut Vm, granularity: &str, string: JsStr) -> Obj {
    let breaks = compute(granularity, &string.units());
    let proto = vm.intr.protos.get(SEGMENTS).cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    new_instance(proto, SegmentsData { string, word: granularity == "word", breaks })
}

fn segment_object(vm: &mut Vm, data: &SegmentsData, slot: usize) -> Value {
    let (start, end) = (data.breaks.bounds[slot], data.breaks.bounds[slot + 1]);
    let text = JsStr::new(data.string.units()[start..end].to_vec());
    let o = vm.new_object();
    o.set_raw(PropKey::name("segment"), Value::Str(text), ALL);
    o.set_raw(PropKey::name("index"), Value::Num(start as f64), ALL);
    o.set_raw(PropKey::name("input"), Value::Str(data.string.clone()), ALL);
    if data.word {
        let flag = data.breaks.word_like.get(slot).copied().unwrap_or(false);
        o.set_raw(PropKey::name("isWordLike"), Value::Bool(flag), ALL);
    }
    Value::Obj(o)
}

fn containing(vm: &mut Vm, this: &Value, args: &[Value]) -> JsResult<Value> {
    let data = this_slot::<SegmentsData>(vm, this, "%Segments.prototype%.containing")?;
    let n = vm.to_number(&arg(args, 0))?;
    let n = if n.is_nan() { 0.0 } else { n.trunc() };
    if n < 0.0 || n >= data.string.len() as f64 {
        return Ok(Value::Undefined);
    }
    let at = n as usize;
    let slot = data.breaks.bounds.partition_point(|b| *b <= at) - 1;
    Ok(segment_object(vm, &data, slot))
}

fn iterate(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let data = this_slot::<SegmentsData>(vm, this, "%Segments.prototype%[@@iterator]")?;
    let proto = vm.intr.protos.get(ITERATOR).cloned().unwrap_or_else(|| vm.intr.object_proto.clone());
    Ok(Value::Obj(new_instance(proto, std::cell::RefCell::new(IteratorState { segments: data, next: 0 }))))
}

fn next(vm: &mut Vm, this: &Value) -> JsResult<Value> {
    let step = host_state::<Rc<std::cell::RefCell<IteratorState>>, _>(this, |s| {
        let mut st = s.borrow_mut();
        let slots = st.segments.breaks.bounds.len().saturating_sub(1);
        if st.next >= slots {
            return None;
        }
        let slot = st.next;
        st.next += 1;
        Some((st.segments.clone(), slot))
    });
    match step {
        None => vm.type_error("next method called on incompatible receiver"),
        Some(None) => Ok(vm.create_iter_result(Value::Undefined, true)),
        Some(Some((data, slot))) => {
            let value = segment_object(vm, &data, slot);
            Ok(vm.create_iter_result(value, false))
        }
    }
}

pub fn init(vm: &mut Vm) {
    let proto = vm.new_object();
    vm.def_fn(&proto, "containing", 1, |vm, this, args, _| containing(vm, this, args));
    let key = PropKey::Sym(vm.sym.iterator.clone());
    let f = vm.native_fn("[Symbol.iterator]", 0, |vm, this, _, _| iterate(vm, this));
    proto.borrow_mut().props.insert(key, Prop::data(Value::Obj(f), HIDDEN));
    vm.intr.protos.insert(SEGMENTS, proto);
    define_iterator_proto(vm, ITERATOR, "Segmenter String Iterator", next);
}

impl crate::gc::trace::Slots for SegmentsData {
    fn trace_slots(&self, t: &mut dyn crate::gc::trace::Tracer) {
        crate::gc::trace::Trace::trace(&self.string, t);
    }
}

impl crate::gc::trace::Slots for std::cell::RefCell<IteratorState> {
    fn trace_slots(&self, t: &mut dyn crate::gc::trace::Tracer) {
        if let Ok(s) = self.try_borrow() {
            crate::gc::trace::Slots::trace_slots(&*s.segments, t);
        }
    }
}
