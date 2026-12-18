#!/bin/bash
# ScreenResume (SillClientCore): what a session that ended by itself streamed, and whether the controls
# were hidden, and how the next session to the same Mac shows it again (a return from the background, a
# reconnect, a relaunch), with its fallbacks.
# Compiled with StreamProtocol's sources as one module (build.sh strips `import StreamProtocol`).
#   Tests/checks/screen-resume/run.sh             compile and run the check
#   Tests/checks/screen-resume/run.sh --mutants   one-line mutants of ScreenResume.swift; each must fail it
here="$(cd "$(dirname "$0")" && pwd)"
source "$here/../common.sh"
if [ "${1:-}" = "--mutants" ]; then run_mutants python3 "$here/mutants.py" "$root"; exit; fi
rm -f "$out/check"
"$here/build.sh" "$root" "$out/check"
[ -x "$out/check" ] || { echo "$name: did not compile" >&2; exit 1; }
"$out/check"
