# Overture standard library

Modules under `overture/*` are plain JavaScript linked into a program only when it imports them, so unused modules cost nothing. They depend on nothing but `node:*` built-ins and run on any engine tier.

```ts
import { limit, retry } from "overture/async";
import { s } from "overture/schema";
```

| Module | What it gives you |
| --- | --- |
| `overture/async` | `sleep`, `deferred`, `timeout`, `Semaphore`, `Mutex`, `limit`, `map`/`filter` with concurrency, `retry` with backoff and jitter, `debounce`, `throttle`, `memoize`, `Channel`, `Queue`, `settle`, `batch` |
| `overture/cache` | `LRUCache` with TTL, weighted size limits, eviction callbacks and de-duplicated `fetch(key, loader)` |
| `overture/schema` | Validation schemas (`s.object`, `s.string().email()`, unions, tuples, records, defaults, `refine`, `transform`) with path-aware issues |
| `overture/signals` | `signal`, `computed`, `effect`, `batch`, `untracked`, `store` |
| `overture/router` | Fetch-style `Router` with params, wildcards, middleware, `cors`, `logger`, `json`/`html`/`redirect`, `serve` |
| `overture/log` | Structured logger: levels, child loggers, JSON or colored pretty output |
| `overture/cli` | `parseArgs`, `help`, `table`, `progress`, `spinner`, `ask`, `confirm` |
| `overture/color` | `Color` parsing and manipulation (hex, rgb, hsl, mix, contrast), chainable ANSI `style` |
| `overture/markdown` | Markdown to HTML (tables, task lists, fenced code, references) with URL sanitising, plus `toc` |
| `overture/template` | Mustache-style templates with sections, partials and custom delimiters |
| `overture/diff` | Line, word and character diffs, unified patches and `applyPatch` |
| `overture/csv` | RFC 4180 `parse` and `stringify` |
| `overture/kv` | Durable JSON key-value store with TTL and atomic writes |
| `overture/id` | `nanoid`, `ulid`, `uuidv4`, `uuidv7`, `slug` |
| `overture/units` | Parse and format durations, byte sizes, numbers and relative times |

Behaviour of every module is pinned by `tests/smoke/stdlib.js` and `tests/smoke/stdlib2.js`, which run in both the in-memory and native-build modes.

## Bundler behaviour

Unresolved `require()` calls compile to a module that throws `MODULE_NOT_FOUND` when executed, matching Node, so optional dependencies guarded by `try`/`catch` work. Native addons (`.node`) and `.wasm` files compile to a module that throws `ERR_DLOPEN_FAILED`.
