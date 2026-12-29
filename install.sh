#!/bin/sh
# Builds sic into ./bin and fetches the public lists.
#   ./install.sh          Rust build + lists (about 2 minutes)
#   ./install.sh --lean   also downloads Lean 4.37.1 (1 GB, 3 GB unpacked) if it is not installed
# Lean is needed only for --certify and lean-audit. Everything else works without it.
set -eu
cd "$(dirname "$0")"
V=4.37.1
CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/sic"

if ! command -v cargo >/dev/null 2>&1; then
  [ -x "$HOME/.cargo/bin/cargo" ] && PATH="$HOME/.cargo/bin:$PATH" || {
    echo "Rust is missing. Install it from https://rustup.rs and run this again." >&2; exit 1; }
fi
cargo build --release --locked
mkdir -p bin
cp target/release/sic bin/sic

./bin/sic fetch >/dev/null || echo "Lists not downloaded (no network?). Built-in lists are used; retry with: ./bin/sic fetch" >&2

if [ "${1:-}" = "--lean" ] && ! command -v lean >/dev/null 2>&1 && [ ! -x "$HOME/.elan/bin/lean" ] && [ ! -x "$CACHE/lean/bin/lean" ]; then
  case "$(uname -s)-$(uname -m)" in
    Linux-x86_64)          P=linux;          S=989267d989e6fa830df3106dc5fccddc97abf63e3ad9e19e697f47df62e5094c ;;
    Linux-aarch64)         P=linux_aarch64;  S=8cb24d17a0aeab2d3d81b2113e31775e5130a5b0da61afd6f1f1675371ca2f21 ;;
    Darwin-x86_64)         P=darwin;         S=eca187bcedcdd372d6c675cda394c6005b36194c7bcc3e4ecd5799b308e7f156 ;;
    Darwin-arm64)          P=darwin_aarch64; S=9a8b6e4ada5a92736a48dbb841fe7ce8a87a716adaa1b55cf84734e6c73f409d ;;
    *) echo "No Lean download for this machine; install elan: https://github.com/leanprover/elan" >&2; exit 1 ;;
  esac
  mkdir -p "$CACHE"; Z="$CACHE/lean.zip"; D="$CACHE/lean-$V-$P"
  curl -fL --retry 3 -o "$Z" "https://github.com/leanprover/lean4/releases/download/v$V/lean-$V-$P.zip"
  G="$( (sha256sum "$Z" 2>/dev/null || shasum -a 256 "$Z") | cut -d' ' -f1)"
  [ "$G" = "$S" ] || { rm -f "$Z"; echo "Lean checksum mismatch: got $G" >&2; exit 1; }
  if command -v unzip >/dev/null 2>&1; then unzip -qo "$Z" -d "$CACHE"
  else python3 -I - "$Z" "$CACHE" <<'PY'
import os, stat, sys, zipfile
z = zipfile.ZipFile(sys.argv[1])
for i in z.infolist():
    m = i.external_attr >> 16
    if stat.S_ISLNK(m):
        p = os.path.join(sys.argv[2], i.filename); os.makedirs(os.path.dirname(p), exist_ok=True)
        if not os.path.lexists(p): os.symlink(z.read(i).decode(), p)
        continue
    p = z.extract(i, sys.argv[2])
    if m and not i.is_dir(): os.chmod(p, m & 0o777)
PY
  fi
  rm -f "$Z"; ln -sfn "$D" "$CACHE/lean"
fi

./bin/sic selftest
