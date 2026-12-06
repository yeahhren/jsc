mod charset;
mod classset;
mod compile;
mod exec;
mod props;
mod program;

pub use compile::compile;
pub use exec::UNSET;
pub use program::{Flags, Program};

use crate::string::JsStr;
use std::rc::Rc;

pub struct RegExpData {
    pub source: JsStr,
    pub flags: Flags,
    pub program: Rc<Program>,
    pub legacy: bool,
    pub realm: u32,
}
