#!/bin/bash
# The Mic button from a tap to off (Sources/SillClientCore/MicController.swift), with a Mac, a microphone and a clock
# made in main.swift, and StreamProtocol's rules as the app runs them: asked, connecting, on, held, off and why.
#   Tests/checks/mic-button/run.sh             compile and run the check
#   Tests/checks/mic-button/run.sh --mutants   one-line mutants of the controller; each must fail it
here="$(cd "$(dirname "$0")" && pwd)"
source "$here/../common.sh"
if [ "${1:-}" = "--mutants" ]; then run_mutants python3 "$here/mutants.py" "$root"; exit; fi
python3 "$here/../module.py" "$name" "$root" "$out/check"
