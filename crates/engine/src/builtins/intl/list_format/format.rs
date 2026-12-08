use crate::value::View;
use super::ListFormatData;
use crate::builtins::intl::wparts::Collector;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_list::parts::ELEMENT;
use writeable::Writeable;

pub fn string_list(vm: &mut Vm, iterable: &Value) -> JsResult<Vec<String>> {
    if iterable.is_undefined() {
        return Ok(Vec::new());
    }
    let rec = vm.get_iterator(iterable)?;
    let mut list = Vec::new();
    while let Some(v) = vm.iterator_step(&rec)? {
        match v.view() {
            View::Str(s) => list.push(s.to_rust()),
            _ => {
                vm.iterator_close_silent(&rec.iter);
                return vm.type_error("iterable elements must be strings");
            }
        }
    }
    Ok(list)
}

pub fn segments(data: &ListFormatData, list: &[String]) -> Vec<(bool, String)> {
    let formatted = data.formatter.format(list.iter().map(String::as_str));
    let mut c = Collector::default();
    let _ = formatted.write_to_parts(&mut c);
    let mut elements: Vec<(usize, usize)> =
        c.spans.iter().filter(|(_, _, p)| *p == ELEMENT).map(|(s, e, _)| (*s, *e)).collect();
    elements.sort();
    let mut out = Vec::new();
    let mut at = 0;
    for (start, end) in elements {
        if start > at {
            out.push((false, c.text[at..start].to_string()));
        }
        out.push((true, c.text[start..end].to_string()));
        at = end;
    }
    if at < c.text.len() {
        out.push((false, c.text[at..].to_string()));
    }
    out
}
