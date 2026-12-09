use super::*;

trait WindowsArm {
    fn is_windows_arm(&self) -> bool;
}

impl WindowsArm for target_lexicon::Triple {
    fn is_windows_arm(&self) -> bool {
        self.operating_system == target_lexicon::OperatingSystem::Windows && matches!(self.architecture, target_lexicon::Architecture::Aarch64(_))
    }
}

fn fcc(op: CmpOp) -> FloatCC {
    match op {
        CmpOp::Eq => FloatCC::Equal,
        CmpOp::Ne => FloatCC::NotEqual,
        CmpOp::Lt => FloatCC::LessThan,
        CmpOp::Le => FloatCC::LessThanOrEqual,
        CmpOp::Gt => FloatCC::GreaterThan,
        CmpOp::Ge => FloatCC::GreaterThanOrEqual,
    }
}
fn icc(op: CmpOp) -> IntCC {
    match op {
        CmpOp::Eq => IntCC::Equal,
        CmpOp::Ne => IntCC::NotEqual,
        CmpOp::Lt => IntCC::SignedLessThan,
        CmpOp::Le => IntCC::SignedLessThanOrEqual,
        CmpOp::Gt => IntCC::SignedGreaterThan,
        CmpOp::Ge => IntCC::SignedGreaterThanOrEqual,
    }
}

const TRUSTED: MemFlagsData = MemFlagsData::trusted();

impl<'a, 'b> Tr<'a, 'b> {
    pub fn run(mut self, reach: &[bool]) {
        for t in &self.f.vtys {
            let v = self.b.declare_var(clif_ty(*t));
            self.vars.push(v);
        }
        for i in 0..self.f.blocks.len() {
            let blk = if reach[i] { Some(self.b.create_block()) } else { None };
            self.blocks.push(blk);
        }
        let entry = self.blocks[0].unwrap();
        self.b.append_block_params_for_function_params(entry);
        for bi in 0..self.f.blocks.len() {
            let Some(cb) = self.blocks[bi] else { continue };
            self.b.switch_to_block(cb);
            if bi == 0 {
                let ps: Vec<Value> = self.b.block_params(cb).to_vec();
                for (k, p) in self.f.params.iter().enumerate() {
                    self.b.def_var(self.vars[*p as usize], ps[k]);
                }
            }
            let f = self.f;
            for inst in &f.blocks[bi].insts {
                self.inst(inst);
            }
            self.term(&f.blocks[bi].term);
        }
        self.b.seal_all_blocks();
        let cfg = self.env.isa.frontend_config();
        self.b.finalize(cfg);
    }

    fn val(&mut self, v: V) -> Value {
        self.b.use_var(self.vars[v as usize])
    }
    fn set(&mut self, d: V, val: Value) {
        self.b.def_var(self.vars[d as usize], val);
    }
    fn mty(&self, v: V) -> MTy {
        self.f.vtys[v as usize]
    }

    fn import(&mut self, id: FuncId, sig: Signature, colocated: bool) -> ir::FuncRef {
        let func = &mut *self.b.func;
        let sigref = func.import_signature(sig);
        let nref = func.declare_imported_user_function(UserExternalName { namespace: 0, index: id.as_u32() });
        func.import_function(ExtFuncData {
            name: ExternalName::user(nref),
            signature: sigref,
            colocated,
            patchable: false,
        })
    }

    fn rt_ref(&mut self, name: &'static str) -> ir::FuncRef {
        if let Some(r) = self.rt_refs.get(name) {
            return *r;
        }
        let s = rtabi::lookup(name);
        let sig = make_sig(self.env.call_conv, s.params, s.ret);
        let r = self.import(self.env.rt[name], sig, false);
        self.rt_refs.insert(name, r);
        r
    }

    fn call_rt(&mut self, name: &'static str, args: &[Value]) -> Option<Value> {
        let r = self.rt_ref(name);
        let c = self.b.ins().call(r, args);
        self.b.inst_results(c).first().copied()
    }

    fn fn_ref(&mut self, fid: Fid) -> ir::FuncRef {
        if let Some(r) = self.fn_refs.get(&fid) {
            return *r;
        }
        let sig = func_sig(self.env.call_conv, &self.env.m.funcs[fid as usize]);
        let r = self.import(self.env.funcs[fid as usize], sig, true);
        self.fn_refs.insert(fid, r);
        r
    }

    fn data_addr(&mut self, id: DataId, cache_key: (bool, u32)) -> Value {
        let cache = if cache_key.0 { &mut self.str_gv } else { &mut self.glob_gv };
        let gv = match cache.get(&cache_key.1) {
            Some(g) => *g,
            None => {
                let func = &mut *self.b.func;
                let nref = func.declare_imported_user_function(UserExternalName { namespace: 1, index: id.as_u32() });
                let paged = !self.env.isa.triple().is_windows_arm();
                let g = func.create_global_value(ir::GlobalValueData::Symbol {
                    name: ExternalName::user(nref),
                    offset: ir::immediates::Imm64::new(0),
                    colocated: paged,
                    tls: false,
                });
                if cache_key.0 {
                    self.str_gv.insert(cache_key.1, g);
                } else {
                    self.glob_gv.insert(cache_key.1, g);
                }
                g
            }
        };
        self.b.ins().symbol_value(types::I64, gv)
    }

    fn global_addr(&mut self, g: GlobalId) -> Value {
        if let Some(abs) = &self.env.abs_globals {
            let a = abs[g as usize] as i64;
            return self.b.ins().iconst(types::I64, a);
        }
        let id = self.env.globals[g as usize];
        self.data_addr(id, (false, g))
    }

    fn to_slot(&mut self, v: Value, m: MTy) -> Value {
        match m {
            MTy::F64 => self.b.ins().bitcast(types::I64, MemFlagsData::new(), v),
            MTy::I8 => self.b.ins().uextend(types::I64, v),
            MTy::I32 => self.b.ins().uextend(types::I64, v),
            _ => v,
        }
    }
    fn from_slot(&mut self, v: Value, m: MTy) -> Value {
        match m {
            MTy::F64 => self.b.ins().bitcast(types::F64, MemFlagsData::new(), v),
            MTy::I8 => self.b.ins().ireduce(types::I8, v),
            MTy::I32 => self.b.ins().ireduce(types::I32, v),
            _ => v,
        }
    }

    fn to_i32(&mut self, x: Value) -> Value {
        let i = self.b.ins().fcvt_to_sint_sat(types::I64, x);
        self.b.ins().ireduce(types::I32, i)
    }

    fn cold_block(&mut self) -> ir::Block {
        let b = self.b.create_block();
        self.b.set_cold_block(b);
        b
    }

    fn retain(&mut self, ptr: Value, nullable: bool) {
        let cont = self.b.create_block();
        if nullable {
            let nb = self.b.create_block();
            self.b.ins().brif(ptr, nb, &[], cont, &[]);
            self.b.switch_to_block(nb);
        }
        let rc = self.b.ins().load(types::I32, TRUSTED, ptr, 0);
        let n = self.b.ins().iadd_imm_s(rc, 1);
        self.b.ins().store(TRUSTED, n, ptr, 0);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }

    fn release(&mut self, ptr: Value, nullable: bool) {
        let cont = self.b.create_block();
        if nullable {
            let nb = self.b.create_block();
            self.b.ins().brif(ptr, nb, &[], cont, &[]);
            self.b.switch_to_block(nb);
        }
        let rc = self.b.ins().load(types::I32, TRUSTED, ptr, 0);
        let n = self.b.ins().iadd_imm_s(rc, -1);
        self.b.ins().store(TRUSTED, n, ptr, 0);
        let free = self.cold_block();
        self.b.ins().brif(n, cont, &[], free, &[]);
        self.b.switch_to_block(free);
        self.call_rt("rt_free", &[ptr]);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }

    fn elem_addr(&mut self, arr: Value, idx_f: Value, byte: bool) -> Value {
        let i = self.b.ins().fcvt_to_sint_sat(types::I64, idx_f);
        let len = self.b.ins().load(types::I64, TRUSTED, arr, 16);
        let oob = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, i, len);
        let ok = self.b.create_block();
        let bad = self.cold_block();
        self.b.ins().brif(oob, bad, &[], ok, &[]);
        self.b.switch_to_block(bad);
        self.call_rt("rt_oob", &[i, len]);
        self.b.ins().trap(TrapCode::unwrap_user(1));
        self.b.switch_to_block(ok);
        let data = self.b.ins().load(types::I64, TRUSTED, arr, 32);
        if byte {
            return self.b.ins().iadd(data, i);
        }
        let off = self.b.ins().ishl_imm_u(i, 3);
        self.b.ins().iadd(data, off)
    }

    fn inst(&mut self, inst: &Inst) {
        match inst {
            Inst::F64(d, x) => {
                let v = self.b.ins().f64const(*x);
                self.set(*d, v);
            }
            Inst::Int(d, x) => {
                let ty = clif_ty(self.mty(*d));
                let v = self.b.ins().iconst(ty, *x);
                self.set(*d, v);
            }
            Inst::Bool(d, x) => {
                let v = self.b.ins().iconst(types::I8, *x as i64);
                self.set(*d, v);
            }
            Inst::Null(d) => {
                let v = self.b.ins().iconst(types::I64, 0);
                self.set(*d, v);
            }
            Inst::Str(d, id) => {
                let a = self.data_addr(self.env.strings[*id as usize], (true, *id));
                self.set(*d, a);
            }
            Inst::FuncAddr(d, fid) => {
                let a = if let Some((base, slots)) = &self.env.fn_table {
                    let addr = (*base + slots[*fid as usize] as usize * 8) as i64;
                    let p = self.b.ins().iconst(types::I64, addr);
                    self.b.ins().load(types::I64, TRUSTED, p, 0)
                } else {
                    let r = if self.env.isa.triple().is_windows_arm() {
                        let sig = func_sig(self.env.call_conv, &self.env.m.funcs[*fid as usize]);
                        self.import(self.env.funcs[*fid as usize], sig, false)
                    } else {
                        self.fn_ref(*fid)
                    };
                    self.b.ins().func_addr(types::I64, r)
                };
                self.set(*d, a);
            }
            Inst::Mov(d, s) => {
                let v = self.val(*s);
                self.set(*d, v);
            }
            Inst::Bin(d, op, a, b2) => {
                let (x, y) = (self.val(*a), self.val(*b2));
                let r = match op {
                    BinOp::Add => self.b.ins().fadd(x, y),
                    BinOp::Sub => self.b.ins().fsub(x, y),
                    BinOp::Mul => self.b.ins().fmul(x, y),
                    BinOp::Div => self.b.ins().fdiv(x, y),
                    BinOp::Min => self.b.ins().fmin(x, y),
                    BinOp::Max => self.b.ins().fmax(x, y),
                    BinOp::Rem => self.call_rt("rt_fmod", &[x, y]).unwrap(),
                    BinOp::Pow => self.call_rt("rt_pow", &[x, y]).unwrap(),
                    BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr | BinOp::UShr => {
                        let (xi, yi) = (self.to_i32(x), self.to_i32(y));
                        match op {
                            BinOp::BitAnd => {
                                let r = self.b.ins().band(xi, yi);
                                self.b.ins().fcvt_from_sint(types::F64, r)
                            }
                            BinOp::BitOr => {
                                let r = self.b.ins().bor(xi, yi);
                                self.b.ins().fcvt_from_sint(types::F64, r)
                            }
                            BinOp::BitXor => {
                                let r = self.b.ins().bxor(xi, yi);
                                self.b.ins().fcvt_from_sint(types::F64, r)
                            }
                            BinOp::Shl => {
                                let r = self.b.ins().ishl(xi, yi);
                                self.b.ins().fcvt_from_sint(types::F64, r)
                            }
                            BinOp::Shr => {
                                let r = self.b.ins().sshr(xi, yi);
                                self.b.ins().fcvt_from_sint(types::F64, r)
                            }
                            _ => {
                                let r = self.b.ins().ushr(xi, yi);
                                let r64 = self.b.ins().uextend(types::I64, r);
                                self.b.ins().fcvt_from_sint(types::F64, r64)
                            }
                        }
                    }
                    BinOp::And => self.b.ins().band(x, y),
                    BinOp::Or => self.b.ins().bor(x, y),
                    BinOp::Xor => self.b.ins().bxor(x, y),
                };
                self.set(*d, r);
            }
            Inst::Un(d, op, a) => {
                let x = self.val(*a);
                let r = match op {
                    UnOp::Neg => self.b.ins().fneg(x),
                    UnOp::Not => self.b.ins().bxor_imm_u(x, 1),
                    UnOp::BitNot => {
                        let i = self.to_i32(x);
                        let r = self.b.ins().bnot(i);
                        self.b.ins().fcvt_from_sint(types::F64, r)
                    }
                    UnOp::Sqrt => self.b.ins().sqrt(x),
                    UnOp::Floor => self.b.ins().floor(x),
                    UnOp::Ceil => self.b.ins().ceil(x),
                    UnOp::Trunc => self.b.ins().trunc(x),
                    UnOp::Abs => self.b.ins().fabs(x),
                };
                self.set(*d, r);
            }
            Inst::Cmp(d, op, a, b2) => {
                let (x, y) = (self.val(*a), self.val(*b2));
                let r = if self.mty(*a) == MTy::F64 {
                    self.b.ins().fcmp(fcc(*op), x, y)
                } else {
                    self.b.ins().icmp(icc(*op), x, y)
                };
                self.set(*d, r);
            }
            Inst::Call(d, fid, args) => {
                let argv: Vec<Value> = args.iter().map(|a| self.val(*a)).collect();
                let call = if let Some((base, slots)) = &self.env.fn_table {
                    let addr = (*base + slots[*fid as usize] as usize * 8) as i64;
                    let p = self.b.ins().iconst(types::I64, addr);
                    let fp = self.b.ins().load(types::I64, TRUSTED, p, 0);
                    let sig = func_sig(self.env.call_conv, &self.env.m.funcs[*fid as usize]);
                    let sr = self.b.import_signature(sig);
                    self.b.ins().call_indirect(sr, fp, &argv)
                } else {
                    let r = self.fn_ref(*fid);
                    self.b.ins().call(r, &argv)
                };
                if let Some(d) = d {
                    let rv = self.b.inst_results(call)[0];
                    self.set(*d, rv);
                }
            }
            Inst::CallInd(d, fp, args, ptys, ret) => {
                let argv: Vec<Value> = args.iter().map(|a| self.val(*a)).collect();
                let fpv = self.val(*fp);
                let sig = make_sig(self.env.call_conv, ptys, *ret);
                let sr = self.b.import_signature(sig);
                let call = self.b.ins().call_indirect(sr, fpv, &argv);
                if let Some(d) = d {
                    let rv = self.b.inst_results(call)[0];
                    self.set(*d, rv);
                }
            }
            Inst::CallRt(d, name, args) => {
                let argv: Vec<Value> = args.iter().map(|a| self.val(*a)).collect();
                let r = self.call_rt(name, &argv);
                if let (Some(d), Some(r)) = (d, r) {
                    self.set(*d, r);
                }
            }
            Inst::Alloc(d, nslots, mask) => {
                let n = self.b.ins().iconst(types::I32, *nslots as i64);
                let m = self.b.ins().iconst(types::I64, *mask as i64);
                let r = self.call_rt("rt_alloc_struct", &[n, m]).unwrap();
                self.set(*d, r);
            }
            Inst::Load(d, p, off) => {
                let ptr = self.val(*p);
                let ty = clif_ty(self.mty(*d));
                let v = self.b.ins().load(ty, TRUSTED, ptr, *off);
                self.set(*d, v);
            }
            Inst::Store(p, off, v) => {
                let (ptr, val) = (self.val(*p), self.val(*v));
                self.b.ins().store(TRUSTED, val, ptr, *off);
            }
            Inst::ArrNew(d, ek, cap) => {
                let k = match ek {
                    ElemKind::Num => 2,
                    ElemKind::Ptr => 3,
                    ElemKind::Byte => 4,
                };
                let kind = self.b.ins().iconst(types::I32, k);
                let c = self.b.ins().iconst(types::I64, *cap as i64);
                let r = self.call_rt("rt_array_new", &[kind, c]).unwrap();
                self.set(*d, r);
            }
            Inst::ArrPush(a, v) => {
                let arr = self.val(*a);
                let m = self.mty(*v);
                let val = self.val(*v);
                let byte = m == MTy::I8;
                let slot = if byte { val } else { self.to_slot(val, m) };
                let rt_slot = if byte { self.b.ins().uextend(types::I64, val) } else { slot };

                let len = self.b.ins().load(types::I64, TRUSTED, arr, 16);
                let cap = self.b.ins().load(types::I64, TRUSTED, arr, 24);
                let full = self.b.ins().icmp(IntCC::Equal, len, cap);
                let slow = self.cold_block();
                let fast = self.b.create_block();
                let cont = self.b.create_block();
                self.b.ins().brif(full, slow, &[], fast, &[]);
                self.b.switch_to_block(slow);
                self.call_rt("rt_array_push", &[arr, rt_slot]);
                self.b.ins().jump(cont, &[]);
                self.b.switch_to_block(fast);
                let data = self.b.ins().load(types::I64, TRUSTED, arr, 32);
                let addr = if byte {
                    self.b.ins().iadd(data, len)
                } else {
                    let off = self.b.ins().ishl_imm_u(len, 3);
                    self.b.ins().iadd(data, off)
                };
                self.b.ins().store(TRUSTED, slot, addr, 0);
                let nl = self.b.ins().iadd_imm_s(len, 1);
                self.b.ins().store(TRUSTED, nl, arr, 16);
                self.b.ins().jump(cont, &[]);
                self.b.switch_to_block(cont);
            }
            Inst::ArrLen(d, a) => {
                let arr = self.val(*a);
                let len = self.b.ins().load(types::I64, TRUSTED, arr, 16);
                let f = self.b.ins().fcvt_from_uint(types::F64, len);
                self.set(*d, f);
            }
            Inst::ArrPop(d, a) => {
                let arr = self.val(*a);
                let r = self.call_rt("rt_array_pop", &[arr]).unwrap();
                let m = self.mty(*d);
                let v = self.from_slot(r, m);
                self.set(*d, v);
            }
            Inst::ArrGet(d, a, i) => {
                let (arr, idx) = (self.val(*a), self.val(*i));
                let addr = self.elem_addr(arr, idx, self.mty(*d) == MTy::I8);
                let ty = clif_ty(self.mty(*d));
                let v = self.b.ins().load(ty, TRUSTED, addr, 0);
                self.set(*d, v);
            }
            Inst::ArrSet(a, i, v) => {
                let (arr, idx, val) = (self.val(*a), self.val(*i), self.val(*v));
                let addr = self.elem_addr(arr, idx, self.mty(*v) == MTy::I8);
                if self.mty(*v) == MTy::Rc {
                    let old = self.b.ins().load(types::I64, TRUSTED, addr, 0);
                    self.b.ins().store(TRUSTED, val, addr, 0);
                    self.release(old, true);
                } else {
                    self.b.ins().store(TRUSTED, val, addr, 0);
                }
            }
            Inst::Retain(v, n) => {
                let p = self.val(*v);
                self.retain(p, *n);
            }
            Inst::Release(v, n) => {
                let p = self.val(*v);
                self.release(p, *n);
            }
            Inst::GlobalLoad(d, g) => {
                let addr = self.global_addr(*g);
                let ty = clif_ty(self.mty(*d));
                let v = self.b.ins().load(ty, TRUSTED, addr, 0);
                self.set(*d, v);
            }
            Inst::GlobalStore(g, v) => {
                let addr = self.global_addr(*g);
                let val = self.val(*v);
                self.b.ins().store(TRUSTED, val, addr, 0);
            }
            Inst::NullCheck(v, msg) => {
                let p = self.val(*v);
                let ok = self.b.create_block();
                let bad = self.cold_block();
                self.b.ins().brif(p, ok, &[], bad, &[]);
                self.b.switch_to_block(bad);
                let s = self.data_addr(self.env.strings[*msg as usize], (true, *msg));
                self.call_rt("rt_throw", &[s]);
                self.b.ins().trap(TrapCode::unwrap_user(1));
                self.b.switch_to_block(ok);
            }
        }
    }

    fn term(&mut self, t: &Term) {
        match t {
            Term::Jump(b) => {
                let blk = self.blocks[*b as usize].unwrap();
                self.b.ins().jump(blk, &[]);
            }
            Term::Br(c, t, f) => {
                let cv = self.val(*c);
                let (bt, bf) = (self.blocks[*t as usize].unwrap(), self.blocks[*f as usize].unwrap());
                self.b.ins().brif(cv, bt, &[], bf, &[]);
            }
            Term::Ret(v) => match v {
                Some(v) => {
                    let x = self.val(*v);
                    self.b.ins().return_(&[x]);
                }
                None => {
                    self.b.ins().return_(&[]);
                }
            },
            Term::Unreachable => {
                self.b.ins().trap(TrapCode::unwrap_user(1));
            }
        }
    }
}
