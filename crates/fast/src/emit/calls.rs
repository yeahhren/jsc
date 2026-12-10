use super::{Emitter, TRUSTED};
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{self, types, InstBuilder, Value};
use overture_engine::call_link::{LINK_SLOTS, LS_HITS, LS_SIZE, LT_MODE, LT_SLOTS};
use overture_engine::fast::{CC_LINK, CC_MONO, FC_CTOR, FC_FAST, FC_NUM, FC_PARAMS, FK_CLOSURE, FK_CODE, FK_ENV, FK_REALM, VM_REALM};

#[derive(Clone, Copy)]
pub(super) struct Target {
    pub code: Value,
    pub env: Value,
    pub ff: Value,
    pub nf: Option<(Value, Value)>,
}

impl<'a, 'b> Emitter<'a, 'b> {
    pub(super) fn can_link(&self) -> bool {
        self.layout.is_some_and(|l| l.fn_box != 0) && overture_base::options().opt_call_link
    }

    pub(super) fn closure_kind(&mut self, payload: Value, miss: ir::Block) -> Value {
        let l = self.layout.unwrap();
        let o = self.obj_ptr(payload);
        let ct = self.b.ins().load(types::I8, TRUSTED, o, l.fn_cls as i32);
        let isfn = self.b.ins().icmp_imm(IntCC::Equal, ct, l.fn_tag as i64);
        let c1 = self.blk();
        self.br(isfn, c1, miss);
        self.b.switch_to_block(c1);
        let kt = self.b.ins().load(types::I64, TRUSTED, o, l.fn_box as i32);
        let k = self.b.ins().band_imm(kt, -2);
        let d = self.b.ins().load(types::I8, TRUSTED, k, 0);
        let isc = self.b.ins().icmp_imm(IntCC::Equal, d, FK_CLOSURE);
        let c2 = self.blk();
        self.br(isc, c2, miss);
        self.b.switch_to_block(c2);
        k
    }

    pub(super) fn closure_code(&mut self, k: Value) -> Value {
        let l = self.layout.unwrap();
        let rc = self.b.ins().load(types::I64, TRUSTED, k, FK_CODE);
        self.b.ins().iadd_imm_s(rc, l.rc_val as i64)
    }

    pub(super) fn closure_target(&mut self, payload: Value, miss: ir::Block, with_nf: bool) -> Target {
        let k = self.closure_kind(payload, miss);
        let vm = self.vm;
        let realm = self.b.ins().load(types::I32, TRUSTED, k, FK_REALM);
        let vr = self.b.ins().load(types::I32, TRUSTED, vm, VM_REALM);
        let sr = self.b.ins().icmp(IntCC::Equal, realm, vr);
        let code = self.closure_code(k);
        let ff = self.b.ins().load(types::I64, TRUSTED, code, FC_FAST);
        let ctor = self.b.ins().load(types::I8, TRUSTED, code, FC_CTOR);
        let has = self.b.ins().icmp_imm(IntCC::NotEqual, ff, 0);
        let plain = self.b.ins().icmp_imm(IntCC::Equal, ctor, 0);
        let c1 = self.b.ins().band(sr, has);
        let ok = self.b.ins().band(c1, plain);
        let c3 = self.blk();
        self.br(ok, c3, miss);
        self.b.switch_to_block(c3);
        let env = self.b.ins().iadd_imm_s(k, FK_ENV as i64);
        let nf = if with_nf {
            let nf = self.b.ins().load(types::I64, TRUSTED, code, FC_NUM);
            let nar = self.b.ins().load(types::I32, TRUSTED, code, FC_PARAMS);
            Some((nf, nar))
        } else {
            None
        };
        Target { code, env, ff, nf }
    }

    pub(super) fn guard_call_link(&mut self, a: Value, want: usize, miss: ir::Block) -> (Value, Value) {
        let tag = self.load_tag(a);
        let isobj = self.tag_cmp(tag, 7);
        let c0 = self.blk();
        self.br(isobj, c0, miss);
        self.b.switch_to_block(c0);
        let payload = self.load_word(a);
        let k = self.closure_kind(payload, miss);
        let code = self.closure_code(k);
        let same = self.b.ins().icmp_imm(IntCC::Equal, code, want as i64);
        let vm = self.vm;
        let realm = self.b.ins().load(types::I32, TRUSTED, k, FK_REALM);
        let vr = self.b.ins().load(types::I32, TRUSTED, vm, VM_REALM);
        let sr = self.b.ins().icmp(IntCC::Equal, realm, vr);
        let ok = self.b.ins().band(same, sr);
        let c1 = self.blk();
        self.br(ok, c1, miss);
        self.b.switch_to_block(c1);
        let env = self.b.ins().iadd_imm_s(k, FK_ENV as i64);
        (env, payload)
    }

    pub(super) fn count_mono(&mut self, cache: Value) {
        let n = self.b.ins().load(types::I32, TRUSTED, cache, CC_MONO);
        let n = self.b.ins().iadd_imm_s(n, 1);
        self.b.ins().store(TRUSTED, n, cache, CC_MONO);
    }

    pub(super) fn count_edge(&mut self, cache: Value, code: Value, callee: Value) {
        let done = self.blk();
        let note = {
            self.cold_on();
            let b = self.blk();
            self.cold_off();
            b
        };
        let t = self.b.ins().load(types::I64, TRUSTED, cache, CC_LINK);
        let scan = self.blk();
        self.b.ins().brif(t, scan, &[], note, &[]);
        self.b.switch_to_block(scan);
        let mode = self.b.ins().load(types::I32, TRUSTED, t, LT_MODE);
        let mut next = self.blk();
        self.b.ins().brif(mode, done, &[], next, &[]);
        for i in 0..LINK_SLOTS as i32 {
            self.b.switch_to_block(next);
            let at = LT_SLOTS + i * LS_SIZE;
            let sc = self.b.ins().load(types::I64, TRUSTED, t, at);
            let eq = self.b.ins().icmp(IntCC::Equal, sc, code);
            let hit = self.blk();
            next = if i + 1 < LINK_SLOTS as i32 { self.blk() } else { note };
            self.b.ins().brif(eq, hit, &[], next, &[]);
            self.b.switch_to_block(hit);
            let h = self.b.ins().load(types::I32, TRUSTED, t, at + LS_HITS);
            let h = self.b.ins().iadd_imm_s(h, 1);
            self.b.ins().store(TRUSTED, h, t, at + LS_HITS);
            self.b.ins().jump(done, &[]);
        }
        self.b.switch_to_block(note);
        self.cold_on();
        self.call("ov_f_link_note", &[cache, callee]);
        self.b.ins().jump(done, &[]);
        self.cold_off();
        self.b.switch_to_block(done);
    }

    pub(super) fn target_block(&mut self, with_nf: bool) -> ir::Block {
        let go = self.blk();
        for _ in 0..3 {
            self.b.append_block_param(go, types::I64);
        }
        if with_nf {
            self.b.append_block_param(go, types::I64);
            self.b.append_block_param(go, types::I32);
        }
        go
    }

    pub(super) fn jump_target(&mut self, go: ir::Block, t: Target) {
        let mut args: Vec<ir::BlockArg> = vec![t.code.into(), t.env.into(), t.ff.into()];
        if let Some((nf, nar)) = t.nf {
            args.push(nf.into());
            args.push(nar.into());
        }
        self.b.ins().jump(go, &args);
    }

    pub(super) fn target_params(&mut self, go: ir::Block) -> Target {
        let p = self.b.block_params(go).to_vec();
        Target { code: p[0], env: p[1], ff: p[2], nf: if p.len() > 3 { Some((p[3], p[4])) } else { None } }
    }
}
