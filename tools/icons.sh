#!/usr/bin/env bash
# Renders the mode icons the DLL embeds, one PNG per taskbar size.
# v.svg is Ngo Sen's colour tray icon (ngosen/ngosen data/icons) without the tray
# margin; v-white and v-black are thin V letters for the TrayIcon=letters setting,
# drawn to match the Windows taskbar. The e* and off* (faded) icons are for the tray program (ngosen-tray).
set -euo pipefail
dir=$(cd "$(dirname "$0")/.." && pwd)/crates/wingosen-tsf/icons
for svg in "$dir"/*.svg; do
  name=$(basename "$svg" .svg)
  for size in 16 20 24 32 40 48; do
    rsvg-convert -w "$size" -h "$size" "$svg" -o "$dir/$name-$size.png"
  done
done
