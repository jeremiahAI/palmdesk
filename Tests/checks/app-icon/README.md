# `app-icon`

**Checks:** Touch is Palmdesk's one app icon: `Packaging/AppIcon.icon` is the only Icon Composer bundle, shared across platforms, with exactly the Mark and Background layers listed top first, as Icon Composer draws them, whose artwork together matches the master `Packaging/Palmdesk/touch.svg`; the compiled icon shows the mint mark over the pine background; the iOS target compiles it as `AppIcon` with no alternate icons and no `.appiconset` left in `iOSClient/Assets.xcassets`; the project references the bundle; and `Scripts/make-app.sh` packages the same document for the Mac app.

**Compiles:** the icon document with `actool`, as `Scripts/make-app.sh` does, to count the mark's mint pixels in the 256-pixel image; otherwise `check.py` reads the icon bundle, the master SVG, `iOSClient/Sill.xcodeproj/project.pbxproj` and `Scripts/make-app.sh` as text.
