# Overture

**An ahead-of-time JavaScript and TypeScript compiler and runtime, written in Rust.**

Overture turns `.js` and `.ts` programs into native executables. Cold code runs from an ahead-of-time build. Hot code is recompiled in-process by a speculative tier and swapped in mid-loop, so a program keeps getting faster the longer it runs.

```text
$ overture build app.ts -o app.exe
$ ./app.exe
```

## How it works

```text
 .js / .ts
     │
     ▼
  oxc parser ──► bytecode ──► analysis ─────────────┐
                              (types, shapes,       │
                               escape analysis,     ▼
                               inlining)      Cranelift AOT ──► native executable
                                                    │                  │
                                                    │                  ▼
                                                    │         runs, profiles, counts
                                                    │                  │
                                                    │                  ▼
                                                    └──────────  hot function?
                                                                       │
                                                                       ▼
                                                    parallel in-process recompile (tier 2)
                                                                       │
                                                                       ▼
                                                         swap in, enter mid-loop (OSR)
```


## Building

```text
cargo build --release
```