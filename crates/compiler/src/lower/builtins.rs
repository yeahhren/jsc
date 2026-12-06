use super::decls::e_span;
use super::*;

impl<'r, 'a> Lowerer<'r, 'a> {
    pub fn namespace_const(&self, ns: &str, name: &str) -> Option<f64> {
        use std::f64::consts::*;
        Some(match (ns, name) {
            ("Math", "PI") => PI,
            ("Math", "E") => E,
            ("Math", "LN2") => LN_2,
            ("Math", "LN10") => LN_10,
            ("Math", "LOG2E") => LOG2_E,
            ("Math", "LOG10E") => LOG10_E,
            ("Math", "SQRT2") => SQRT_2,
            ("Math", "SQRT1_2") => FRAC_1_SQRT_2,
            ("Number", "MAX_SAFE_INTEGER") => 9007199254740991.0,
            ("Number", "MIN_SAFE_INTEGER") => -9007199254740991.0,
            ("Number", "EPSILON") => f64::EPSILON,
            ("Number", "MAX_VALUE") => f64::MAX,
            ("Number", "MIN_VALUE") => 5e-324,
            ("Number", "POSITIVE_INFINITY") => f64::INFINITY,
            ("Number", "NEGATIVE_INFINITY") => f64::NEG_INFINITY,
            ("Number", "NaN") => f64::NAN,
            _ => return None,
        })
    }

    fn eval_args(&mut self, args: &'r [Argument<'a>], ptys: &[Ty], what: &str, pos: u32) -> R<Vec<Val>> {
        if args.len() != ptys.len() {
            return err(pos, format!("`{what}` expects {} argument(s), got {}", ptys.len(), args.len()));
        }
        let mut out = vec![];
        for (a, pt) in args.iter().zip(ptys) {
            let e = self.arg_expr(a)?;
            let v = self.expr(e, Some(pt))?;
            self.check_assign(&v.ty, pt, e_span(e))?;
            out.push(v);
        }
        Ok(out)
    }

    fn rt_call(
        &mut self,
        sym: &'static str,
        recv: Option<&Val>,
        args: &'r [Argument<'a>],
        ptys: &[Ty],
        ret: Ty,
        what: &str,
        pos: u32,
    ) -> R<Val> {
        let vals = self.eval_args(args, ptys, what, pos)?;
        let mut avs: Vec<V> = recv.map(|r| r.v).into_iter().collect();
        avs.extend(vals.iter().map(|v| v.v));
        if ret == Ty::Void {
            self.rt(sym, &avs);
            return Ok(Val { v: u32::MAX, ty: Ty::Void, own: false });
        }
        Ok(self.rt_val(sym, &avs, ret))
    }

    pub fn global_call(&mut self, name: &str, args: &'r [Argument<'a>], pos: u32) -> R<Val> {
        match name {
            "parseFloat" => self.rt_call("rt_parse_float", None, args, &[Ty::Str], Ty::Num, name, pos),
            "parseInt" => self.rt_call("rt_parse_int", None, args, &[Ty::Str], Ty::Num, name, pos),
            "isNaN" => {
                let v = self.eval_args(args, &[Ty::Num], name, pos)?;
                let d = self.vreg(MTy::I8);
                self.emit(Inst::Cmp(d, CmpOp::Ne, v[0].v, v[0].v));
                Ok(Val { v: d, ty: Ty::Bool, own: false })
            }
            "String" => {
                if args.len() != 1 {
                    return err(pos, "String() takes one argument");
                }
                let e = self.arg_expr(&args[0])?;
                let v = self.expr(e, None)?;
                self.to_str(&v, pos)
            }
            "Number" => {
                if args.len() != 1 {
                    return err(pos, "Number() takes one argument");
                }
                let e = self.arg_expr(&args[0])?;
                let v = self.expr(e, None)?;
                match v.ty {
                    Ty::Num => Ok(v),
                    Ty::Str => Ok(self.rt_val("rt_parse_float", &[v.v], Ty::Num)),
                    Ty::Bool => {
                        let one = self.num(1.0);
                        let zero = self.num(0.0);
                        let r = self.vreg(MTy::F64);

                        let t = self.vreg(MTy::I8);
                        self.emit(Inst::Mov(t, v.v));
                        let _ = (one, zero, r);
                        err(pos, "Number(boolean) is not supported yet")
                    }
                    _ => err(pos, "unsupported Number() argument"),
                }
            }
            "Boolean" => {
                let e = self.arg_expr(&args[0])?;
                let v = self.expr(e, None)?;
                let t = self.truthy(&v, pos)?;
                Ok(Val { v: t, ty: Ty::Bool, own: false })
            }
            _ => err(pos, format!("cannot find function `{name}`")),
        }
    }

    pub fn namespace_call(
        &mut self,
        ns: &str,
        name: &str,
        args: &'r [Argument<'a>],
        pos: u32,
        _hint: Option<&Ty>,
    ) -> R<Option<Val>> {
        let void = Val { v: u32::MAX, ty: Ty::Void, own: false };
        match ns {
            "console" if matches!(name, "log" | "error" | "warn" | "info" | "debug") => {
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        self.rt("rt_print_sep", &[]);
                    }
                    let e = self.arg_expr(a)?;
                    let v = self.expr(e, None)?;
                    self.print_value(&v, e_span(e))?;
                }
                self.rt("rt_print_nl", &[]);
                Ok(Some(void))
            }
            "Math" => self.math_call(name, args, pos).map(Some),
            "Date" if name == "now" => {
                self.eval_args(args, &[], "Date.now", pos)?;
                let d = self.rt("rt_now_ms", &[]).unwrap();
                Ok(Some(Val { v: d, ty: Ty::Num, own: false }))
            }
            "performance" if name == "now" => {
                self.eval_args(args, &[], "performance.now", pos)?;
                let d = self.rt("rt_perf_now", &[]).unwrap();
                Ok(Some(Val { v: d, ty: Ty::Num, own: false }))
            }
            "Number" if matches!(name, "isInteger" | "isNaN" | "isFinite") => {
                let v = self.eval_args(args, &[Ty::Num], name, pos)?;
                let x = v[0].v;
                let d = self.vreg(MTy::I8);
                match name {
                    "isNaN" => self.emit(Inst::Cmp(d, CmpOp::Ne, x, x)),
                    "isInteger" => {
                        let t = self.vreg(MTy::F64);
                        self.emit(Inst::Un(t, UnOp::Trunc, x));
                        self.emit(Inst::Cmp(d, CmpOp::Eq, t, x));
                    }
                    _ => {
                        let a = self.vreg(MTy::F64);
                        self.emit(Inst::Un(a, UnOp::Abs, x));
                        let inf = self.num(f64::INFINITY);
                        self.emit(Inst::Cmp(d, CmpOp::Lt, a, inf.v));
                    }
                }
                Ok(Some(Val { v: d, ty: Ty::Bool, own: false }))
            }
            _ => Ok(None),
        }
    }

    fn math_call(&mut self, name: &str, args: &'r [Argument<'a>], pos: u32) -> R<Val> {
        let un = |s: &mut Self, op: UnOp, args: &'r [Argument<'a>]| -> R<Val> {
            let v = s.eval_args(args, &[Ty::Num], name, pos)?;
            let d = s.vreg(MTy::F64);
            s.emit(Inst::Un(d, op, v[0].v));
            Ok(Val { v: d, ty: Ty::Num, own: false })
        };
        match name {
            "sqrt" => un(self, UnOp::Sqrt, args),
            "floor" => un(self, UnOp::Floor, args),
            "ceil" => un(self, UnOp::Ceil, args),
            "trunc" => un(self, UnOp::Trunc, args),
            "abs" => un(self, UnOp::Abs, args),
            "round" => self.rt_call("rt_round", None, args, &[Ty::Num], Ty::Num, name, pos).map(plain),
            "sin" => self.rt_call("rt_sin", None, args, &[Ty::Num], Ty::Num, name, pos).map(plain),
            "cos" => self.rt_call("rt_cos", None, args, &[Ty::Num], Ty::Num, name, pos).map(plain),
            "tan" => self.rt_call("rt_tan", None, args, &[Ty::Num], Ty::Num, name, pos).map(plain),
            "asin" => self.rt_call("rt_asin", None, args, &[Ty::Num], Ty::Num, name, pos).map(plain),
            "acos" => self.rt_call("rt_acos", None, args, &[Ty::Num], Ty::Num, name, pos).map(plain),
            "atan" => self.rt_call("rt_atan", None, args, &[Ty::Num], Ty::Num, name, pos).map(plain),
            "exp" => self.rt_call("rt_exp", None, args, &[Ty::Num], Ty::Num, name, pos).map(plain),
            "log" => self.rt_call("rt_log", None, args, &[Ty::Num], Ty::Num, name, pos).map(plain),
            "log2" => self.rt_call("rt_log2", None, args, &[Ty::Num], Ty::Num, name, pos).map(plain),
            "log10" => self.rt_call("rt_log10", None, args, &[Ty::Num], Ty::Num, name, pos).map(plain),
            "cbrt" => self.rt_call("rt_cbrt", None, args, &[Ty::Num], Ty::Num, name, pos).map(plain),
            "atan2" => self.rt_call("rt_atan2", None, args, &[Ty::Num, Ty::Num], Ty::Num, name, pos).map(plain),
            "random" => self.rt_call("rt_random", None, args, &[], Ty::Num, name, pos).map(plain),
            "pow" => {
                let v = self.eval_args(args, &[Ty::Num, Ty::Num], name, pos)?;
                let d = self.vreg(MTy::F64);
                self.emit(Inst::Bin(d, BinOp::Pow, v[0].v, v[1].v));
                Ok(Val { v: d, ty: Ty::Num, own: false })
            }
            "min" | "max" => {
                if args.is_empty() {
                    return self.num_inf(name == "min");
                }
                let mut acc: Option<V> = None;
                for a in args {
                    let e = self.arg_expr(a)?;
                    let v = self.expr(e, Some(&Ty::Num))?;
                    self.check_assign(&v.ty, &Ty::Num, e_span(e))?;
                    acc = Some(match acc {
                        None => v.v,
                        Some(p) => {
                            let d = self.vreg(MTy::F64);
                            self.emit(Inst::Bin(d, if name == "min" { BinOp::Min } else { BinOp::Max }, p, v.v));
                            d
                        }
                    });
                }
                Ok(Val { v: acc.unwrap(), ty: Ty::Num, own: false })
            }
            "sign" => {
                let v = self.eval_args(args, &[Ty::Num], name, pos)?;

                let big = self.num(1e300);
                let m = self.vreg(MTy::F64);
                self.emit(Inst::Bin(m, BinOp::Mul, v[0].v, big.v));
                let big2 = self.num(1e300);
                let m2 = self.vreg(MTy::F64);
                self.emit(Inst::Bin(m2, BinOp::Mul, m, big2.v));
                let one = self.num(1.0);
                let mone = self.num(-1.0);
                let a = self.vreg(MTy::F64);
                self.emit(Inst::Bin(a, BinOp::Min, m2, one.v));
                let b = self.vreg(MTy::F64);
                self.emit(Inst::Bin(b, BinOp::Max, a, mone.v));
                Ok(Val { v: b, ty: Ty::Num, own: false })
            }
            _ => err(pos, format!("`Math.{name}` is not supported")),
        }
    }

    fn num_inf(&mut self, neg: bool) -> R<Val> {
        Ok(self.num(if neg { f64::INFINITY } else { f64::NEG_INFINITY }))
    }

    pub fn num_method(&mut self, recv: &Val, name: &str, args: &'r [Argument<'a>], pos: u32) -> R<Val> {
        match name {
            "toString" if args.is_empty() => Ok(self.rt_val("rt_num_to_str", &[recv.v], Ty::Str)),
            "toFixed" => {
                let vals = self.eval_args(args, &[Ty::Num], name, pos)?;
                Ok(self.rt_val("rt_num_to_fixed", &[recv.v, vals[0].v], Ty::Str))
            }
            _ => err(pos, format!("`number` has no method `{name}`")),
        }
    }

    pub fn str_method(&mut self, recv: &Val, name: &str, args: &'r [Argument<'a>], pos: u32) -> R<Val> {
        let s = Ty::Str;
        let n = Ty::Num;
        match name {
            "charAt" => self.rt_call("rt_str_char_at", Some(recv), args, &[n], s, name, pos),
            "charCodeAt" => self.rt_call("rt_str_char_code_at", Some(recv), args, &[n], Ty::Num, name, pos).map(plain),
            "slice" | "substring" => {
                if args.len() == 1 {
                    let vals = self.eval_args(args, &[Ty::Num], name, pos)?;
                    let end = self.num(9.0e18);
                    Ok(self.rt_val("rt_str_slice", &[recv.v, vals[0].v, end.v], Ty::Str))
                } else {
                    self.rt_call("rt_str_slice", Some(recv), args, &[Ty::Num, Ty::Num], Ty::Str, name, pos)
                }
            }
            "indexOf" => self.rt_call("rt_str_index_of", Some(recv), args, &[s], Ty::Num, name, pos).map(plain),
            "includes" => self.rt_call("rt_str_includes", Some(recv), args, &[s], Ty::Bool, name, pos).map(plain),
            "startsWith" => self.rt_call("rt_str_starts_with", Some(recv), args, &[s], Ty::Bool, name, pos).map(plain),
            "endsWith" => self.rt_call("rt_str_ends_with", Some(recv), args, &[s], Ty::Bool, name, pos).map(plain),
            "toUpperCase" => self.rt_call("rt_str_to_upper", Some(recv), args, &[], s, name, pos),
            "toLowerCase" => self.rt_call("rt_str_to_lower", Some(recv), args, &[], s, name, pos),
            "trim" => self.rt_call("rt_str_trim", Some(recv), args, &[], s, name, pos),
            "repeat" => self.rt_call("rt_str_repeat", Some(recv), args, &[n], s, name, pos),
            "split" => {
                self.rt_call("rt_str_split", Some(recv), args, &[Ty::Str], Ty::Array(Box::new(Ty::Str)), name, pos)
            }
            "toString" => Ok(recv.clone()),
            _ => err(pos, format!("`string` has no method `{name}`")),
        }
    }

    pub fn array_method(&mut self, recv: &Val, elem: &Ty, name: &str, args: &'r [Argument<'a>], pos: u32) -> R<Val> {
        match name {
            "push" => {
                if args.len() != 1 {
                    return err(pos, "`push` takes exactly one argument (spread is not supported yet)");
                }
                let vals = self.eval_args(args, &[elem.clone()], name, pos)?;
                let c = self.consume(&vals[0]);
                self.emit(Inst::ArrPush(recv.v, c));
                let d = self.vreg(MTy::F64);
                self.emit(Inst::ArrLen(d, recv.v));
                Ok(Val { v: d, ty: Ty::Num, own: false })
            }
            "pop" => {
                self.eval_args(args, &[], name, pos)?;
                let d = self.vreg_for(elem);
                self.emit(Inst::ArrPop(d, recv.v));
                Ok(self.owned_result(d, elem.clone()))
            }
            "slice" => {
                if args.is_empty() {
                    let a = self.num(0.0);
                    let b = self.num(9.0e18);
                    return Ok(self.rt_val("rt_array_slice", &[recv.v, a.v, b.v], recv.ty.clone()));
                }
                if args.len() == 1 {
                    let vals = self.eval_args(args, &[Ty::Num], name, pos)?;
                    let b = self.num(9.0e18);
                    return Ok(self.rt_val("rt_array_slice", &[recv.v, vals[0].v, b.v], recv.ty.clone()));
                }
                self.rt_call("rt_array_slice", Some(recv), args, &[Ty::Num, Ty::Num], recv.ty.clone(), name, pos)
            }
            "join" => {
                let tag = match elem {
                    Ty::Num => 0,
                    Ty::Bool => 1,
                    Ty::Str => 2,
                    t => return err(pos, format!("`join` on `{}[]` is not supported", self.ty_name(t))),
                };
                let sep = if args.is_empty() {
                    self.str_const(",")
                } else {
                    let v = self.eval_args(args, &[Ty::Str], name, pos)?;
                    v[0].clone()
                };
                let t = self.int(MTy::I32, tag);
                Ok(self.rt_val("rt_array_join", &[recv.v, sep.v, t], Ty::Str))
            }
            "reverse" => {
                self.eval_args(args, &[], name, pos)?;
                self.rt("rt_array_reverse", &[recv.v]);
                Ok(recv.clone())
            }
            "sort" => {
                if *elem != Ty::Num {
                    return err(
                        pos,
                        "`sort` is only supported for number[] with an `(a, b) => a - b` / `b - a` comparator",
                    );
                }
                let desc = match args.first().and_then(|a| a.as_expression()) {
                    Some(Expression::ArrowFunctionExpression(a)) => match sort_direction(a) {
                        Some(d) => d,
                        None => {
                            return err(pos, "unsupported sort comparator (use `(a, b) => a - b` or `(a, b) => b - a`)")
                        }
                    },
                    _ => {
                        return err(
                            pos,
                            "`sort` needs an `(a, b) => a - b` comparator (JS's default sort compares as strings)",
                        )
                    }
                };
                self.rt("rt_array_sort_num", &[recv.v]);
                if desc {
                    self.rt("rt_array_reverse", &[recv.v]);
                }
                Ok(recv.clone())
            }
            _ => err(pos, format!("`{}` has no method `{name}` (yet)", self.ty_name(&recv.ty))),
        }
    }

    pub fn print_value(&mut self, v: &Val, pos: u32) -> R<()> {
        match &v.ty {
            Ty::Num => {
                self.rt("rt_print_num", &[v.v]);
            }
            Ty::Bool => {
                self.rt("rt_print_bool", &[v.v]);
            }
            Ty::Str => {
                self.rt("rt_print_str", &[v.v]);
            }
            Ty::Null => {
                self.rt("rt_print_null", &[]);
            }
            Ty::Void => return err(pos, "cannot print a `void` value"),
            Ty::Func(_) => {
                let s = self.str_const("[Function]");
                self.rt("rt_print_str", &[s.v]);
            }
            Ty::Array(_) | Ty::Class(_) | Ty::Nullable(_) => {
                let f = self.inspect_fn(&v.ty)?;
                self.emit(Inst::Call(None, f, vec![v.v]));
            }
        }
        Ok(())
    }
}

fn plain(v: Val) -> Val {
    v
}

fn sort_direction(a: &ArrowFunctionExpression) -> Option<bool> {
    if a.params.items.len() != 2 {
        return None;
    }
    let n = |i: usize| match &a.params.items[i].pattern {
        BindingPattern::BindingIdentifier(b) => Some(b.name.as_str().to_string()),
        _ => None,
    };
    let (p0, p1) = (n(0)?, n(1)?);
    let body = match &a.body {
        ArrowFunctionBody::FunctionBody(b) => match b.statements.first() {
            Some(Statement::ReturnStatement(r)) => r.argument.as_ref()?,
            _ => return None,
        },
        other => other.as_expression()?,
    };
    let Expression::BinaryExpression(b) = body else { return None };
    if !matches!(b.operator, BinaryOperator::Subtraction) {
        return None;
    }
    let (Expression::Identifier(l), Expression::Identifier(r)) = (&b.left, &b.right) else { return None };
    if l.name.as_str() == p0 && r.name.as_str() == p1 {
        Some(false)
    } else if l.name.as_str() == p1 && r.name.as_str() == p0 {
        Some(true)
    } else {
        None
    }
}
