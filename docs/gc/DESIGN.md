# GC v2: precise, handle-indirected, concurrent mark + incremental evacuation

Status: design + staged implementation on branch feat/gc. No builds until all stages are written.

## Why
Measured (arrays push3M x20): OS write-watch region costs ~40% (598 ms vs 371 ms, bun 264). Bump allocation, no
zero-on-free, small cache-hot young space, and no OS write-watch are required. The old collector is conservative and
non-moving; it needs write-watch as its only barrier.

## Facts about the engine (audit input)
- Only `Obj` forms a traced graph. `JsStr`, `Rc<BigInt>`, `Symbol` are refcounted leaves (no GC refs inside).
- 74 struct/enum types hold `Obj`/`Value`/`Env` directly. Opaque holders: `Class::Host(Box<dyn Any>)` (44 sites),
  `NativeFn = Rc<dyn Fn>` / `NativeHandler` / `Job` / `Continuation` closures (~30 ctor sites), thread_locals.
- `Env` is `Rc<RefCell<EnvData>>`: env<->closure cycles are only reclaimed because the GC heap is conservative.
- The mutator is a single engine thread. Everything it holds raw is on its stack/registers at any GC entry.

## Architecture
1. **Managed cells**: `ObjBox` (JS objects) and `EnvBox` (scopes). 16 B header: kind/size, color, pinned, forwarded, handle.
2. **Handle table**: `Obj` = tagged u32 index (T_OBJ<<48 | idx). `table[idx]` = cell address (+flags). Moving a cell only
   rewrites its table entry, so holders (Vec, HashMap, closures, JIT constants) never need fix-up. JIT deref = one extra
   L1 load, memoized per local like the existing object memo.
3. **Allocation**: bump pointer in 256 KB regions (TLAB for the engine thread), objects born black while marking, no
   zeroing on free (regions zeroed in bulk when recycled), young regions few MB and recycled hot.
4. **Marking**: concurrent tri-colour on a background thread over *precise* `Trace`. Dijkstra insertion barrier
   `gc::shade(v)` on every store of a Value/Obj into managed memory (flag test when idle). Final short pause rescans
   roots (stack, registers, pins) and drains.
5. **Evacuation**: after mark, sparse regions are evacuated by the mutator in slices (<=100 us) at safepoints (alloc
   slow path, loop tick). Each slice first conservatively scans the stack: raw cell pointers found there pin their cell
   (not moved). Moved cells get a table-entry update and self-pointers fixed (`relocate`). Old region memory reclaimed
   after the slice. No mutator/relocator race: the relocator runs on the mutator thread.
6. **Opaque memory** (Vec buffers, HashMap, Box) is plain mimalloc, never scanned. Everything it can hold that is a GC
   ref MUST be reachable through a `Trace` impl of its managed owner. Host payloads implement `HostData::trace`;
   native closures capture refs only through `Captures` (traced Vec<Value>).
7. **Verification mode** (`JSC_GC_VERIFY=1`): after each cycle a conservative scan of the whole opaque heap and stacks
   lists any handle-looking word whose object the precise trace did not mark => names the unaudited holder.
   A second STW re-mark compares against the concurrent result => finds missing barriers.

## Stages
- S0 audit inventory (this doc + docs/gc/AUDIT.md)
- S1 `Trace` trait + impls for every holder; `HostData`; `Captures`; verifier hooks (no behaviour change)
- S2 handle table; `ObjRef` becomes index; ObjBox/EnvBox allocation API; `Env` managed
- S3 new heap: regions, bump alloc, start/mark bitmaps, headers
- S4 marker thread + barrier (`shade`) in runtime containers and JIT stores
- S5 evacuation slices + stack pinning + relocate hooks
- S6 JIT: handle deref in emitter (mask_ptr funnels), barrier on inline stores, remove write-watch dependencies
- S7 delete old gc/{heap,mark,marker,sys write-watch}; env knobs; docs

## Invariants
- A raw `&ObjBox` is valid only until the next GC safepoint on this thread unless pinned by being on the stack.
- No GC ref may live in memory not reachable by Trace (verifier enforces).
- Every store of a Value/Obj into managed memory that outlives the statement goes through a barriered setter.

## Revisions after the S1 audit (authoritative where they differ from above)
- **Marking is incremental on the mutator, not on a second thread.** Object payloads are Rust `Vec`s that the mutator
  reallocates and `Rc` leaves with non-atomic counts. A second thread tracing them is a data race; finalising dead
  cells (dropping `Rc`s) off-thread corrupts refcounts. Incremental slices on the single mutator thread (<=100 us each,
  Dijkstra insertion barrier) have no such race. A background thread is used only for work that touches no live data:
  zeroing and decommitting freed regions, building free handle lists.
- **Roots are exact for the object graph, conservative only for native-stack temporaries.** Vm fields, jobs, timers,
  modules, host data and captures are traced exactly (`gc/roots.rs`, `HostData::trace`, `gc/capture.rs`). Builtins hold
  `Vec<Value>` temporaries across calls into JS; auditing every such local is not tractable, so the root scan also walks
  the native stack and, for any word that points into a live opaque allocation (the engine allocator knows block
  bounds), scans that block for handle words. Heap-resident holders (anything reachable from a managed cell) must still
  be reachable through `Trace`; the verifier enforces it.
- **Young generation is copied, old generation is marked incrementally and evacuated by region.** Because `Obj` is a
  handle index, a move rewrites one table entry and holders never change. Cells whose raw address is on the stack pin
  their whole region (region is promoted in place).
- **Native-closure and job captures cannot be forgotten**: `gc::capture::{job, handler, continuation}` and
  `native_fn_rooted` take the captured state as a `Trace` value that the closure receives by reference.

## Compressed references (default, not optional)
`Obj`/`Env` payload is a 32-bit handle index (max 2^27 live cells, table is 1 GiB virtual). The cell address is only in the
handle table, so the managed heap is not limited by 32-bit addressing and moving a cell never touches a holder. The word is
kept NaN-boxed/tagged (T_OBJ/T_ENV in the top 16 bits) in registers, stack and `Value` so the stack scan can recognise it;
containers that only ever hold objects may store the bare `u32` (`ObjRef::idx`).
