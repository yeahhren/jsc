use crate::effects::Effects;
use crate::lower_to_air::value_for_origin;
use crate::opcode::Opcode;
use crate::procedure::Procedure;
use crate::types::Type;
use crate::value_rep::ValueRepKind;
use overture_air::inst::Origin as AirOrigin;
use overture_air::procedure::{ProcPolicy, Procedure as AirProcedure, Type as AirType};

pub struct B3AirProcedure {
    proc: *const Procedure,
    policy: ProcPolicy,
}

impl B3AirProcedure {
    pub fn new(proc: &Procedure) -> Self {
        B3AirProcedure { proc: proc as *const Procedure, policy: ProcPolicy::default() }
    }

    fn proc(&self) -> &Procedure {
        unsafe { &*self.proc }
    }

    fn opcode_at(&self, origin: AirOrigin) -> Option<Opcode> {
        value_for_origin(origin).map(|v| self.proc().opcode(v))
    }
}

pub fn air_type(ty: Type) -> AirType {
    match ty {
        Type::Void => AirType::VOID,
        Type::Int32 => AirType::INT32,
        Type::Int64 => AirType::INT64,
        Type::Float => AirType::FLOAT,
        Type::Double => AirType::DOUBLE,
        Type::V128 => AirType::V128,
        Type::Tuple(i) => AirType::tuple_from_index(i),
    }
}

impl AirProcedure for B3AirProcedure {
    fn policy(&self) -> &ProcPolicy {
        &self.policy
    }

    fn is_patchpoint(&self, origin: AirOrigin) -> bool {
        self.opcode_at(origin) == Some(Opcode::Patchpoint)
    }

    fn is_rematerializable_patch(&self, patch: AirOrigin) -> bool {
        let Some(v) = value_for_origin(patch) else {
            return false;
        };
        let value = self.proc().value(v);
        if value.opcode() != Opcode::Patchpoint || value.num_children() != 0 {
            return false;
        }
        let Some(sm) = value.stackmap() else {
            return false;
        };
        let Some(p) = sm.patchpoint.as_ref() else {
            return false;
        };
        p.rematerializable
            && p.effects == Effects::none()
            && p.result_constraints.len() == 1
            && p.result_constraints[0].kind() == ValueRepKind::SomeRegister
            && p.num_gp_scratch_registers == 0
            && p.num_fp_scratch_registers == 0
            && p.late_clobbered_on_successor.iter().all(|set| set.is_empty())
            && sm.early_clobbered.is_empty()
            && sm.late_clobbered.is_empty()
            && !sm.is_suspension
            && !sm.needs_frame_record
    }

    fn is_ccall_value(&self, origin: AirOrigin) -> bool {
        self.opcode_at(origin) == Some(Opcode::CCall)
    }

    fn value_type(&self, value: AirOrigin) -> AirType {
        value_for_origin(value).map_or(AirType::VOID, |v| air_type(self.proc().ty(v)))
    }

    fn num_children(&self, value: AirOrigin) -> usize {
        value_for_origin(value).map_or(0, |v| self.proc().value(v).num_children())
    }

    fn child_type(&self, value: AirOrigin, index: usize) -> AirType {
        value_for_origin(value).map_or(AirType::VOID, |v| air_type(self.proc().ty(self.proc().child(v, index))))
    }

    fn type_at_offset(&self, tuple: AirType, index: usize) -> AirType {
        if !tuple.is_tuple() {
            return tuple;
        }
        air_type(self.proc().tuple_for_type(Type::Tuple(tuple.tuple_index()))[index])
    }

    fn result_count(&self, ty: AirType) -> usize {
        if ty.is_tuple() {
            self.proc().tuple_for_type(Type::Tuple(ty.tuple_index())).len()
        } else if ty == AirType::VOID {
            0
        } else {
            1
        }
    }
}
