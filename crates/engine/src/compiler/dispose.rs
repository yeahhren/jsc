use super::scope::name_of;
use super::{CResult, Compiler, Ctl};
use crate::bytecode::Op;
use oxc_ast::ast::*;

pub const DISPOSABLES: &str = "%disposables";

pub struct Disposal {
    start: usize,
    is_async: bool,
}

pub fn using_kind(stmts: &[Statement<'_>]) -> Option<bool> {
    let mut found = None;
    for s in stmts {
        if let Statement::VariableDeclaration(d) = s {
            match d.kind {
                VariableDeclarationKind::Using => found = found.or(Some(false)),
                VariableDeclarationKind::AwaitUsing => found = Some(true),
                _ => {}
            }
        }
    }
    found
}

pub fn declaration_using(d: &VariableDeclaration<'_>) -> Option<bool> {
    match d.kind {
        VariableDeclarationKind::Using => Some(false),
        VariableDeclarationKind::AwaitUsing => Some(true),
        _ => None,
    }
}

impl<'s> Compiler<'s> {
    pub fn disposal_begin(&mut self, is_async: bool) -> Disposal {
        self.emit(Op::NewArray);
        self.store_name(&name_of(DISPOSABLES), true);
        let start = self.emit(Op::TryStart(0));
        self.f().ctl.push(Ctl::Finally { sites: Vec::new() });
        Disposal { start, is_async }
    }

    pub fn disposal_end(&mut self, d: Disposal) {
        let Some(Ctl::Finally { sites }) = self.f().ctl.pop() else {
            panic!("control stack out of sync");
        };
        self.emit(Op::TryEnd);
        self.emit(Op::Undefined);
        let normal = self.emit(Op::Gosub(0));
        self.emit(Op::Pop);
        let end = self.emit(Op::Jump(0));
        self.patch(d.start);
        let exc = self.emit(Op::Gosub(0));
        self.emit(Op::Throw);
        let ok_start = self.here();
        self.patch_to(normal, ok_start);
        for s in sites {
            self.patch_to(s, ok_start);
        }
        self.load_name(&name_of(DISPOSABLES));
        self.emit(Op::Dispose(d.is_async, false));
        self.finish_dispose(d.is_async);
        let err_start = self.here();
        self.patch_to(exc, err_start);
        self.load_name(&name_of(DISPOSABLES));
        self.emit(Op::Dispose(d.is_async, true));
        self.finish_dispose(d.is_async);
        self.patch(end);
    }

    fn finish_dispose(&mut self, is_async: bool) {
        if is_async {
            self.emit(Op::Await);
        }
        self.emit(Op::Pop);
        self.emit(Op::Ret);
    }

    pub fn disposal_scope<F>(&mut self, is_async: bool, body: F) -> CResult<()>
    where
        F: FnOnce(&mut Self) -> CResult<()>,
    {
        let d = self.disposal_begin(is_async);
        body(self)?;
        self.disposal_end(d);
        Ok(())
    }

    pub fn register_disposable(&mut self, is_async: bool) {
        self.emit(Op::AddDisposable(is_async));
    }
}
