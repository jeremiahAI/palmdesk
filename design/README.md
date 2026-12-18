# Design sources

- `Packaging/Palmdesk/press.svg` is the app icon master. Its background, ring
  and pointer form the layers of `Packaging/AppIcon.icon`, shared by macOS
  and iOS. Mac packaging compiles the document into `Assets.car` and
  `AppIcon.icns`.
- `Packaging/Palmdesk/press-tray.svg` is the transparent tray mark. The macOS
  status item uses its ring and pointer in a single-color template.
- `DMGBackground.svg` — the window of Sill.dmg, the Mac download: 660 x 400
  points of white, an arrow from where Sill.app sits (170, 180) to
  Applications (490, 180), and "To install Sill, drag
  it to Applications." under them. `Scripts/make-dmg.sh` renders it with Quick
  Look at 1x and 2x into one TIFF and puts the icons on it with a `.DS_Store`;
  moving either icon means changing the SVG's arrow and the script's `--item`
  lines together (`Tests/checks/dmg-layout` holds the same numbers). Keep
  every edge white: the window is sized for macOS 27's title bar, so under
  macOS 14's and 15's shorter one it shows 4 points below the picture.
