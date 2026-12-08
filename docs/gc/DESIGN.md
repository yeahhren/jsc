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
