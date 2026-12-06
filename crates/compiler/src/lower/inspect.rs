use super::*;
use std::rc::Rc;

impl<'r, 'a> Lowerer<'r, 'a> {
    pub fn inspect_fn(&mut self, ty: &Ty) -> R<Fid> {
        let key = format!("{:?}", ty);
        if let Some(&f) = self.inspect_fns.get(&key) {
            return Ok(f);
        }
        let name = format!("__inspect{}", self.inspect_fns.len());
        let fid = self.add_slot(FnSlot {
            name: name.clone(),
            src: FnSrc::Synth,
            this_class: None,
            params: vec![("v".into(), ty.clone())],
            ret: Some(Ty::Void),
            state: FnState::InProgress,
            is_ctor: false,
            exported: false,
        });
        self.inspect_fns.insert(key, fid);

        let saved = std::mem::replace(&mut self.f, FnCtx::new(&name));
        let r = self.build_inspect(ty);
        let done = std::mem::replace(&mut self.f, saved);
        r?;
        let mut f = done.f;
        f.ret = None;
        self.out_funcs[fid as usize] = Some(f);
        self.funcs[fid as usize].state = FnState::Done;
        Ok(fid)
    }

    fn print_lit(&mut self, s: &str) {
        let c = self.str_const(s);
        self.rt("rt_print_str", &[c.v]);
    }

    fn print_nested(&mut self, ty: &Ty, v: V) -> R<()> {
        match ty {
            Ty::Num => {
                self.rt("rt_print_num", &[v]);
            }
            Ty::Bool => {
                self.rt("rt_print_bool", &[v]);
            }
            Ty::Str => {
                self.rt("rt_print_str_quoted", &[v]);
            }
            Ty::Func(_) => self.print_lit("[Function]"),
            Ty::Null => {
                self.rt("rt_print_null", &[]);
            }
            Ty::Void => {}
            Ty::Array(_) | Ty::Class(_) | Ty::Nullable(_) => {
                let f = self.inspect_fn(ty)?;
                self.emit(Inst::Call(None, f, vec![v]));
            }
        }
        Ok(())
    }

    fn build_inspect(&mut self, ty: &Ty) -> R<()> {
        let v = self.vreg_for(ty);
        self.f.f.params.push(v);
        match ty {
            Ty::Nullable(inner) => {
                let isnull_bb = self.new_block();
                let val_bb = self.new_block();
                let n = self.null();
                let c = self.vreg(MTy::I8);
                self.emit(Inst::Cmp(c, CmpOp::Eq, v, n.v));
                self.terminate(Term::Br(c, isnull_bb, val_bb));
                self.switch_to(isnull_bb);
                self.rt("rt_print_null", &[]);
                self.terminate(Term::Ret(None));
                self.switch_to(val_bb);
                let inner = (**inner).clone();
                self.print_nested(&inner, v)?;
                self.terminate(Term::Ret(None));
            }
            Ty::Array(elem) => {
                let elem = (**elem).clone();

                let mut base = None;
                let mut levels = 1u32;
                let mut cur = elem.clone();
                loop {
                    match cur {
                        Ty::Num => {
                            base = Some(0);
                            break;
                        }
                        Ty::Bool => {
                            base = Some(1);
                            break;
                        }
                        Ty::Str => {
                            base = Some(2);
                            break;
                        }
                        Ty::Array(inner) => {
                            levels += 1;
                            cur = *inner;
                        }
                        _ => break,
                    }
                }
                if let Some(b) = base {
                    let bv = self.int(MTy::I32, b);
                    let lv = self.int(MTy::I32, levels as i64);
                    self.rt("rt_print_array", &[v, bv, lv]);
                    self.terminate(Term::Ret(None));
                    return Ok(());
                }

                let len = self.vreg(MTy::F64);
                self.emit(Inst::ArrLen(len, v));
                let zero = self.num(0.0);
                let empty = self.vreg(MTy::I8);
                self.emit(Inst::Cmp(empty, CmpOp::Eq, len, zero.v));
                let empty_bb = self.new_block();
                let some_bb = self.new_block();
                self.terminate(Term::Br(empty, empty_bb, some_bb));
                self.switch_to(empty_bb);
                self.print_lit("[]");
                self.terminate(Term::Ret(None));

                self.switch_to(some_bb);
                self.print_lit("[ ");
                let i = self.vreg(MTy::F64);
                self.emit(Inst::F64(i, 0.0));
                let cond = self.new_block();
                let body = self.new_block();
                let end = self.new_block();
                self.terminate(Term::Jump(cond));
                self.switch_to(cond);
                let lt = self.vreg(MTy::I8);
                self.emit(Inst::Cmp(lt, CmpOp::Lt, i, len));
                self.terminate(Term::Br(lt, body, end));
                self.switch_to(body);
                let first = self.vreg(MTy::I8);
                self.emit(Inst::Cmp(first, CmpOp::Gt, i, zero.v));
                let sep_bb = self.new_block();
                let item_bb = self.new_block();
                self.terminate(Term::Br(first, sep_bb, item_bb));
                self.switch_to(sep_bb);
                self.print_lit(", ");
                self.terminate(Term::Jump(item_bb));
                self.switch_to(item_bb);
                let item = self.vreg_for(&elem);
                self.emit(Inst::ArrGet(item, v, i));
                self.print_nested(&elem, item)?;
                let one = self.num(1.0);
                self.emit(Inst::Bin(i, BinOp::Add, i, one.v));
                self.terminate(Term::Jump(cond));
                self.switch_to(end);
                self.print_lit(" ]");
                self.terminate(Term::Ret(None));
            }
            Ty::Class(cid) => {
                let (name, fields) = {
                    let c = &self.classes[*cid];
                    (if c.is_record { String::new() } else { c.name.clone() }, c.fields.clone())
                };
                if !name.is_empty() {
                    self.print_lit(&format!("{name} "));
                }
                if fields.is_empty() {
                    self.print_lit("{}");
                } else {
                    self.print_lit("{ ");
                    for (i, (fname, fty)) in fields.iter().enumerate() {
                        if i > 0 {
                            self.print_lit(", ");
                        }
                        self.print_lit(&format!("{fname}: "));
                        let d = self.vreg_for(fty);
                        self.emit(Inst::Load(d, v, 16 + 8 * i as i32));
                        self.print_nested(fty, d)?;
                    }
                    self.print_lit(" }");
                }
                self.terminate(Term::Ret(None));
            }
            other => {
                return err(0, format!("cannot generate formatting for `{}`", self.ty_name(other)));
            }
        }
        Ok(())
    }
}

#[allow(dead_code)]
fn _unused(_: Rc<()>) {}
