#!/bin/bash
# Full screen's controls handle (Sources/SillClientCore/ControlsHandlePolicy.swift): snapping to the nearest
# edge, placing clear of the home indicator and the sensor housing, the row's place, fading, the zoom label and
# the remembered spot. Android's ControlsHandlePolicyTest checks the same numbers.
#   Tests/checks/controls-handle/run.sh             compile and run the check
#   Tests/checks/controls-handle/run.sh --mutants   one-line mutants of ControlsHandlePolicy.swift; each must fail it
here="$(cd "$(dirname "$0")" && pwd)"
source "$here/../common.sh"
if [ "${1:-}" = "--mutants" ]; then run_mutants python3 "$here/mutants.py" "$root"; exit; fi
python3 "$here/../module.py" "$name" "$root" "$out/check"
