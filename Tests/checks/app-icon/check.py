import json
from pathlib import Path
import re
import struct
import subprocess
import tempfile
from xml.etree import ElementTree


def check(condition, message):
    if not condition:
        raise SystemExit(f"FAIL: {message}")


packaging = Path("Packaging")
bundle = packaging / "AppIcon.icon"
check(sorted(packaging.glob("*.icon")) == [bundle], "Press must be the only Icon Composer bundle")
check(not list(Path("iOSClient/Assets.xcassets").glob("**/*.appiconset")),
      "A second app icon is present in the iOS asset catalog")

document = json.loads((bundle / "icon.json").read_text())
check(document["supported-platforms"]["squares"] == "shared",
      "The Press document must support macOS and iOS")
layers = [layer["image-name"] for group in document["groups"] for layer in group["layers"]]
# Icon Composer lists layers top first: the first layer is drawn over the rest.
check(layers == ["Pointer.svg", "Ring.svg", "Background.svg"],
      "The Press document must list the pointer, ring and background, top layer first")
check({path.name for path in (bundle / "Assets").iterdir()} == set(layers),
      "The Icon Composer assets must match its configured layers")

svg_defs = "{http://www.w3.org/2000/svg}defs"


def artwork(path):
    return [ElementTree.tostring(node) for node in ElementTree.parse(path).getroot()
            if node.tag != svg_defs]


master = packaging / "Palmdesk/press.svg"
check([node for name in reversed(layers) for node in artwork(bundle / "Assets" / name)] == artwork(master),
      "Apple's icon layers must reproduce the Press master artwork")

project = Path("iOSClient/Sill.xcodeproj/project.pbxproj").read_text()
check(re.findall(r"ASSETCATALOG_COMPILER_APPICON_NAME\s*=\s*(\w+);", project)
      == ["AppIcon", "AppIcon"], "Debug and Release must select AppIcon")
check("ASSETCATALOG_COMPILER_ALTERNATE_APPICON_NAMES" not in project
      and "ASSETCATALOG_COMPILER_INCLUDE_ALL_APPICON_ASSETS" not in project,
      "The iOS project declares alternate app icons")
check("folder.iconcomposer.icon; name = AppIcon.icon; path = ../Packaging/AppIcon.icon;" in project
      and re.search(r"/\* AppIcon.icon in Resources \*/,", project),
      "iOS must compile the Press document as an Icon Composer resource")
check('doc="$PWD/Packaging/AppIcon.icon"' in Path("Scripts/make-app.sh").read_text(),
      "The Mac packager must compile the same Press document")


def compiled_light_pixels():
    """Compile the document as make-app.sh does and count the pointer's near-white pixels."""
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp)
        subprocess.run(["xcrun", "actool", "--compile", str(out), "--platform", "macosx",
                        "--minimum-deployment-target", "14.0", "--app-icon", "AppIcon",
                        "--output-partial-info-plist", str(out / "partial.plist"),
                        str(bundle.resolve())], check=True, capture_output=True, cwd=tmp)
        subprocess.run(["iconutil", "-c", "iconset", str(out / "AppIcon.icns"),
                        "-o", str(out / "i.iconset")], check=True)
        bmp = out / "icon.bmp"
        subprocess.run(["sips", "-s", "format", "bmp", str(out / "i.iconset/icon_128x128@2x.png"),
                        "--out", str(bmp)], check=True, capture_output=True)
        data = bmp.read_bytes()
        offset, width, height = (struct.unpack_from("<I", data, 10)[0],
                                 *struct.unpack_from("<ii", data, 18))
        depth = struct.unpack_from("<H", data, 28)[0] // 8
        row = (width * depth + 3) // 4 * 4
        light = 0
        for y in range(abs(height)):
            for x in range(width):
                b, g, r = data[offset + y * row + x * depth: offset + y * row + x * depth + 3]
                light += r > 220 and g > 200 and b > 180
        return light


# The background alone has almost no near-white pixels; the pointer drawn over it has thousands.
check(compiled_light_pixels() > 2000,
      "The compiled icon shows only its background: the pointer and ring are hidden")

subprocess.run(["plutil", "-lint", "iOSClient/Sill.xcodeproj/project.pbxproj"], check=True)
print("PASS: Press is the sole Apple app icon")
