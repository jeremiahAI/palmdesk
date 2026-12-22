# `app-icon`

**Checks:** Press is Palmdesk's one app icon: `Packaging/AppIcon.icon` is the only Icon Composer bundle, shared across platforms, with exactly the Pointer, Ring and Background layers listed top first, as Icon Composer draws them, whose artwork together matches the master `Packaging/Palmdesk/press.svg`; the compiled icon shows the pointer over the background; the iOS target compiles it as `AppIcon` with no alternate icons and no `.appiconset` left in `iOSClient/Assets.xcassets`; the project references the bundle; and `Scripts/make-app.sh` packages the same document for the Mac app.

**Compiles:** the icon document with `actool`, as `Scripts/make-app.sh` does, to count the pointer's light pixels in the 256-pixel image; otherwise `check.py` reads the icon bundle, the master SVG, `iOSClient/Sill.xcodeproj/project.pbxproj` and `Scripts/make-app.sh` as text.
