# `keyboard-slide`

**Checks:** full screen's picture sliding above the keyboard instead of the Mac's window being resized: no slide while the field shows above the keyboard, the least slide that lifts a field under it, never more than the keyboard covers, none without a keyboard, an anchor in view keeping the current slide (no jitter while typing), a caret below or above the view moving it by the least, never below zero; and the anchor: the whole field when it fits, the caret in a taller field, else the pressed line, else the field's top. Android's `KeyboardSlideTest` checks the same numbers.

**Compiles:** `Sources/SillClientCore/KeyboardSlide.swift` alone, via `module.txt`.
