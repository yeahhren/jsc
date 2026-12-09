# Releasing

## Channels

| Branch | Channel | Tag | Published |
| --- | --- | --- | --- |
| `canary` | pre-release | `vX.Y.Z-pre.N.gSHA` | automatically on every push |
| `master` | stable | `vX.Y.Z` | automatically when a PR is merged into it |

`N` is the number of commits since the last stable tag and `SHA` is the short commit hash, so every build is traceable to a commit and pre-releases sort in order.

## Versioning

`scripts/release/release.mjs` derives the next version from the conventional commits since the last stable tag:

- `feat!:` or a `BREAKING CHANGE:` footer bumps the minor version while the major version is 0, and the major version afterwards
- `feat:` bumps the minor version
- everything else bumps the patch version

The stable workflow commits the bump (`Cargo.toml`, `Cargo.lock`, `CHANGELOG.md`) as `chore(release): vX.Y.Z` on `master`, builds that commit and tags it.

## Release notes

Notes are generated from the commit subjects, grouped by type, with links to each commit and a compare link. Pull requests are checked for conventional commit subjects, and PRs into `master` get a release preview in the job summary.

## Installing and updating

```sh
curl -fsSL https://github.com/yeahhren/overture/releases/latest/download/install.sh | sh
```

`overture upgrade` installs the newest release for the channel the running build belongs to (`--pre` and `--stable` override it, `--check` only looks). Every download is verified against the release's `SHA256SUMS`. `overture version` prints the version, commit, build date and target.

## Windows signing

Stable builds are signed by a signing service running on a machine that holds the EV code signing token (`tools/signd`). The release workflow authenticates to it with a GitHub OIDC token, so no signing secrets are stored in GitHub. The service only signs for this repository, from the `master` branch, in the release workflow.

Set the repository variable `SIGNING_URL` to enable signing. Without it, stable releases are published unsigned. Setting `LOCAL_SIGNING` to `true` makes stable releases drafts instead, to be signed and published with `scripts/release/sign-local.ps1`.

Protect `master` with branch protection that requires pull requests: anyone who can push there can get binaries signed.
