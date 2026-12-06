use super::build::Built;
use super::components::Kind;
use super::input::to_input;
use super::plan::plan;
use super::render::Piece;
use super::DateTimeFormatData;
use crate::builtins::intl::number_format::part::part_object;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use std::rc::Rc;

pub fn built_for(vm: &mut Vm, data: &Rc<DateTimeFormatData>, kind: Kind) -> JsResult<Rc<Built>> {
    let cached = data.built.borrow().get(&kind).cloned();
    let entry = match cached {
        Some(entry) => entry,
        None => {
            let entry = plan(data, kind).and_then(|spec| Built::new(data, spec, kind)).map(Rc::new);
            data.built.borrow_mut().insert(kind, entry.clone());
            entry
        }
    };
    match entry {
        Some(built) => Ok(built),
        None => vm.type_error("the formatted value has no fields in common with the formatter options"),
    }
}

pub fn pieces_for(vm: &mut Vm, data: &Rc<DateTimeFormatData>, value: &Value) -> JsResult<Vec<Piece>> {
    let input = to_input(vm, data, value)?;
    let built = built_for(vm, data, input.kind)?;
    Ok(built.pieces(data, &input))
}

pub fn text(pieces: &[Piece]) -> String {
    pieces.iter().map(|p| p.text.as_str()).collect()
}

pub fn parts_value(vm: &mut Vm, pieces: &[Piece], with_source: bool) -> Value {
    let items =
        pieces.iter().map(|p| Value::Obj(part_object(vm, p.kind, &p.text, with_source.then_some(p.source)))).collect();
    Value::Obj(vm.new_array(items))
}
