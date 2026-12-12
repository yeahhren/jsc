// Ported from JavaScriptCore b3/B3Limits.h, BSD-2-Clause, Copyright Oven, Inc.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LimitPurpose {
    CompileTime,
    CodeSize,
    RegisterPressure,
    SpeculatedWork,
    Memory,
}

macro_rules! for_each_b3_limit {
    ($($name:ident, $value:expr, $purpose:ident, $degrades:expr;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        #[repr(u8)]
        pub enum Limit {
            $($name,)*
        }

        pub const NUMBER_OF_LIMITS: usize = [$(Limit::$name,)*].len();

        pub const fn default_value_of(limit: Limit) -> u64 {
            match limit {
                $(Limit::$name => $value,)*
            }
        }

        pub const fn purpose_of(limit: Limit) -> LimitPurpose {
            match limit {
                $(Limit::$name => LimitPurpose::$purpose,)*
            }
        }

        pub const fn degrades_to(limit: Limit) -> &'static str {
            match limit {
                $(Limit::$name => $degrades,)*
            }
        }

        pub const fn name_of(limit: Limit) -> &'static str {
            match limit {
                $(Limit::$name => stringify!($name),)*
            }
        }

        pub const ALL_LIMITS: [Limit; NUMBER_OF_LIMITS] = [$(Limit::$name,)*];
    };
}

for_each_b3_limit! {
    MaxClonedValuesPerLoopVersion, 48, CodeSize, "the loop is not versioned";
    MaxValuesPerHotRegion, 96, CompileTime, "the loop is not versioned";
    MaxClonedValuesPerUnswitchedLoop, 64, CodeSize, "the branch is not unswitched";
    MaxClonedValuesPerExcursion, 128, CodeSize, "the remaining rare blocks are not copied, and their edges leave the fast loop";
    MaxBlocksScannedBeforeLoop, 4, CompileTime, "values computed farther above the loop are not reused";
    MaxValuesScannedForExecutedLoad, 512, CompileTime, "the load counts as not executed";
    MaxSourcesOfLoopTest, 16, CompileTime, "the test counts as loop-variant";
    MaxRangeCheckBoundsPerLoop, 4, CodeSize, "further range checks stay in the loop";
    MaxCopiedValuesPerRotatedLoop, 12, CodeSize, "the loop is not rotated";
    MaxRareBlocksPerRotatedLoop, 8, CompileTime, "the loop is not rotated";
    MaxValuesPerUnrolledLoop, 96, CodeSize, "fewer turns of the loop are written out, or none";
    MaxThreadedTestCopyCost, 8, CodeSize, "the threaded path ends at the block";
    MaxThreadedPathCost, 16, CodeSize, "the threaded path ends at the block";
    MaxBlocksOnThreadedPath, 8, CodeSize, "the threaded path ends at the block";
    MaxTailsCrossedByCopiedValues, 128, CodeSize, "the block is not copied";
    MaxThreadedTestDepth, 8, CompileTime, "the test is undecided";
    MaxPredecessorsForConditionQueries, 8, CompileTime, "the test is undecided";
    MaxConditionQueriesPerBlock, 32, CompileTime, "the remaining dominating conditions are not asked";
    MaxSelectNestingDepth, 1, SpeculatedWork, "the branch is not converted to a select";
    MaxSpeculatedValuesPerSelect, 4, SpeculatedWork, "the branch is not converted to a select";
    MaxSelectsPerJoin, 3, SpeculatedWork, "the branch is not converted to a select";
    MaxValuesSearchedForDominatingLoad, 16, CompileTime, "the branch is not converted to a select";
    MaxLoopsLeftBySinking, 8, CompileTime, "the value is not sunk";
    MaxHoistedLoadsPerLoop, 8, RegisterPressure, "the load stays in the loop";
    MaxRecordedWritesPerMemoryState, 256, CompileTime, "the state starts a new epoch";
    MaxLivenessStepsPerBlock, 48, CompileTime, "the dense liveness runs, with the same result";
    MaxLinearDominatorSteps, 32, CompileTime, "jump pointers are built, with the same result";
    MaxPathConstantsScanned, 32, CompileTime, "an index is built, with the same result";
    MaxBlocksPerPlacedConstant, 8192, CompileTime, "each stretch of blocks gets a copy of the constant";
    MaxRangeAnalysisDepth, 5, CompileTime, "the range is top";
    MaxLeavesToRebalance, 32, CompileTime, "the expression tree is not rebalanced";
    MaxBitTestTargets, 3, CodeSize, "the cases are lowered as a binary search";
    MaxCompareChainSearchSize, 16, CompileTime, "the condition is not selected as a compare chain";
    MaxSlotsForDenseInterference, 8192, Memory, "the sparse interference graph is built, with the same result";
    MaxBoundaryIndicesPerInst, 32, Memory, "a Tmp or a spill slot counts as live in the blocks that lie between those where it is live";
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LimitValues {
    values: [u64; NUMBER_OF_LIMITS],
}

impl Default for LimitValues {
    fn default() -> LimitValues {
        LimitValues::new()
    }
}

impl LimitValues {
    pub const fn new() -> LimitValues {
        let mut values = [0u64; NUMBER_OF_LIMITS];
        let mut i = 0;
        while i < NUMBER_OF_LIMITS {
            values[i] = default_value_of(ALL_LIMITS[i]);
            i += 1;
        }
        LimitValues { values }
    }
    pub const fn get(&self, limit: Limit) -> u64 {
        self.values[limit as usize]
    }
    pub fn set(&mut self, limit: Limit, value: u64) {
        self.values[limit as usize] = value;
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LimitHit {
    pub count: u32,
    pub first_origin: crate::origin::Origin,
}

pub mod limits {
    pub const MAX_COUNTED_LOOP_STEP: i64 = 1 << 16;
    pub const MAX_RANGE_CHECK_OFFSET: i64 = 1 << 16;
    pub const MAX_LOOP_BOUND_FOR_RANGE_CHECKS: i64 = 1 << 62;
    pub const MAX_TURNS_WITHOUT_POLL: i64 = 1 << 20;
    pub const MAX_VALUES_PER_TURN_COPIED_WHERE_LOOP_RUNS_RARELY: u32 = 12;
    pub const FREQUENCY_LOST_TO_BRANCHES_IN_FRONT_OF_LOOP: f64 = 4.0;
    pub const MAX_TERMS_PER_INVARIANT_SUM: u32 = 4;
    pub const MAX_STRIDED_RANGE_CHECKS_PER_LOOP: u32 = 4;
    pub const MAX_REDUCED_INDICES_PER_LOOP: u32 = 16;
    pub const MIN_PAGE_SIZE: i64 = 4096;
    pub const MIN_HOISTED_VALUES_PER_LOOP_VERSION: u32 = 2;
    pub const MIN_TURNS_PER_UNROLLED_LOOP: u32 = 4;
    pub const MAX_TURNS_PER_UNROLLED_LOOP: u32 = 8;
    pub const MAX_BLOCKS_BESIDE_TEST_OF_UNROLLED_LOOP: u32 = 4;
    pub const MAX_DEPTH_OF_ADDRESS_IN_UNROLLED_LOOP: u32 = 6;
    pub const MIN_CASES_FOR_BIT_TESTS: u32 = 4;
    pub const MAX_COMPARE_CHAIN_SIZE: u32 = 4;
    pub const MAX_VALUES_BESIDE_SECOND_TEST_OF_INTERVAL: u32 = 4;
    pub const MAX_VALUES_IN_PLACE_OF_BRANCH_WITH_UNLIKELY_SIDE: u32 = 1;
    pub const BLOCKS_PER_CONSTANT_STRETCH: u32 = 1024;
    pub const MIN_CASES_TO_GROW_SWITCH_IN_PLACE: u32 = 128;
    pub const MIN_PREDECESSORS_FOR_INDEXED_LIST: u32 = 64;
    pub const MAX_SIZE_TO_BUBBLE_SORT: u32 = 16;
}
