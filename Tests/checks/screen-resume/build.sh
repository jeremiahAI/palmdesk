#!/bin/bash
# usage: build.sh WT OUT [ScreenResume.swift override]
# Compiles ScreenResume.swift with StreamProtocol's sources as one module (its `import StreamProtocol`
# stripped).
WT=$1; OUT=$2; T=$(mktemp -d)
cp "$WT"/Sources/StreamProtocol/*.swift "$T"/
sed '/^import StreamProtocol$/d' "${3:-$WT/Sources/SillClientCore/ScreenResume.swift}" > "$T/ScreenResume.swift"
cp "$(dirname "$0")/main.swift" "$T/main.swift"
swiftc -O "$T"/*.swift -o "$OUT" 2>&1 | grep -E "error" ; rm -rf "$T"
