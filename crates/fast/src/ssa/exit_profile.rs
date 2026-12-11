// Ported from JavaScriptCore bytecode/ExitKind.h, bytecode/ExitKind.cpp, bytecode/DFGExitProfile.h and bytecode/DFGExitProfile.cpp, BSD-2-Clause, Copyright Apple Inc.
use overture_air::fx::HashMap;
use std::sync::Mutex;

#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ExitKind {
    ExitKindUnset,
    BadType,
    BadConstantValue,
    BadIdent,
    BadExecutable,
    BadRealm,
    BadCache,
    BadConstantCache,
    BadIndexingType,
    BadTypeInfoFlags,
    BadStringType,
    Overflow,
    NegativeZero,
    NegativeIndex,
    Int52Overflow,
    StoreToHole,
    LoadFromHole,
    OutOfBounds,
    InadequateCoverage,
    ArgumentsEscaped,
    ExoticObjectMode,
    VarargsOverflow,
    TDZFailure,
    HoistingFailed,
    Uncountable,
    UncountableInvalidation,
    WatchdogTimerFired,
    DebuggerEvent,
    ExceptionCheck,
    WillThrowOutOfMemoryError,
    GenericUnwind,
    UnexpectedResizableArrayBufferView,
    SparseIndex,
}

impl ExitKind {
    pub fn from_u8(v: u8) -> ExitKind {
        if v <= ExitKind::SparseIndex as u8 {
            unsafe { std::mem::transmute::<u8, ExitKind>(v) }
        } else {
            ExitKind::Uncountable
        }
    }
}

pub fn exit_kind_may_jettison(kind: ExitKind) -> bool {
    !matches!(kind, ExitKind::ExceptionCheck | ExitKind::GenericUnwind)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ExitingJitType {
    ExitFromAnything,
    ExitFromDfg,
    ExitFromFtl,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ExitingInlineKind {
    ExitFromAnyInlineKind,
    ExitFromNotInlined,
    ExitFromInlined,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FrequentExitSite {
    bytecode_index: u32,
    kind: ExitKind,
    jit_type: ExitingJitType,
    inline_kind: ExitingInlineKind,
}

impl FrequentExitSite {
    pub fn new(bytecode_index: u32, kind: ExitKind, jit_type: ExitingJitType, inline_kind: ExitingInlineKind) -> FrequentExitSite {
        let bytecode_index = if kind == ExitKind::ArgumentsEscaped { 0 } else { bytecode_index };
        FrequentExitSite { bytecode_index, kind, jit_type, inline_kind }
    }

    pub fn at(bytecode_index: u32, kind: ExitKind) -> FrequentExitSite {
        FrequentExitSite::new(bytecode_index, kind, ExitingJitType::ExitFromAnything, ExitingInlineKind::ExitFromAnyInlineKind)
    }

    pub fn of_kind(kind: ExitKind) -> FrequentExitSite {
        FrequentExitSite::at(0, kind)
    }

    pub fn subsumes(&self, other: &FrequentExitSite) -> bool {
        if self.bytecode_index != other.bytecode_index {
            return false;
        }
        if self.kind != other.kind {
            return false;
        }
        if self.jit_type != ExitingJitType::ExitFromAnything && self.jit_type != other.jit_type {
            return false;
        }
        if self.inline_kind != ExitingInlineKind::ExitFromAnyInlineKind && self.inline_kind != other.inline_kind {
            return false;
        }
        true
    }

    pub fn bytecode_index(&self) -> u32 {
        self.bytecode_index
    }

    pub fn kind(&self) -> ExitKind {
        self.kind
    }

    pub fn jit_type(&self) -> ExitingJitType {
        self.jit_type
    }

    pub fn inline_kind(&self) -> ExitingInlineKind {
        self.inline_kind
    }
}

#[derive(Default, Clone)]
pub struct ExitProfile {
    frequent_exit_sites: Option<Vec<FrequentExitSite>>,
}

static PROFILES: Mutex<Option<HashMap<usize, ExitProfile>>> = Mutex::new(None);

impl ExitProfile {
    pub fn add(owner: usize, site: FrequentExitSite) -> bool {
        assert!(site.jit_type() != ExitingJitType::ExitFromAnything);
        assert!(site.inline_kind() != ExitingInlineKind::ExitFromAnyInlineKind);
        let mut g = PROFILES.lock().unwrap_or_else(|e| e.into_inner());
        let profile = g.get_or_insert_with(HashMap::default).entry(owner).or_default();
        if overture_base::log::enabled(overture_base::log::Level::Debug, "ssa") {
            overture_base::log::debug("ssa", format_args!("exit profile {owner:#x}: adding exit site {}: {:?}", site.bytecode_index, site.kind));
        }
        let Some(sites) = profile.frequent_exit_sites.as_mut() else {
            profile.frequent_exit_sites = Some(vec![site]);
            return true;
        };
        if sites.contains(&site) {
            return false;
        }
        sites.push(site);
        true
    }

    pub fn exit_sites_for(&self, bytecode_index: u32) -> Vec<FrequentExitSite> {
        let Some(sites) = &self.frequent_exit_sites else { return Vec::new() };
        sites.iter().filter(|s| s.bytecode_index == bytecode_index).copied().collect()
    }

    pub fn has_exit_site(&self, site: &FrequentExitSite) -> bool {
        let Some(sites) = &self.frequent_exit_sites else { return false };
        sites.iter().rev().any(|s| site.subsumes(s))
    }
}

#[derive(Default, Clone)]
pub struct QueryableExitProfile {
    frequent_exit_sites: overture_air::fx::HashSet<FrequentExitSite>,
    by_index: HashMap<u32, Vec<ExitKind>>,
}

impl QueryableExitProfile {
    pub fn initialize(owner: usize) -> QueryableExitProfile {
        let mut q = QueryableExitProfile::default();
        let g = PROFILES.lock().unwrap_or_else(|e| e.into_inner());
        let Some(profile) = g.as_ref().and_then(|m| m.get(&owner)) else { return q };
        let Some(sites) = &profile.frequent_exit_sites else { return q };
        for s in sites {
            q.frequent_exit_sites.insert(*s);
            q.by_index.entry(s.bytecode_index).or_default().push(s.kind);
        }
        q
    }

    pub fn has_exit_site(&self, site: FrequentExitSite) -> bool {
        if site.jit_type != ExitingJitType::ExitFromAnything {
            return self.frequent_exit_sites.contains(&site);
        }
        for jit_type in [ExitingJitType::ExitFromDfg, ExitingJitType::ExitFromFtl] {
            for inline_kind in [ExitingInlineKind::ExitFromNotInlined, ExitingInlineKind::ExitFromInlined] {
                let s = FrequentExitSite::new(site.bytecode_index, site.kind, jit_type, inline_kind);
                if site.subsumes(&s) && self.frequent_exit_sites.contains(&s) {
                    return true;
                }
            }
        }
        false
    }

    pub fn has_exit_site_at(&self, bytecode_index: u32, kind: ExitKind) -> bool {
        self.has_exit_site(FrequentExitSite::at(bytecode_index, kind))
    }

    pub fn has_any_exit_site_at(&self, bytecode_index: u32, except: &[ExitKind]) -> bool {
        self.by_index.get(&bytecode_index).is_some_and(|ks| ks.iter().any(|k| !except.contains(k)))
    }

    pub fn pcs(&self, except: &[ExitKind]) -> Vec<u32> {
        let mut v: Vec<u32> = self.by_index.iter().filter(|(_, ks)| ks.iter().any(|k| !except.contains(k))).map(|(p, _)| *p).collect();
        v.sort_unstable();
        v
    }

    pub fn is_empty(&self) -> bool {
        self.frequent_exit_sites.is_empty()
    }
}
