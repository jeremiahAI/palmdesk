"""Mutants of AppZoom.swift (Sources/SillHost): each changes it in one place, is compiled with the check
(main.swift, with CaptureScale.swift for PanelShape) and must make it fail. A mutant that does not compile
is not counted as caught.
usage: mutants.py"""
import os, subprocess, sys
SP = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(SP, "..", "..", ".."))   # the repository
OUT = os.path.join(ROOT, ".build", "checks", "app-zoom")
os.makedirs(OUT, exist_ok=True)
SRC = os.path.join(ROOT, "Sources/SillHost/AppZoom.swift")
SHAPE = os.path.join(ROOT, "Sources/SillHost/CaptureScale.swift")
orig = open(SRC).read()
RATIO = "        let ratio = Double(min(took.width / asked.width, took.height / asked.height))\n"
COUNT = "        let n = (log(ratio) / log(step)).rounded()\n"
CLAMP = "        return Int(min(max(n, 0), Double(maxPresses)))\n"
OFF = "        guard let s = scale ?? (onVirtualDisplay ? 1 : nil), s > 0, s.isFinite else { return nil }\n"
ASK = "        return CGSize(width: (panel.width / s).rounded(), height: (panel.height / s).rounded())\n"
MUTANTS = [
    ("Z1 no zoom at all (the bug: every scale the same picture)", COUNT, "        let n = 0.0\n"),
    ("Z2 the larger side's ratio (past Aa where only one side kept a minimum)", RATIO,
     "        let ratio = Double(max(took.width / asked.width, took.height / asked.height))\n"),
    ("Z3 the width alone", RATIO, "        let ratio = Double(took.width / asked.width)\n"),
    ("Z4 rounded down (short by a press)", COUNT, "        let n = (log(ratio) / log(step)).rounded(.down)\n"),
    ("Z5 rounded up (past by a press)", COUNT, "        let n = (log(ratio) / log(step)).rounded(.up)\n"),
    ("Z6 a step of 1.2 (Chromium's whole zoom level)", "    static let step = 1.0954451150103321\n", "    static let step = 1.2\n"),
    ("Z7 no ceiling", CLAMP, "        return Int(max(n, 0))\n"),
    ("Z8 a smaller window zoomed out", CLAMP, "        return Int(min(n, Double(maxPresses)))\n"),
    ("Z9 regular mode's Off read as 1×", OFF, "        guard let s = Optional(scale ?? 1), s > 0, s.isFinite else { return nil }\n"),
    ("Z10 the virtual display's no scale read as Off", OFF, "        guard let s = scale, s > 0, s.isFinite else { return nil }\n"),
    ("Z11 the panel asked whatever the scale", ASK, "        return panel\n"),
    ("Z12 taken back the wrong way", "    static func change(applied: Int, wanted: Int) -> Int { wanted - applied }\n",
     "    static func change(applied: Int, wanted: Int) -> Int { wanted }\n"),
    ("Z13 Actual Size pressed", '        case "+", "=": return 1\n', '        case "+", "=", "0": return 1\n'),
    ("Z14 any modifiers", "        guard modifiers == 0, let cmdChar else { return nil }\n", "        guard let cmdChar else { return nil }\n"),
    ("Z15 Electron's = not Zoom In", '        case "+", "=": return 1\n', '        case "+": return 1\n'),
    ("Z16 Actual Size whatever the modifiers", '    static func isActualSize(cmdChar: String?, modifiers: Int?) -> Bool { modifiers == 0 && cmdChar == "0" }\n',
     '    static func isActualSize(cmdChar: String?, modifiers: Int?) -> Bool { cmdChar == "0" }\n'),
    ("Z17 Actual Size never found", '    static func isActualSize(cmdChar: String?, modifiers: Int?) -> Bool { modifiers == 0 && cmdChar == "0" }\n',
     '    static func isActualSize(cmdChar: String?, modifiers: Int?) -> Bool { false }\n'),
    ("Z18 covering the display read as full screen (the second bug: Claude at 1987 pt)", "        return !(stageFullScreen && coverage >= 0.9)\n",
     "        return coverage < 0.9\n"),
    ("Z19 AppKit's full screen ignored", "        if axFullScreen { return false }\n", ""),
    ("Z20 the stage's full screen ignored", "        return !(stageFullScreen && coverage >= 0.9)\n", "        return true\n"),
    ("Z21 regular mode zooms windows it did not size", "        guard staged else { return fitted }\n", "        guard staged else { return true }\n"),
    ("Z22 titles must agree even where one is missing", "        guard let axTitle, !axTitle.isEmpty, let serverTitle, !serverTitle.isEmpty else { return true }\n",
     "        guard let axTitle, let serverTitle else { return false }\n"),
    ("Z23 titles ignored (stacked windows mixed up)", "        return axTitle == serverTitle\n", "        return true\n"),
    ("Z24 frames ignored", "        guard framesAgree else { return false }\n", ""),
]
caught = 0
for name, old, new in MUTANTS:
    if orig.count(old) != 1:
        print(f"{name}: NOT APPLIED (pattern found {orig.count(old)} times)"); continue
    src = os.path.join(OUT, "AppZoom.swift")
    open(src, "w").write(orig.replace(old, new, 1))
    exe = os.path.join(OUT, "mutant")
    if os.path.exists(exe): os.remove(exe)
    c = subprocess.run(["swiftc", "-O", src, SHAPE, os.path.join(SP, "main.swift"), "-o", exe], capture_output=True, text=True)
    if c.returncode != 0:
        print(f"{name}: did not compile: {c.stderr.strip().splitlines()[0] if c.stderr.strip() else ''}"); continue
    r = subprocess.run([exe], capture_output=True, text=True, timeout=600)
    failed = [l for l in r.stdout.splitlines() if l.startswith("FAIL")]
    if r.returncode != 0:
        caught += 1
        print(f"{name}: caught ({failed[0][:110] if failed else f'exit {r.returncode}'})")
    else:
        print(f"{name}: NOT CAUGHT")
os.remove(os.path.join(OUT, "AppZoom.swift"))
print(f"{caught} of {len(MUTANTS)} mutants caught")
sys.exit(0 if caught == len(MUTANTS) else 1)
