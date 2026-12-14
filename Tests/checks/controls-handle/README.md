# `controls-handle`

**Checks:** full screen's controls handle: the nearest edge a drop snaps to and how far along it, a drop off the room, the pill long along its edge, its place clear of the home indicator and the sensor housing (also at the far end of a side), the opened row beside it and inside the room from each edge, fading after 3 idle seconds unless open, the zoom label, and the remembered spot (round trip, nothing stored, a bad edge, NaN, out of range). Android's `ControlsHandlePolicyTest` checks the same numbers.

**Compiles:** `Sources/SillClientCore/ControlsHandlePolicy.swift` with `FullScreenPolicy.swift` (its Insets) and the two layout files that one needs, as one module via `module.txt`.
