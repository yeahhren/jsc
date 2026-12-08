mod breaks;
mod proto;
mod segments;

use super::available::read_matcher;
use super::host::{new_instance, proto_for};
use super::locale_list::canonicalize_locale_list;
use super::options::Opts;
use super::resolve::resolve_locale;
use super::service::define_service;
use crate::object::Obj;
use crate::value::{JsResult, Value};
use crate::vm::Vm;
use icu_locale::Locale;

pub struct SegmenterData {
    pub locale: Locale,
    pub granularity: String,
}

fn initialize(vm: &mut Vm, locales: &Value, options: &Value) -> JsResult<SegmenterData> {
    let requested = canonicalize_locale_list(vm, locales)?;
    let opts = Opts::object(vm, options)?;
    read_matcher(vm, &opts)?;
    let resolved = resolve_locale(&requested, &[]);
    let granularity = opts.string_or(vm, "granularity", &["grapheme", "word", "sentence"], "grapheme")?;
    Ok(SegmenterData { locale: resolved.locale, granularity })
}

fn create(vm: &mut Vm, args: &[Value], nt: Option<&Obj>) -> JsResult<Value> {
    let Some(nt) = nt else {
        return vm.type_error("Constructor Intl.Segmenter requires 'new'");
    };
    let proto = proto_for(vm, "Intl.Segmenter.prototype", Some(nt))?;
    let locales = args.first().cloned().unwrap_or(Value::Undefined);
    let options = args.get(1).cloned().unwrap_or(Value::Undefined);
    let data = initialize(vm, &locales, &options)?;
    Ok(Value::Obj(new_instance(proto, data)))
}

pub fn init(vm: &mut Vm, ns: &Obj) {
    let (_, proto) = define_service(vm, ns, "Segmenter", 0, |vm, _, args, nt| create(vm, args, nt));
    proto::init(vm, &proto);
    segments::init(vm);
}

crate::slots_leaf!(SegmenterData);
