import os, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import module
p = "Sources/SillHost/TextFocusPolicy.swift"
mutants = [
    ("other app leaks", p, "guard belongsToSource else", "guard true else"),
    ("settable alone", p, "valueSettable && axEditable == true", "valueSettable"),
    ("editable alone", p, "valueSettable && axEditable == true", "axEditable == true"),
    ("read-only text role editable", p, "let takesText = axEditable != false && (valueSettable || axEditable == true)", "let takesText = true"),
    ("AXEditable false ignored", p, "let takesText = axEditable != false && ", "let takesText = "),
    ("secure ignored", p, 'subrole == "AXSecureTextField"', 'subrole == "never-secure"'),
    ("old device opted in", p, "(hello.textFocus ?? 0)", "(hello.textFocus ?? 1)"),
    ("future opt-in refused", p, ">= TextFocus.generation", "== TextFocus.generation"),
    ("debounce too short", p, "let delay = 0.120", "let delay = 0.100"),
    ("repeated states sent", p, "guard value != lastSent,", "guard true,"),
    ("candidate does not restart", p, "candidate = value; since = now", "candidate = value; since = 0"),
    ("I-beam overrides AX", p, "ax ?? TextFocus(editable: pointerIsIBeam)", "pointerIsIBeam ? TextFocus(editable: true) : (ax ?? TextFocus(editable: false))"),
    ("I-beam ignored", p, "ax ?? TextFocus(editable: pointerIsIBeam)", "ax ?? TextFocus(editable: false)"),
    ("first read sends none", p, "focus.editable || lastRead", "true"),
    ("second read silent", p, "focus.editable || lastRead", "focus.editable"),
    ("asked every time", p, "if let last = lastAsked[pid], !unanswered || now - last < 5 { return false }", ""),
    ("no re-ask", p, "!unanswered || now - last < 5", "!unanswered || now - last < 500"),
    ("hold missing focus across windows", p, "guard samePlace else", "guard true else"),
    ("silent app closes the keyboard", p, "guard answered.contains(pid) else { return false }", ""),
    ("silence never ends", p, "now - since.at >= Self.limit", "false"),
    ("silence ends early", p, "static let limit = 10.0", "static let limit = 5.0"),
    ("tap keeps the old wait", p, "mutating func tapped() { since = nil }", "mutating func tapped() {}"),
    ("another app's wait counts", p, "guard let since, since.pid == pid else", "guard let since else"),
    ("hold secure focus", p, "return TextFocus(editable: last.editable, field: last.field, caret: last.caret)", "return last"),
    ("caret after break not moved", p, "return caret.offsetBy(dx: 0, dy: caret.height)", "return caret"),
    ("caret moved after any character", p, "guard afterBreak, let breakRect", "guard let breakRect"),
    ("caret moved when already on its line", p, "abs(breakRect.minY - caret.minY) < 0.5", "true"),
    ("frame not offset", "Sources/StreamProtocol/Compatibility.swift", "x: (rect.x - p.x) / p.w", "x: rect.x / p.w"),
    ("frame off picture kept", "Sources/StreamProtocol/Compatibility.swift", "rect.y < p.y + p.h, rect.y + rect.h > p.y else", "true else"),
    ("frames kept when not editable", "Sources/StreamProtocol/Compatibility.swift", "self.field = editable ? field : nil", "self.field = field"),
    ("frame not rounded", "Sources/StreamProtocol/Compatibility.swift", "(v * 1000).rounded() / 1000", "v"),
    ("malformed frame fails decode", "Sources/StreamProtocol/Compatibility.swift", "field: try? c.decodeIfPresent", "field: try c.decodeIfPresent"),
]
sys.exit(0 if module.mutate("text-focus", mutants, sys.argv[1]) else 1)
