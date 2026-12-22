# `mic-button`

**Checks:** the Mic button (`Sources/SillClientCore/MicController.swift`), with a Mac, a microphone and a clock made here: hidden for an older Mac, "not set up" for one without its microphone; the permission asked once and the tap going on only with the screen in front again; on only once the Mac says this tap is its input, and off after 5 s without that; held for 10 s in the background or without a connection, the same tap going on after, and off past it, a frozen app included; off at once and saying why when turned off, left, locked, taken by another device or by a call; the mode kept and changed while on; the screen awake while it is on; one window at a time. Android's `MicControllerTest` is the same list

**Compiles:** `Sources/SillClientCore/MicController.swift` and `MicrophoneSender.swift` with `Sources/SillAudio` and `Sources/StreamProtocol` (`module.txt`)
