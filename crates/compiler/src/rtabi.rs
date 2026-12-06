use crate::mir::MTy::{self, *};

pub struct RtSig {
    pub name: &'static str,
    pub params: &'static [MTy],
    pub ret: Option<MTy>,
}

macro_rules! sigs {
    ($( $name:ident ( $($p:ident),* ) $(-> $r:ident)? ; )*) => {
        pub static SIGS: &[RtSig] = &[
            $( RtSig { name: stringify!($name), params: &[$($p),*], ret: sigs!(@ret $($r)?) }, )*
        ];
    };
    (@ret) => { None };
    (@ret $r:ident) => { Some($r) };
}

sigs! {
    rt_free(Rc);
    rt_retain(Rc);
    rt_release(Rc);
    rt_alloc_struct(I32, I64) -> Rc;
    rt_str_concat(Rc, Rc) -> Rc;
    rt_str_concat3(Rc, Rc, Rc) -> Rc;
    rt_str_concat4(Rc, Rc, Rc, Rc) -> Rc;
    rt_str_concat5(Rc, Rc, Rc, Rc, Rc) -> Rc;
    rt_str_concat6(Rc, Rc, Rc, Rc, Rc, Rc) -> Rc;
    rt_str_eq(Rc, Rc) -> I8;
    rt_str_cmp(Rc, Rc) -> I64;
    rt_str_len(Rc) -> F64;
    rt_str_char_at(Rc, F64) -> Rc;
    rt_str_char_code_at(Rc, F64) -> F64;
    rt_str_slice(Rc, F64, F64) -> Rc;
    rt_str_index_of(Rc, Rc) -> F64;
    rt_str_includes(Rc, Rc) -> I8;
    rt_str_starts_with(Rc, Rc) -> I8;
    rt_str_ends_with(Rc, Rc) -> I8;
    rt_str_to_upper(Rc) -> Rc;
    rt_str_to_lower(Rc) -> Rc;
    rt_str_trim(Rc) -> Rc;
    rt_str_repeat(Rc, F64) -> Rc;
    rt_str_split(Rc, Rc) -> Rc;
    rt_num_to_str(F64) -> Rc;
    rt_num_to_fixed(F64, F64) -> Rc;
    rt_bool_to_str(I8) -> Rc;
    rt_parse_float(Rc) -> F64;
    rt_parse_int(Rc) -> F64;
    rt_sin(F64) -> F64;
    rt_cos(F64) -> F64;
    rt_tan(F64) -> F64;
    rt_asin(F64) -> F64;
    rt_acos(F64) -> F64;
    rt_atan(F64) -> F64;
    rt_exp(F64) -> F64;
    rt_log(F64) -> F64;
    rt_log2(F64) -> F64;
    rt_log10(F64) -> F64;
    rt_cbrt(F64) -> F64;
    rt_pow(F64, F64) -> F64;
    rt_atan2(F64, F64) -> F64;
    rt_fmod(F64, F64) -> F64;
    rt_round(F64) -> F64;
    rt_random() -> F64;
    rt_now_ms() -> F64;
    rt_perf_now() -> F64;
    rt_array_new(I32, I64) -> Rc;
    rt_array_push(Rc, I64);
    rt_array_pop(Rc) -> I64;
    rt_oob(I64, I64);
    rt_array_slice(Rc, F64, F64) -> Rc;
    rt_array_join(Rc, Rc, I32) -> Rc;
    rt_array_reverse(Rc);
    rt_array_sort_num(Rc);
    rt_print_str(Rc);
    rt_print_str_quoted(Rc);
    rt_print_num(F64);
    rt_print_bool(I8);
    rt_print_null();
    rt_print_sep();
    rt_print_nl();
    rt_print_array(Rc, I32, I32);
    rt_throw(Rc);
    rt_init();
    rt_shutdown() -> I32;
}

pub fn lookup(name: &str) -> &'static RtSig {
    SIGS.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("unknown runtime function {name}"))
}
