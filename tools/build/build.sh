#!/usr/bin/env bash
# Build the Windows DLLs inside the pinned container.
# Usage: tools/build/build.sh [x64|x86|all]   (default: x64)
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
arch=${1:-x64}
image=wingosen-build:1

docker image inspect "$image" >/dev/null 2>&1 || docker build -t "$image" "$root/tools/build"

case $arch in
  x64) targets=(x86_64-pc-windows-gnullvm) ;;
  x86) targets=(i686-pc-windows-gnullvm) ;;
  all) targets=(x86_64-pc-windows-gnullvm i686-pc-windows-gnullvm) ;;
  *) echo "unknown arch: $arch" >&2; exit 2 ;;
esac

mkdir -p "$root/dist" "$HOME/.cache/wingosen-cargo"
for t in "${targets[@]}"; do
  # Intermediate build files go to a tmpfs; only the final DLL lands on disk.
  docker run --rm --user "$(id -u):$(id -g)" \
    -v "$root:/src" -w /src \
    -v "$HOME/.cache/wingosen-cargo:/cargo-home" -e CARGO_HOME=/cargo-home \
    --tmpfs /build:rw,exec,size=8g -e CARGO_TARGET_DIR=/build \
    -e RUSTFLAGS="-C target-feature=+crt-static" \
    -e WINGOSEN_VERSIONINFO=required \
    "$image" bash -c "set -e; cargo build --release -p wingosen-tsf --target $t; cp /build/$t/release/wingosen_tsf.dll /src/dist/wingosen-$t.dll
      # set -e skips a failure on the left of &&: steps are separate commands.
      # The tray program and the settings window run on 64-bit Windows only, like the installer.
      if [ $t = x86_64-pc-windows-gnullvm ]; then cargo build --release -p ngosen-tray --target $t; cp /build/$t/release/ngosen-tray.exe /src/dist/
        cargo build --release -p ngosen-update --target $t; cp /build/$t/release/ngosen-update.exe /src/dist/
        cargo build --release -p ngosen-settings --target $t; cp /build/$t/release/ngosen-settings.exe /src/dist/; fi"
done
ls -l "$root/dist"
