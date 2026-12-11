#!/bin/sh
set -eu

repo="${OVERTURE_REPO:-yeahhren/overture}"
channel="${OVERTURE_CHANNEL:-stable}"
version="${OVERTURE_VERSION:-}"
dest="${OVERTURE_HOME:-$HOME/.overture}"
yes=0
modify_path=1
linker_check=1

usage() {
  cat <<EOF
overture installer

usage: install.sh [options]

  --canary            follow the canary channel (a build of every commit)
  --version <v>       install this exact version
  -y, --yes           don't prompt; accept the defaults
  --no-modify-path    leave PATH and shell profiles alone
  --no-linker-check   don't check for a system linker
  -h, --help          show this help

environment: OVERTURE_HOME, OVERTURE_CHANNEL, OVERTURE_VERSION, GITHUB_TOKEN
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --canary) channel=canary ;;
    --stable) channel=stable ;;
    --version) shift; version="${1:-}" ;;
    --version=*) version="${1#--version=}" ;;
    -y|--yes) yes=1 ;;
    --no-modify-path) modify_path=0 ;;
    --no-linker-check) linker_check=0 ;;
    -h|--help) usage; exit 0 ;;
    *) echo "unknown option $1" >&2; usage >&2; exit 1 ;;
  esac
  shift
done
[ "$channel" = pre ] && channel=canary

if [ -t 2 ] && [ -z "${NO_COLOR:-}" ]; then
  e="$(printf '\033')"
  bold="$e[1m"; dim="$e[2m"; red="$e[31m"; green="$e[32m"; yellow="$e[33m"; violet="$e[38;2;167;139;250m"; pink="$e[38;2;244;114;182m"; cyan="$e[38;2;103;232;249m"; reset="$e[0m"
else
  bold=""; dim=""; red=""; green=""; yellow=""; violet=""; pink=""; cyan=""; reset=""
fi
say() { printf '%s\n' "$*" >&2; }
step() { say " $1$2$reset $3"; }
fail() { step "$red" "x" "$1"; exit 1; }

tty_ok() { [ -r /dev/tty ] && (exec 3</dev/tty) 2>/dev/null; }
ask() {
  if [ "$yes" = 1 ]; then REPLY="$2"; return; fi
  if ! tty_ok; then
    fail "cannot ask questions without a terminal, so rerun with -y to accept the defaults"
  fi
  printf ' %s?%s %s ' "$pink" "$reset" "$1" >&2
  read -r REPLY </dev/tty || REPLY=""
  [ -n "$REPLY" ] || REPLY="$2"
}

case "$(uname -s)" in
  Linux) os=unknown-linux-gnu ;;
  Darwin) os=apple-darwin ;;
  MINGW*|MSYS*|CYGWIN*) fail "on Windows, install from PowerShell: irm https://overturelang.com/install.ps1 | iex" ;;
  *) fail "unsupported OS $(uname -s)" ;;
esac
case "$(uname -m)" in
  x86_64|amd64) arch=x86_64 ;;
  arm64|aarch64) arch=aarch64 ;;
  *) fail "unsupported architecture $(uname -m)" ;;
esac
if [ "$os" = apple-darwin ] && [ "$arch" = x86_64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || echo 0)" = 1 ]; then
  arch=aarch64
fi
if [ "$os" = unknown-linux-gnu ] && ! (ldd --version 2>&1 | grep -qiE 'glibc|gnu libc'); then
  fail "overture needs glibc (musl-based distributions such as Alpine are not supported yet)"
fi
target="$arch-$os"
command -v curl >/dev/null 2>&1 || fail "curl is required"
command -v tar >/dev/null 2>&1 || fail "tar is required"

api="https://api.github.com/repos/$repo/releases"
get() {
  if [ -n "${GITHUB_TOKEN:-}" ]; then
    curl -fsSL -H "Accept: application/vnd.github+json" -H "Authorization: Bearer $GITHUB_TOKEN" "$1"
  else
    curl -fsSL -H "Accept: application/vnd.github+json" "$1"
  fi
}
split() { tr -d '\n\r' | awk '{ gsub(/"url": *"https:\/\/api\.github\.com\/repos\/[^"]*\/releases\/[0-9]+"/, "\n&"); print }' | grep '"tag_name"'; }

say ""
say " ${bold}${violet}over${pink}tu${cyan}re${reset} ${dim}installer${reset}"
say ""

note=""
if [ -n "$version" ]; then
  json="$(get "$api/tags/v${version#v}" | tr -d '\n\r' || true)"
  [ -n "$json" ] || fail "release v${version#v} not found"
else
  raw="$(get "$api?per_page=30")" || fail "cannot reach GitHub releases"
  list="$(printf '%s' "$raw" | split || true)"
  if [ "$channel" = canary ]; then
    json="$(printf '%s\n' "$list" | grep '"prerelease": *true' | head -1 || true)"
    [ -n "$json" ] || json="$(printf '%s\n' "$list" | head -1)"
  else
    json="$(printf '%s\n' "$list" | grep '"prerelease": *false' | head -1 || true)"
    if [ -z "$json" ]; then
      json="$(printf '%s\n' "$list" | head -1)"
      note="no stable release yet, so installing the latest pre-release"
    fi
  fi
fi
tag="$(printf '%s' "$json" | grep -o '"tag_name": *"[^"]*"' | head -1 | sed 's/.*"\([^"]*\)"$/\1/')"
[ -n "$tag" ] || fail "no releases found in $repo"
case "$json" in *'"prerelease": true'*|*'"prerelease":true'*) kind=pre-release ;; *) kind=stable ;; esac
url="$(printf '%s' "$json" | grep -o "\"browser_download_url\": *\"[^\"]*/overture-$target.tar.gz\"" | head -1 | sed 's/.*"\(https[^"]*\)"/\1/')"
sums="$(printf '%s' "$json" | grep -o "\"browser_download_url\": *\"[^\"]*/SHA256SUMS\"" | head -1 | sed 's/.*"\(https[^"]*\)"/\1/')"
[ -n "$url" ] || fail "no build for $target in $tag"
[ -n "$sums" ] || fail "release $tag has no SHA256SUMS"

profiles=""
add_profile() { case " $profiles " in *" $1 "*) ;; *) profiles="${profiles:+$profiles }$1" ;; esac; }
if [ "$modify_path" = 1 ]; then
  add_profile "$HOME/.profile"
  if command -v bash >/dev/null 2>&1; then
    add_profile "$HOME/.bashrc"
    [ -f "$HOME/.bash_profile" ] && add_profile "$HOME/.bash_profile"
    [ -f "$HOME/.bash_login" ] && add_profile "$HOME/.bash_login"
  fi
  if command -v zsh >/dev/null 2>&1 || [ "${SHELL##*/}" = zsh ]; then
    add_profile "${ZDOTDIR:-$HOME}/.zshenv"
  fi
fi
fish_conf=""
if [ "$modify_path" = 1 ] && command -v fish >/dev/null 2>&1; then
  fish_conf="${XDG_CONFIG_HOME:-$HOME/.config}/fish/conf.d/overture.env.fish"
fi

linker=""
linker_fix=""
if [ "$linker_check" = 1 ]; then
  if [ "$os" = apple-darwin ]; then
    if xcode-select -p >/dev/null 2>&1 && command -v cc >/dev/null 2>&1; then
      linker="found $(cc --version 2>/dev/null | head -1)"
    else
      linker="missing: Xcode command line tools"
      linker_fix=xcode
    fi
  else
    cc_bin="${CC:-cc}"
    if command -v "$cc_bin" >/dev/null 2>&1; then
      linker="found $("$cc_bin" --version 2>/dev/null | head -1)"
    else
      linker="missing: a C compiler driver (cc)"
      linker_fix=linux
    fi
  fi
fi

step "$cyan" "i" "overture ${bold}$tag${reset} ${dim}($kind, $channel channel)${reset} for $target"
[ -n "$note" ] && step "$yellow" "!" "$note"
say ""
say "   ${dim}install to${reset}   $dest/bin"
if [ "$modify_path" = 1 ]; then
  say "   ${dim}PATH${reset}         $dest/env, sourced from:"
  for p in $profiles; do say "                  ${dim}$p${reset}"; done
  [ -n "$fish_conf" ] && say "                  ${dim}$fish_conf${reset}"
else
  say "   ${dim}PATH${reset}         unchanged (--no-modify-path)"
fi
[ -n "$linker" ] && say "   ${dim}linker${reset}       $linker"
say ""
say "   ${dim}uninstall any time with: overture self uninstall${reset}"
say ""
ask "proceed with installation? [Y/n]" y
case "$REPLY" in y|Y|yes|YES) ;; *) step "$dim" "-" "cancelled"; exit 1 ;; esac
say ""

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
step "$violet" ">" "downloading overture-$target.tar.gz"
curl -fSL --progress-bar -o "$tmp/pkg.tar.gz" "$url"
curl -fsSL -o "$tmp/SHA256SUMS" "$sums"
want="$(grep " \*\{0,1\}overture-$target.tar.gz\$" "$tmp/SHA256SUMS" | head -1 | cut -d' ' -f1 | tr 'A-F' 'a-f')"
if command -v sha256sum >/dev/null 2>&1; then got="$(sha256sum "$tmp/pkg.tar.gz" | cut -d' ' -f1)"; else got="$(shasum -a 256 "$tmp/pkg.tar.gz" | cut -d' ' -f1)"; fi
[ -n "$want" ] && [ "$want" = "$got" ] || fail "checksum mismatch for overture-$target.tar.gz"
step "$green" "+" "checksum verified"

mkdir -p "$dest/bin"
mkdir -p "$tmp/x"
tar -xzf "$tmp/pkg.tar.gz" -C "$tmp/x" --strip-components=1
for f in "$tmp/x"/*; do
  name="$(basename "$f")"
  rm -rf "$dest/bin/$name.old"
  [ -e "$dest/bin/$name" ] && mv "$dest/bin/$name" "$dest/bin/$name.old"
  mv "$f" "$dest/bin/$name"
  rm -rf "$dest/bin/$name.old"
done
chmod +x "$dest/bin/overture"
printf '%s\n' "$channel" > "$dest/channel"
step "$green" "+" "installed overture $tag to $dest/bin"

if [ "$modify_path" = 1 ]; then
  cat > "$dest/env" <<EOF
#!/bin/sh
case ":\${PATH}:" in
  *:"$dest/bin":*) ;;
  *) export PATH="$dest/bin:\$PATH" ;;
esac
EOF
  line=". \"$dest/env\""
  : > "$dest/profiles.tmp"
  for p in $profiles; do
    if ! grep -qsF "$line" "$p"; then
      [ -s "$p" ] && [ -n "$(tail -c1 "$p")" ] && printf '\n' >> "$p"
      printf '%s\n' "$line" >> "$p"
    fi
    printf '%s\n' "$p" >> "$dest/profiles.tmp"
  done
  if [ -n "$fish_conf" ]; then
    mkdir -p "$(dirname "$fish_conf")"
    printf 'fish_add_path -g "%s/bin"\n' "$dest" > "$fish_conf"
    printf '%s\n' "$fish_conf" >> "$dest/profiles.tmp"
  fi
  mv "$dest/profiles.tmp" "$dest/profiles"
  step "$green" "+" "added $dest/bin to PATH"
fi

if [ -n "$linker_fix" ]; then
  say ""
  step "$yellow" "!" "overture build needs a system linker (everything else works without one)"
  if [ "$linker_fix" = xcode ]; then
    if [ "$yes" = 1 ]; then REPLY=n; else ask "install the Xcode command line tools now? [Y/n]" y; fi
    case "$REPLY" in
      y|Y|yes|YES) xcode-select --install >/dev/null 2>&1 || true; step "$cyan" "i" "follow the dialog that opened, then overture build is ready" ;;
      *) say "   install them later with: ${bold}xcode-select --install${reset}" ;;
    esac
  else
    id=""
    [ -r /etc/os-release ] && id="$(. /etc/os-release; printf '%s %s' "${ID:-}" "${ID_LIKE:-}")"
    case " $id " in
      *" debian "*|*" ubuntu "*) cmd="sudo apt install build-essential" ;;
      *" fedora "*|*" rhel "*|*" centos "*) cmd="sudo dnf install gcc" ;;
      *" arch "*) cmd="sudo pacman -S base-devel" ;;
      *" opensuse"*|*" suse "*) cmd="sudo zypper install gcc" ;;
      *) cmd="install gcc or clang with your package manager" ;;
    esac
    say "   install one with: ${bold}$cmd${reset}"
  fi
fi

say ""
step "$green" "✓" "${bold}overture is installed${reset}"
case ":$PATH:" in
  *":$dest/bin:"*) say "   run ${bold}overture --help${reset} to get started" ;;
  *)
    if [ "$modify_path" = 1 ]; then
      say "   open a new terminal, or run ${bold}. \"$dest/env\"${reset}, then ${bold}overture --help${reset}"
    else
      say "   add ${bold}$dest/bin${reset} to your PATH, then run ${bold}overture --help${reset}"
    fi
    ;;
esac
say ""
