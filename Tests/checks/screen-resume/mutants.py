"""Mutants of ScreenResume.swift: each changes it in one place, is compiled with the check by build.sh and
must make it fail. usage: mutants.py WORKTREE"""
import os, subprocess, sys, tempfile
WT = sys.argv[1]; HERE = os.path.dirname(os.path.abspath(__file__))
F = os.path.join(WT, "Sources/SillClientCore/ScreenResume.swift")
MUTANTS = [
    ("no expiry", "return age < 0 || age > keepFor", "return age < 0"),
    ("a clock set back is fine", "return age < 0 || age > keepFor", "return age > keepFor"),
    ("an off-by-one at keepFor", "age > keepFor", "age >= keepFor"),
    ("expiry not planned on", "guard !expired(memory, now: now) else { return nothing }", ""),
    ("an empty session wipes another Mac's", "        guard let stored, !sameMac(stored, macID: macID, macName: macName) else { return nil }\n        return stored\n    }\n\n    /// A Disconnect", "        return nil\n    }\n\n    /// A Disconnect"),
    ("an empty session keeps its own Mac's", "    public static func kept(_ stored: Memory?, ended: Memory?, macID: String?, macName: String) -> Memory? {\n        if let ended { return ended }\n        guard let stored, !sameMac(stored, macID: macID, macName: macName) else { return nil }", "    public static func kept(_ stored: Memory?, ended: Memory?, macID: String?, macName: String) -> Memory? {\n        if let ended { return ended }\n        guard let stored else { return nil }"),
    ("a Disconnect wipes every Mac's", "        guard !macName.isEmpty || !(macID ?? \"\").isEmpty else { return nil }\n        guard let stored, !sameMac(stored, macID: macID, macName: macName) else { return nil }\n        return stored\n    }\n\n    /// The window", "        return nil\n    }\n\n    /// The window"),
    ("a nameless Disconnect keeps all", "        guard !macName.isEmpty || !(macID ?? \"\").isEmpty else { return nil }\n        guard let stored, !sameMac", "        guard let stored, !sameMac"),
    ("any Mac's memory", "guard let memory, sameMac(memory, macID: macID, macName: macName) else { return nothing }", "guard let memory else { return nothing }"),
    ("the ID ignored", "if let a = memory.macID, let b = macID, !a.isEmpty, !b.isEmpty { return a == b }", ""),
    ("empty names match", "return !macName.isEmpty && memory.macName == macName", "return memory.macName == macName"),
    ("the ID's app not checked", "if let w = windows.first(where: { $0.id == id && $0.bundleID == bundleID }) { return w.id }", "if let w = windows.first(where: { $0.id == id }) { return w.id }"),
    ("no title match", "if let w = app.first(where: { $0.title == title }) { return w.id }", ""),
    ("any of the app's windows", "return app.count == 1 ? app[0].id : nil", "return app.first?.id"),
    ("an empty bundle ID's titles", "let app = windows.filter { $0.bundleID == bundleID && !bundleID.isEmpty }", "let app = windows.filter { $0.bundleID == bundleID }"),
    ("a pick over another device's stream", "if active != .none {", "if false {"),
    ("full screen for another source", "fullScreenFor: memory.fullScreen && active == found ? found : nil)", "fullScreenFor: memory.fullScreen ? active : nil)"),
    ("full screen always", "return Plan(pick: found, fullScreenFor: memory.fullScreen ? found : nil)", "return Plan(pick: found, fullScreenFor: found)"),
    ("nothing streaming keeps the Desktop", "        case .none:\n            return nil\n        case .desktop:", "        case .none:\n            return Memory(macID: macID, macName: macName, source: .desktop, fullScreen: fullScreen, endedAt: now)\n        case .desktop:"),
    ("full screen not kept", "return Memory(macID: macID, macName: macName, source: .desktop, fullScreen: fullScreen, endedAt: now)", "return Memory(macID: macID, macName: macName, source: .desktop, fullScreen: false, endedAt: now)"),
    ("an unnamed Mac kept", "fullScreen: Bool, now: TimeInterval) -> Memory? {\n        guard !macName.isEmpty || !(macID ?? \"\").isEmpty else { return nil }", "fullScreen: Bool, now: TimeInterval) -> Memory? {"),
]
caught = 0
for name, old, new in MUTANTS:
    src = open(F).read()
    if src.count(old) != 1:
        print(f"{name}: NOT APPLIED (pattern found {src.count(old)} times)"); continue
    with tempfile.TemporaryDirectory() as t:
        mf = os.path.join(t, "ScreenResume.swift"); open(mf, "w").write(src.replace(old, new, 1))
        exe = os.path.join(t, "c")
        subprocess.run([os.path.join(HERE, "build.sh"), WT, exe, mf], capture_output=True, text=True)
        if not os.path.exists(exe): print(f"{name}: did not compile"); continue
        r = subprocess.run([exe], capture_output=True, text=True, timeout=300)
        failed = [l for l in r.stdout.splitlines() if l.startswith("FAIL")]
        if r.returncode != 0:
            caught += 1
            print(f"{name}: caught ({failed[0][:90] if failed else f'exit status {r.returncode}'})")
        else:
            print(f"{name}: NOT CAUGHT")
print(f"mutants caught: {caught} of {len(MUTANTS)}")
sys.exit(0 if caught == len(MUTANTS) else 1)
