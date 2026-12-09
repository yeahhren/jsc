#!/usr/bin/env bash
set -euo pipefail
profile="${1:-release}"
target="${2:-$(rustc -vV | sed -n 's/^host: //p')}"
want="${3:-all}"
flag=(--release)
if [ "$profile" != "release" ]; then flag=(--profile "$profile"); fi

pkgs=()
case " ${want//,/ } " in *" all "*|*" dynrt "*) pkgs+=(-p overture-dynrt);; esac
case " ${want//,/ } " in *" all "*|*" rt "*) pkgs+=(-p overture-rt);; esac
case " ${want//,/ } " in *" all "*|*" cli "*) pkgs+=(-p overture);; esac
cargo build "${flag[@]}" "${pkgs[@]}" --target "$target"
