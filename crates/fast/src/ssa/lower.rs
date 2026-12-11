use crate::plan::Plan;
use crate::ssa::ir::*;
use overture_air::fx::HashMap;

pub fn intr_known(fb: &crate::Feedback, argc: u32, site: u64) -> Option<i64> {
    if site == 0 || !(argc == 1 || argc == 2) {
        return None;
    }
    let id = fb.call(site as usize).intr as i64;
    let ok1 = [1, 2, 3, 4, 5, 8, 9, 10, 11, 12, 16, 17, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55];
    let ok2 = [6, 7, 13, 14, 15, 60];
    if (argc == 1 && ok1.contains(&id)) || (argc == 2 && ok2.contains(&id)) {
        Some(id)
    } else {
        None
    }
}

pub static FORCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub struct Layout {
    pub mem_of: Vec<Option<usize>>,
    pub nmem: usize,
    pub xfer_of: Vec<Option<usize>>,
    pub nxfer: usize,
    pub max_depth: usize,
    pub remap: Option<(HashMap<usize, usize>, HashMap<usize, usize>)>,
}

impl Layout {
    pub fn new(plan: &Plan) -> Layout {
        let n = plan.locals.len();
        let mut mem_of = vec![None; n];
        let mut xfer_of = vec![None; n];
        let (mut nmem, mut nxfer) = (0, 0);
        for i in 0..n {
            if plan.num_class[i] {
                xfer_of[i] = Some(nxfer);
                nxfer += 1;
            } else if !plan.env_mode {
                mem_of[i] = Some(nmem);
                nmem += 1;
            }
        }
        Layout { mem_of, nmem, xfer_of, nxfer, max_depth: plan.max_depth, remap: None }
    }
}

pub fn shape_count(mono: Option<crate::IcSnap>, poly: Option<&crate::PolySnap>) -> usize {
    let mut seen = overture_air::fx::HashSet::default();
    if let Some(c) = mono.filter(|c| c.shape != 0 && c.kind != 0) {
        seen.insert((c.shape, 0));
    }
    if let Some(p) = poly {
        if p.mega {
            return usize::MAX;
        }
        for e in &p.ents {
            seen.insert((e.shape, if e.depth == 0 { 0 } else { e.p1 }));
        }
    }
    seen.len()
}

pub(crate) fn exit_kind_of(k: &Kind) -> crate::ssa::exit_profile::ExitKind {
    use crate::ssa::exit_profile::ExitKind as E;
    match k {
        Kind::CheckInt | Kind::NumBinop(_) => E::Overflow,
        Kind::CheckShape { .. } | Kind::PutByOffset { .. } | Kind::LoadGlobal { .. } | Kind::CheckGuard(..) => E::BadCache,
        Kind::CheckCallee(_) => E::BadConstantValue,
        Kind::CheckNotEmpty => E::TDZFailure,
        Kind::GetLength => E::BadIndexingType,
        Kind::LoadElem | Kind::LoadElemObj => E::OutOfBounds,
        _ => E::BadType,
    }
}
