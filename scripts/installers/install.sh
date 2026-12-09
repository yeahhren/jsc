#!/bin/sh
set -eu
repo="${OVERTURE_REPO:-yeahhren/overture}"
channel="${OVERTURE_CHANNEL:-pre}"
dest="${OVERTURE_HOME:-$HOME/.overture}"
case "$(uname -s)" in
  Linux) os=unknown-linux-gnu;;
  Darwin) os=apple-darwin;;
  *) echo "unsupported OS $(uname -s)" >&2; exit 1;;
esac
case "$(uname -m)" in
  x86_64|amd64) arch=x86_64;;
  arm64|aarch64) arch=aarch64;;
  *) echo "unsupported architecture $(uname -m)" >&2; exit 1;;
esac
target="$arch-$os"
api="https://api.github.com/repos/$repo/releases"
auth=""
[ -n "${GITHUB_TOKEN:-}" ] && auth="Authorization: Bearer $GITHUB_TOKEN"
if [ -n "${OVERTURE_VERSION:-}" ]; then
  tag="v${OVERTURE_VERSION#v}"
  json="$(curl -fsSL ${auth:+-H "$auth"} "$api/tags/$tag")"
elif [ "$channel" = stable ]; then
  json="$(curl -fsSL ${auth:+-H "$auth"} "$api/latest")"
else
  json="$(curl -fsSL ${auth:+-H "$auth"} "$api?per_page=1")"
fi
url="$(printf '%s' "$json" | grep -o "\"browser_download_url\": *\"[^\"]*overture-$target.tar.gz\"" | head -1 | sed 's/.*"\(https[^"]*\)"/\1/')"
sums="$(printf '%s' "$json" | grep -o "\"browser_download_url\": *\"[^\"]*SHA256SUMS\"" | head -1 | sed 's/.*"\(https[^"]*\)"/\1/')"
[ -n "$url" ] || { echo "no build for $target in the selected release" >&2; exit 1; }
[ -n "$sums" ] || { echo "release has no SHA256SUMS" >&2; exit 1; }
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
curl -fsSL -o "$tmp/pkg.tar.gz" "$url"
curl -fsSL -o "$tmp/SHA256SUMS" "$sums"
want="$(grep " overture-$target.tar.gz\$" "$tmp/SHA256SUMS" | cut -d' ' -f1)"
if command -v sha256sum >/dev/null 2>&1; then got="$(sha256sum "$tmp/pkg.tar.gz" | cut -d' ' -f1)"; else got="$(shasum -a 256 "$tmp/pkg.tar.gz" | cut -d' ' -f1)"; fi
[ "$want" = "$got" ] || { echo "checksum mismatch" >&2; exit 1; }
mkdir -p "$dest/bin"
tar -xzf "$tmp/pkg.tar.gz" -C "$dest/bin" --strip-components=1
echo "installed to $dest/bin"
case ":$PATH:" in *":$dest/bin:"*) ;; *) echo "add this to your shell profile: export PATH=\"$dest/bin:\$PATH\"";; esac
