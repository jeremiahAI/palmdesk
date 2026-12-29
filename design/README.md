# Design sources

- `Packaging/Palmdesk/touch.svg` is the app icon master: the Touch mark in mint
  (#A9F0C8) on pine (#0C3B2B). Its background and mark form the layers of
  `Packaging/AppIcon.icon`, shared by macOS and iOS. Mac packaging compiles
  the document into `Assets.car` and `AppIcon.icns`.
- `Packaging/Palmdesk/touch-tray.svg` is the transparent one-colour mark, drawn
  1.2 times its size so the top right corner is free for a state's sign. The
  macOS status item draws it as a template (`StatusGlyph`).
- Android's adaptive icon (`android/app/src/main/res/drawable/ic_launcher_*.xml`)
  and the Windows icons (`windows/assets/*.ico`) are the same mark on the same
  pine. Below 21 pixels the pointer stays whole with a clear line round it;
  from 21 to 32 it is a little larger; above that the pointer and the touch
  trade colours where they meet.
- `DMGBackground.svg` — the window of Sill.dmg, the Mac download: 660 x 400
  points of white, an arrow from where Sill.app sits (170, 180) to
  Applications (490, 180), and "To install Sill, drag
  it to Applications." under them. `Scripts/make-dmg.sh` renders it with Quick
  Look at 1x and 2x into one TIFF and puts the icons on it with a `.DS_Store`;
  moving either icon means changing the SVG's arrow and the script's `--item`
  lines together (`Tests/checks/dmg-layout` holds the same numbers). Keep
  every edge white: the window is sized for macOS 27's title bar, so under
  macOS 14's and 15's shorter one it shows 4 points below the picture.
