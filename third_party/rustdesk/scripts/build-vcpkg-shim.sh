#!/usr/bin/env bash
# Build a local vcpkg-shaped shim for RustDesk's `scrap` crate, so the engine compiles on a
# machine with no vcpkg install.
#
# Why this exists
# ---------------
# libs/scrap/build.rs calls find_package("libyuv" / "libvpx" / "aom"), which looks for
# $VCPKG_ROOT/installed/<triplet>/{lib,include}. Homebrew no longer ships libyuv, and a full
# vcpkg bootstrap needs cmake plus a slow GitHub download. This script produces the same
# directory layout from source + Homebrew, so `VCPKG_ROOT=<this dir> cargo build` works.
#
# The same shim also serves the embedding host (Tauri / SuperTool): the crate is the same, so
# one VCPKG_ROOT covers every build of this repository.
#
# Usage
# -----
#   ./scripts/build-vcpkg-shim.sh                      # output: <repo>/.vcpkg-shim
#   ./scripts/build-vcpkg-shim.sh --prefix /opt/shim   # output: /opt/shim
#   VCPKG_ROOT=/opt/shim cargo build                   # then build with
#
# Options
#   --prefix DIR    Where to place `installed/<triplet>`. Also accepted as a bare argument.
#                   Default: <repo>/.vcpkg-shim (gitignored, never committed).
#   --triplet NAME  Override the vcpkg triplet. Default: auto (arm64-osx / x64-osx).
#   --jobs N        Parallel compile jobs for libyuv. Default: hw.ncpu.
#   -h, --help      Show this help.
#
# Requirements
#   macOS, Xcode command line tools (clang), and:
#     brew install libvpx aom opus libvmaf
#   libyuv is built from source below; Homebrew no longer packages it.
#
# Result
#   <prefix>/installed/<triplet>/lib/{libyuv.a,libvpx.a,libaom.a,libopus.a}
#   <prefix>/installed/<triplet>/include/{libyuv/,vpx/,aom/,opus/}
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

usage() {
  # Print the leading comment block only (up to the first non-comment line).
  awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "${BASH_SOURCE[0]}"
  exit "${1:-0}"
}

# --------------------------------------------------------------------------- arguments
OUT_DIR=""
TRIPLET=""
JOBS=""

while [ $# -gt 0 ]; do
  case "$1" in
    --prefix)
      OUT_DIR="${2:-}"
      [ -n "$OUT_DIR" ] || { echo "ERROR: --prefix needs a directory" >&2; exit 1; }
      shift 2
      ;;
    --prefix=*)
      OUT_DIR="${1#*=}"
      shift
      ;;
    --triplet)
      TRIPLET="${2:-}"
      [ -n "$TRIPLET" ] || { echo "ERROR: --triplet needs a name" >&2; exit 1; }
      shift 2
      ;;
    --triplet=*)
      TRIPLET="${1#*=}"
      shift
      ;;
    --jobs)
      JOBS="${2:-}"
      shift 2
      ;;
    --jobs=*)
      JOBS="${1#*=}"
      shift
      ;;
    -h|--help)
      usage 0
      ;;
    -*)
      echo "ERROR: unknown option $1" >&2
      usage 1
      ;;
    *)
      # Backwards compatibility: a bare argument is the output directory.
      if [ -n "$OUT_DIR" ]; then
        echo "ERROR: output directory given twice ($OUT_DIR, $1)" >&2
        exit 1
      fi
      OUT_DIR="$1"
      shift
      ;;
  esac
done

if [ -z "$OUT_DIR" ]; then
  OUT_DIR="$REPO_ROOT/.vcpkg-shim"
fi
# Absolute path: the value is passed to cargo as VCPKG_ROOT, from an arbitrary working directory.
mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"

if [ -z "$TRIPLET" ]; then
  case "$(uname -m)" in
    arm64|aarch64) TRIPLET="arm64-osx" ;;
    x86_64)        TRIPLET="x64-osx" ;;
    *)
      echo "ERROR: unsupported architecture $(uname -m); pass --triplet" >&2
      exit 1
      ;;
  esac
fi

if [ -z "$JOBS" ]; then
  JOBS="$(sysctl -n hw.ncpu 2>/dev/null || echo 4)"
fi

PREFIX="$OUT_DIR/installed/$TRIPLET"
WORK_DIR="$OUT_DIR/_src"
LIBYUV_REPO="https://github.com/lemenkov/libyuv.git"

echo "==> prefix:  $OUT_DIR"
echo "==> triplet: $TRIPLET"
echo "==> jobs:    $JOBS"

# --------------------------------------------------------------------------- preconditions
for tool in clang++ ar libtool; do
  command -v "$tool" >/dev/null 2>&1 || {
    echo "ERROR: $tool not found (install the Xcode command line tools)" >&2
    exit 1
  }
done

command -v brew >/dev/null 2>&1 || {
  echo "ERROR: Homebrew not found (https://brew.sh)" >&2
  exit 1
}

# --------------------------------------------------------------------------- libyuv (source)
mkdir -p "$PREFIX/lib" "$PREFIX/include" "$WORK_DIR"
if [ ! -d "$WORK_DIR/libyuv/.git" ]; then
  echo "==> cloning libyuv"
  # Cargo's git rewriting (if the user configured an accelerator) does not apply here, so the
  # URL is taken verbatim; set LIBYUV_REPO in the environment to use a mirror.
  git clone --depth 1 "${LIBYUV_REPO_OVERRIDE:-$LIBYUV_REPO}" "$WORK_DIR/libyuv"
else
  echo "==> reusing existing libyuv checkout"
fi

LIBYUV_SRC="$WORK_DIR/libyuv"
CC_COUNT=$(ls "$LIBYUV_SRC"/source/*.cc | wc -l | tr -d ' ')
echo "==> compiling libyuv ($CC_COUNT .cc files, $JOBS at a time)"
mkdir -p "$LIBYUV_SRC/obj"

# libyuv is a few dozen translation units; compiling them in parallel cuts the step from
# minutes to seconds and is the only slow part of this script. Note: macOS ships bash 3.2,
# which has no `wait -n`, so slots are tracked by pid instead.
pids=()
failed=0
reap_oldest() {
  local pid="${pids[0]}"
  wait "$pid" || failed=1
  pids=("${pids[@]:1}")
}
for f in "$LIBYUV_SRC"/source/*.cc; do
  obj="$LIBYUV_SRC/obj/$(basename "$f" .cc).o"
  # Reuse an object that is newer than its source, so re-running the script is cheap.
  if [ -f "$obj" ] && [ "$obj" -nt "$f" ]; then
    continue
  fi
  while [ "${#pids[@]}" -ge "$JOBS" ]; do
    reap_oldest
  done
  clang++ -std=c++17 -O2 -fPIC -c "$f" -I"$LIBYUV_SRC/include" -o "$obj" &
  pids+=("$!")
done
while [ "${#pids[@]}" -gt 0 ]; do
  reap_oldest
done
if [ "$failed" -ne 0 ]; then
  echo "ERROR: libyuv compile failed" >&2
  exit 1
fi

rm -f "$PREFIX/lib/libyuv.a"
ar rcs "$PREFIX/lib/libyuv.a" "$LIBYUV_SRC"/obj/*.o
cp -R "$LIBYUV_SRC/include/libyuv" "$PREFIX/include/"
echo "    libyuv.a: $(nm -gU "$PREFIX/lib/libyuv.a" 2>/dev/null | grep -c ' T _') exported symbols"

# --------------------------------------------------------------------------- Homebrew packages
# Newest installed Cellar version, since Homebrew keeps old versions around.
brew_pick() {
  local formula="$1"
  local cellar
  cellar="$(brew --cellar 2>/dev/null || echo /opt/homebrew/Cellar)"
  ls -d "$cellar/$formula"/*/ 2>/dev/null | sort -V | tail -1 | sed 's:/*$::'
}

require_dir() {
  if [ -z "$2" ]; then
    echo "ERROR: $1 not installed (brew install $3)" >&2
    exit 1
  fi
}

VPX_DIR="$(brew_pick libvpx)"
AOM_DIR="$(brew_pick aom)"
OPUS_DIR="$(brew_pick opus)"
require_dir libvpx "$VPX_DIR" libvpx
require_dir aom "$AOM_DIR" aom
require_dir opus "$OPUS_DIR" opus

echo "==> libvpx from $VPX_DIR"
cp "$VPX_DIR/lib/libvpx.a" "$PREFIX/lib/"
cp -R "$VPX_DIR/include/vpx" "$PREFIX/include/"

echo "==> aom from $AOM_DIR"
# Homebrew builds aom with libvmaf enabled, so libaom.a references vmaf_* symbols that the
# official vcpkg port compiles out. scrap's build.rs only emits `rustc-link-lib=static=aom`, so
# the merge has to happen here: fold libvmaf's objects into libaom.a rather than relying on an
# extra link flag. This failure only shows up when linking a binary, not during `cargo check`.
VMAF_DIR="$(brew_pick libvmaf)"
if [ -n "$VMAF_DIR" ] && [ -f "$AOM_DIR/lib/libaom.a" ] && [ -f "$VMAF_DIR/lib/libvmaf.a" ]; then
  echo "==> merging libvmaf from $VMAF_DIR into libaom.a"
  MERGE_DIR="$(mktemp -d)"
  (
    cd "$MERGE_DIR"
    ar x "$AOM_DIR/lib/libaom.a"
    mkdir vmaf && cd vmaf && ar x "$VMAF_DIR/lib/libvmaf.a" && cd ..
    for f in vmaf/*.o; do
      b="$(basename "$f")"
      # Never shadow an aom object with the same name.
      [ -e "$b" ] || mv "$f" .
    done
    rm -rf vmaf
    libtool -static -o libaom.a *.o
  )
  cp "$MERGE_DIR/libaom.a" "$PREFIX/lib/"
  rm -rf "$MERGE_DIR"
else
  # No libvmaf: fine on a machine whose aom was built without it (e.g. a real vcpkg port).
  echo "    (libvmaf not found, copying libaom.a as-is)"
  cp "$AOM_DIR/lib/libaom.a" "$PREFIX/lib/"
fi
cp -R "$AOM_DIR/include/aom" "$PREFIX/include/"

echo "==> opus from $OPUS_DIR"
# Needed by the `magnum-opus` git dependency: its build.rs calls find_package("opus") and
# includes <opus/opus_multistream.h>.
cp "$OPUS_DIR/lib/libopus.a" "$PREFIX/lib/"
cp -R "$OPUS_DIR/include/opus" "$PREFIX/include/"

# --------------------------------------------------------------------------- done
echo
echo "==> done. archives:"
find "$PREFIX/lib" -maxdepth 1 -name '*.a' -print | sed "s|$OUT_DIR|<shim>|" | sort
echo
echo "Build RustDesk with:"
echo "  export VCPKG_ROOT=\"$OUT_DIR\""
echo "  cargo build --features tauri-embed --no-default-features"
