import json
from pathlib import Path
import re
import subprocess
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
check(layers == ["Background.svg", "Ring.svg", "Pointer.svg"],
      "The Press document must contain the background, ring and pointer in that order")
check({path.name for path in (bundle / "Assets").iterdir()} == set(layers),
      "The Icon Composer assets must match its configured layers")

svg_defs = "{http://www.w3.org/2000/svg}defs"


def artwork(path):
    return [ElementTree.tostring(node) for node in ElementTree.parse(path).getroot()
            if node.tag != svg_defs]


master = packaging / "Palmdesk/press.svg"
check([node for name in layers for node in artwork(bundle / "Assets" / name)] == artwork(master),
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

subprocess.run(["plutil", "-lint", "iOSClient/Sill.xcodeproj/project.pbxproj"], check=True)
print("PASS: Press is the sole Apple app icon")
