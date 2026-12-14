import os, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import module
p = "Sources/SillClientCore/KeyboardSlide.swift"
mutants = [
    ("no cap", p, "return min(max(o, free, 0), cap)", "return max(o, free, 0)"),
    ("no margin below", p, "o = anchor.bottom + margin - keyboardTop", "o = anchor.bottom - keyboardTop"),
    ("always recentres", p, "var o = current", "var o: CGFloat = 0"),
    ("top ignored", p, "if anchor.top - o < margin { o = anchor.top - margin }", ""),
    ("tall field anchors", p, "if let field, field.height <= room { return field }", "if let field { return field }"),
    ("press before caret", p, "if let caret { return caret }", ""),
    ("strip ignores its own height", p, "room - keyboard - strip >= room / 3", "room - keyboard >= room / 3"),
    ("strip needs half the room", p, "room - keyboard - strip >= room / 3", "room - keyboard - strip >= room / 2"),
    ("strip without a keyboard", p, "room > 0 && keyboard > 0 &&", "room > 0 &&"),
    ("no anchor resets", p, "guard let anchor else { return min(max(current, free, 0), cap) }", "guard let anchor else { return 0 }"),
    ("no free lift", p, "return min(max(o, free, 0), cap)", "return min(max(o, 0), cap)"),
    ("free lift past the top", p, "min(picture.bottom - (paneHeight - keyboard), picture.top)", "picture.bottom - (paneHeight - keyboard)"),
    ("no free lift without a field", p, "return min(max(current, free, 0), cap)", "return min(max(current, 0), cap)"),
]
sys.exit(0 if module.mutate("keyboard-slide", mutants, sys.argv[1]) else 1)
