#!/usr/bin/env bash
# Builds the x64 and x86 DLLs and puts them with the install scripts into
# dist/ngosen-<stamp>/. 32-bit apps (WPS Office) load only the x86 one.
# The DLL name carries the stamp: a DLL loaded in a running app cannot be overwritten.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
# tools/licenses.py runs on this machine.
command -v python3 >/dev/null || { echo "python3 is needed to collect the licenses" >&2; exit 1; }
"$root/tools/build/build.sh" all >/dev/null
# PACKAGE_STAMP: set by CI, where two builds can package in the same minute.
stamp=${PACKAGE_STAMP:-$(date -u +%Y%m%d%H%M)}
[[ $stamp =~ ^[A-Za-z0-9-]+$ ]] || { echo "bad PACKAGE_STAMP: '$stamp'" >&2; exit 1; }
ver=$("$root/tools/version.sh")
out="$root/dist/ngosen-$ver-$stamp"
mkdir -p "$out"
cp "$root/dist/wingosen-x86_64-pc-windows-gnullvm.dll" "$out/ngosen-tsf-$ver-$stamp.dll"
cp "$root/dist/wingosen-i686-pc-windows-gnullvm.dll" "$out/ngosen-tsf32-$ver-$stamp.dll"
cp "$root"/installer/*.cmd "$root"/installer/*.ps1 "$out/"
# A rebuild in the same minute reuses $out: replace the folder, not nest in it.
rm -rf "$out/settings"
mkdir "$out/settings"
cp "$root/dist/ngosen-settings.exe" "$out/settings/NgoSen.Settings.exe"
# Installed and removed with the settings window, beside it.
cp "$root/dist/ngosen-tray.exe" "$root/dist/ngosen-update.exe" "$out/settings/"
# Doan dau's table and lists, from the core at the pinned commit; the DLL maps the table.
# The sayings list left the core; a reused package folder must not ship an old copy.
rm -f "$out/diacritics.sayings" "$out/diacritics.sayings.license"
# Copied inside the build container, from the checkout the DLLs were built with.
docker run --rm --user "$(id -u):$(id -g)" -v "$root:/src" -w /src -v "$out:/out" \
  -v "$HOME/.cache/wingosen-cargo:/cargo-home" -e CARGO_HOME=/cargo-home wingosen-build:1 bash -c '
    set -e
    # The image has no JSON tool; the core is the one package whose manifest is bamboo-rs/Cargo.toml.
    manifest=$(cargo metadata --format-version 1 --filter-platform x86_64-pc-windows-gnullvm |
      grep -o "\"manifest_path\":\"[^\"]*/bamboo-rs/Cargo.toml\"" | head -1 | cut -d\" -f4)
    test -n "$manifest"
    data=$(dirname "$(dirname "$manifest")")/data
    for f in diacritics.timsen diacritics.names; do cp "$data/$f" "$data/$f.license" /out/; done'
for f in diacritics.timsen diacritics.names; do
  test -s "$out/$f" || { echo "$f missing from the package" >&2; exit 1; }
done
# The DLLs embed these word lists; their notices must travel with them.
cp "$root"/crates/wingosen-typing/data/*.license "$out/"
# Ngo Sen's own license, and those of the crates built into the DLLs, the tray and the settings window.
cp "$root/LICENSE" "$out/LICENSE.txt"
# The crate list, and the standard library's notices from the toolchain that built them.
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
docker run --rm --user "$(id -u):$(id -g)" -v "$root:/src" -w /src -v "$work:/work" \
  -v "$HOME/.cache/wingosen-cargo:/cargo-home" -e CARGO_HOME=/cargo-home wingosen-build:1 bash -c '
    set -e
    cargo metadata --format-version 1 --filter-platform x86_64-pc-windows-gnullvm > /work/metadata.json
    cp -r "$(rustc --print sysroot)/share/doc/rust" /work/rust-docs
    rustc -V > /work/rustc'
python3 "$root/tools/licenses.py" "$work/metadata.json" "$out" "$HOME/.cache/wingosen-cargo" "$root" \
  "$work/rust-docs" "$(cat "$work/rustc")"
# PowerShell 5 reads BOM-less scripts as ANSI; keep them ASCII.
if grep -lP '[^\x00-\x7F]' "$out"/*.ps1; then echo "non-ASCII in installer scripts" >&2; exit 1; fi
# setup.exe and NgoSen-Uninstall.exe run elevated: a plugin is a DLL loaded
# from the temporary folder, so their sources call none (Plugin::Function)
# and use no page or header that does.
if grep -nE '::|nsDialogs|MUI_PAGE_(WELCOME|FINISH)|(x64|FileFunc|WinVer)\.nsh' "$root"/installer/*.nsi "$root"/installer/run.nsh; then
  echo "plugin use in the setup sources" >&2; exit 1
fi
# Windows wants CRLF in .cmd files.
sed -i 's/\r\?$/\r/' "$out"/*.cmd
# NgoSen-Uninstall.exe goes into the package, which install.ps1 copies to
# Program Files; setup.exe then carries the whole package.
"$root/tools/build/setup.sh" "$out" "$ver" >&2
echo "$out"
