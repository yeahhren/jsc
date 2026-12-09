# Package management

`overture` installs npm packages itself; no `npm`, `node` or `bun` is needed.

| Command | What it does |
| --- | --- |
| `overture install` | Install everything in `package.json`. Uses `overture.lock` when it is current, so a repeat run only verifies the tree. |
| `overture add <pkg>[@range\|@tag] ...` | Add packages (`-D` for devDependencies, `--optional` for optionalDependencies). Creates `package.json` if the directory has none. |
| `overture remove <pkg> ...` | Remove packages and prune `node_modules`. |
| `overture update [pkg ...]` | Re-resolve within the declared ranges and move `^`/`~` ranges up to the new version. |

Flags: `--production` skips devDependencies, `--frozen` (or `--ci`) fails instead of touching the lockfile, `--offline` uses only the cache.

## Layout

A hoisted `node_modules` tree, resolved the way Node and the bundler resolve it: shared dependencies sit at the top, conflicting versions are nested under the package that needs them. Scoped packages, `exports` and `imports` conditions work because the files are laid out exactly as published. `bin` entries are linked into `node_modules/.bin` as `overture run` shims (`.cmd` shims on Windows); native executables are linked directly.

## Lockfile

`overture.lock` uses the `package-lock.json` v3 schema with sorted keys, so it is deterministic and tools that read npm lockfiles can read it. Without an `overture.lock`, an existing `package-lock.json` (v2 or v3) is used as the starting point and the result is saved as `overture.lock`.

## Integrity and cache

Every tarball is verified against the registry's `sha512` (or `sha1` for very old packages) while it downloads. Verified tarballs are stored once per content hash in the global cache and reused by every project:

- Windows: `%LOCALAPPDATA%\overture\cache`
- macOS: `~/Library/Caches/overture`
- Linux: `$XDG_CACHE_HOME/overture` or `~/.cache/overture`

Registry metadata is cached with its ETag and revalidated after five minutes.

## Install scripts

`preinstall`, `install` and `postinstall` scripts are not run by default. After an install the CLI lists the packages that ship one. Allow specific packages in `overture.toml`:

```toml
[pm]
trusted = ["esbuild", "sharp"]
```

`trusted = ["*"]` allows all. Other `[pm]` keys: `registry`, `cache-dir`, `concurrency`.

## Registry configuration

The registry comes from `[pm] registry`, then `OVERTURE_REGISTRY` / `NPM_CONFIG_REGISTRY`, then `.npmrc` (project, then home), then `https://registry.npmjs.org`. Scoped registries (`@scope:registry=`) and bearer tokens (`//host/path/:_authToken=`, `NPM_TOKEN`, `OVERTURE_AUTH_TOKEN`) are honoured.

## Not supported yet

Git, tarball-URL, `file:`, `link:` and `workspace:` dependencies, and workspaces.
