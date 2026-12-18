# `app-icon`

**Checks:** Press is Palmdesk's one app icon: `Packaging/AppIcon.icon` is the only Icon Composer bundle, shared across platforms, with exactly the Background, Ring and Pointer layers, whose artwork together matches the master `Packaging/Palmdesk/press.svg`; the iOS target compiles it as `AppIcon` with no alternate icons and no `.appiconset` left in `iOSClient/Assets.xcassets`; the project references the bundle; and `Scripts/make-app.sh` packages the same document for the Mac app.

**Compiles:** nothing: `check.py` reads the icon bundle, the master SVG, `iOSClient/Sill.xcodeproj/project.pbxproj` and `Scripts/make-app.sh` as text.
