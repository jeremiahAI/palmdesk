# `screen-resume`

**Checks:** what the screen showed when a session ended by itself and how the next session to the same Mac shows it again (the device in the background past the Mac's 4 s drain, a reconnect, a relaunch): what is kept (a window by its ID, app and title; the Desktop; full screen; nothing for nothing streaming, an unlisted window or no Mac name), which Mac it belongs to (the saved ID when both know one, else the name), when it is too old or from the future, the window found again (its ID, else its app's window with its title, else the app's only window, else none, never another app's), the pick only when nothing streams, full screen only for what was remembered, and the memory's round trip through UserDefaults' bytes

**Compiles:** `Sources/SillClientCore/ScreenResume.swift` with `Sources/StreamProtocol` (`build.sh`)
