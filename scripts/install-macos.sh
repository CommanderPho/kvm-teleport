#!/usr/bin/env bash
# Copy the built MousehopDev.app into ~/bin for a stable local launch path.
#
# Installs:
#   MousehopDev.app  ->  ~/bin/MousehopDev.app
#
# Prereq: run scripts/build-macos-release.sh first (or the "Build Mousehop.app
# (release)" / "Build mousehop (current platform)" workspace task).
#
# Run from the repo root:
#   scripts/install-macos.sh

set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

src_app="$root/MousehopDev.app"
dest_bin="${HOME}/bin"
dest_app="${dest_bin}/MousehopDev.app"
dest_binary="${dest_app}/Contents/MacOS/mousehop"

if [[ ! -d "$src_app" ]]; then
  cat >&2 <<EOF
Missing local release: $src_app

Build it first:
  scripts/build-macos-release.sh
EOF
  exit 1
fi

stop_mousehop_at_path() {
  local exe_path="$1"
  [[ -n "$exe_path" && -e "$exe_path" ]] || return 0

  local pids=()
  # Path-scoped: only processes with this exact executable open.
  while read -r pid; do
    [[ -n "$pid" ]] || continue
    pids+=("$pid")
  done < <(lsof -t "$exe_path" 2>/dev/null || true)

  if [[ ${#pids[@]} -eq 0 ]]; then
    return 0
  fi

  # Unique PIDs
  local -a uniq=()
  local pid seen
  for pid in "${pids[@]}"; do
    seen=0
    for u in "${uniq[@]+"${uniq[@]}"}"; do
      if [[ "$u" == "$pid" ]]; then
        seen=1
        break
      fi
    done
    if [[ $seen -eq 0 ]]; then
      uniq+=("$pid")
    fi
  done

  echo "==> stopping ${#uniq[@]} mousehop process(es) locking install target: ${uniq[*]}"
  kill -TERM "${uniq[@]}" 2>/dev/null || true
  sleep 0.8
  local still=()
  for pid in "${uniq[@]}"; do
    if kill -0 "$pid" 2>/dev/null; then
      still+=("$pid")
    fi
  done
  if [[ ${#still[@]} -gt 0 ]]; then
    kill -KILL "${still[@]}" 2>/dev/null || true
    sleep 0.3
  fi
}

mkdir -p "$dest_bin"

if [[ -e "$dest_binary" ]]; then
  stop_mousehop_at_path "$dest_binary"
fi

echo "==> source: $src_app"
echo "==> install: $dest_app"
mkdir -p "$dest_app"
rsync -a --delete "${src_app}/" "${dest_app}/"

if [[ ! -x "$dest_binary" ]]; then
  echo "Install failed: expected executable $dest_binary after sync." >&2
  exit 1
fi

echo "==> done: $dest_app"
if [[ ":$PATH:" != *":${dest_bin}:"* ]]; then
  echo "==> tip: add $dest_bin to your PATH if you want to open MousehopDev.app from a terminal by name"
fi
