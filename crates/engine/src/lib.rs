macro_rules! gate {
    ($key:literal, $vm:ident, $t:ident, $body:expr) => {{
        #[export_name = concat!("ov_bi_", $key)]
        fn __gate($vm: &mut $crate::vm::Vm, $t: &$crate::object::Obj) {
            let _ = $t;
            $body;
        }
        $crate::strip::run($vm, &$t, const { $crate::strip::key_hash($key) });
    }};
}

macro_rules! gate_op {
    ($key:literal, $f:expr) => {{
        #[export_name = concat!("ov_bi_", $key)]
        fn __gate() -> usize {
            $f as usize
        }
    }};
}

pub mod strip;
pub mod aot;
pub mod image;
pub mod arith;
pub mod asyncfn;
pub mod asyncgen;
pub mod bigint;
pub mod builtins;
pub mod bytecode;
pub mod call;
#[cfg(feature = "compile")]
pub mod compiler;
pub mod features;
pub mod convert;
pub mod coro;
pub mod delegate;
pub mod direct_eval;
pub mod dispose;
pub mod datacell;
pub mod elems;
pub mod enumerator;
pub mod env;
pub mod exec;
#[cfg(windows)]
pub mod crash;
pub mod fast;
pub mod fast_ic;
pub mod fwd;
pub mod call_link;
pub mod poly_ic;
pub mod inline_alloc;
pub mod layout;
pub mod exec_fast;
pub mod generator;
pub mod gc;
pub mod host;
pub mod interp;
pub mod iter;
pub mod tni;
pub mod module;
pub mod names;
pub mod native;
pub mod object;
pub mod objref;
pub mod objops;
pub mod ops;
pub mod shape;
pub mod dict;
pub mod srcpos;
pub mod stackmap;
pub mod promise;
pub mod property;
pub mod propvec;
pub mod proxy;
pub mod realm;
pub mod regexp;
pub mod string;
pub mod symbol;
pub mod teardown;
pub mod tier;
pub mod timers;
pub mod value;
pub mod vecloop;
pub mod vm;
pub mod watch;

pub use value::{JsResult, Value};
pub use vm::Vm;
