#!/bin/bash
# AppZoom (Sources/SillHost/AppZoom.swift) with PanelShape (Sources/SillHost/CaptureScale.swift): Aa's scale
# made up with an Electron app's own zoom where its window keeps a larger minimum than Aa asks (Claude's
# 600 points on a Galaxy S25 Ultra's 384×798 panel: every scale from 0.75× to 1.5× streamed the same
# 600×1247 window, Sill.log 2026-12-18), the presses that take it back, and the menu keys pressed.
#   Tests/checks/app-zoom/run.sh             compile and run the check
#   Tests/checks/app-zoom/run.sh --mutants   one-line mutants of AppZoom.swift; each must fail it
here="$(cd "$(dirname "$0")" && pwd)"
source "$here/../common.sh"
if [ "${1:-}" = "--mutants" ]; then run_mutants python3 "$here/mutants.py"; exit; fi
rm -f "$out/check"
swiftc -O Sources/SillHost/AppZoom.swift Sources/SillHost/CaptureScale.swift "$here/main.swift" -o "$out/check"
"$out/check"
