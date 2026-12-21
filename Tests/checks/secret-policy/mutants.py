import os, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import module
p = "Sources/SillHost/SecretPolicy.swift"
mutants = [
    ("any layer", p, "w.layer >= minLayer,", "true,"),
    ("no size floor", p, "w.bounds.width >= minSide, w.bounds.height >= minSide", "true"),
    ("no display", p, "displays.first { $0.frame.contains(mid) }?.id", "nil"),
    ("older devices opted in", p, "(hello.secrets ?? 0)", "(hello.secrets ?? 1)"),
    ("later generation refused", p, ">= SystemPrompt.generation", "== SystemPrompt.generation"),
    ("empty allowed", p, "guard !text.isEmpty,", "guard true,"),
    ("no length cap", p, "text.count <= SecretText.maxCharacters", "true"),
    ("control characters allowed", p, "!text.unicodeScalars.contains(where: { $0.properties.generalCategory == .control })", "true"),
    ("no rate limit", p, "sinceLast < SecretText.minInterval", "false"),
    ("lock screen refused", p, "if r.lockScreen { return nil }", ""),
    ("secure input alone", p, "r.secureInput, r.sheetUp || r.focusedSecure", "r.secureInput"),
    ("no secure input needed", p, "r.secureInput, r.sheetUp || r.focusedSecure", "r.sheetUp || r.focusedSecure"),
    ("touch id owner dropped", p, '"coreautha": .touchID,', ""),
]
sys.exit(0 if module.mutate("secret-policy", mutants, sys.argv[1]) else 1)
