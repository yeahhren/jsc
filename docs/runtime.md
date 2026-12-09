# Runtime modules

`overture build` links one runtime archive per target and keeps only the parts a program uses. There are no separate lean, full or intl runtimes.

## Modules

| Module | Provides | Linked when |
| --- | --- | --- |
| `tls` | TLS for `fetch`, `https`, `node:tls` | the program uses TLS |
| `sqlite` | `bun:sqlite`, `node:sqlite` | the program uses SQLite |
| `compress` | zlib, brotli, gzip | the program uses compression |
| `password` | `Bun.password` | the program uses it |
| `pubcrypto` | RSA, EC, Ed25519, AES in `node:crypto` and WebCrypto | the program uses them |
| `ffi` | `bun:ffi` and `overture:ffi` | the program uses FFI |
| `bundler` | `Bun.build`, `Bun.Transpiler` | the program uses them |
| `intl` | `Intl` and `Temporal` | the program uses them, or `--intl` |
| `ui` | the `overture:ui` Skia backend | the program imports `overture:ui` |
| `compile` | `eval`, `new Function`, runtime module loading | on by default |
| `jit` | in-process tier that recompiles hot functions | on by default |

The compiler finds the modules a program needs by reading its string table, links only those, and the linker discards everything else.

## Options

```toml
[runtime]
features = ["sqlite"]
eval = true
jit = true

[build]
aot = false

[opt]
dce = true
adce = false
```

- `runtime.features` adds modules the detection cannot see, for example when a path is computed at run time.
- `runtime.eval = false` (`--no-eval`) leaves out the JavaScript front end. `eval`, `new Function` and loading modules at run time throw `EvalError: code generation from strings is not linked into this build`.
- `runtime.jit = false` (`--no-jit`) leaves out the in-process native tier.
- `build.aot = true` (`--aot`) is both of the above plus `opt.adce`: a fully ahead-of-time executable.
- `opt.dce` removes unused top-level declarations from bundled modules.
- `opt.adce` also removes exports that no importer uses, across the whole module graph. It assumes bundled modules are never looked up by computed name at run time. Both passes work on ES modules; the CommonJS standard library modules are left whole.

## Sizes

Windows x64, release build.

| Program | Default | `--aot` |
| --- | --- | --- |
| plain script | 10.7 MiB | 5.2 MiB |
| FFI | 16.0 MiB | 10.4 MiB |
| Intl | 25.4 MiB | 19.8 MiB |
