// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "Sill",
    platforms: [.macOS(.v14), .iOS(.v17)],
    products: [
        .library(name: "SillClientCore", targets: ["SillClientCore"]),
        .library(name: "StreamProtocol", targets: ["StreamProtocol"]),
        // The sound's code both apps share: AAC-ELD's encoder and decoder, the packetizer and the
        // playout. The iOS project links it beside StreamProtocol; SillHostCore depends on it.
        .library(name: "SillAudio", targets: ["SillAudio"]),
        // The CLI keeps the product name SillHost, so `swift run -c release SillHost …` and
        // .build/release/SillHost are what they always were.
        .executable(name: "SillViewer", targets: ["SillViewer"]),
        .executable(name: "SillHost", targets: ["SillHostCLI"]),
        // Sill.app's executable. Scripts/make-app.sh wraps it into the bundle and signs it.
        .executable(name: "SillMenuBar", targets: ["SillMenuBar"]),
        // No product for SillHostCore: the iOS project links this package and must never see it.
    ],
    targets: [
        .testTarget(
            name: "WireFixtureTests", dependencies: ["StreamProtocol", "SillClientCore", "SillViewerKit"], path: "Tests",
            exclude: ["checks", "duorig", "keyrig", "touchrig", "update-harness"],
            sources: ["WireFixtureTests.swift", "ClientCoreTests.swift", "ViewerInputTests.swift", "ViewerPresentationTests.swift", "AppPresenceTests.swift", "ViewerSyncTests.swift", "SourcePickerTests.swift", "ViewerSettingsTests.swift", "ViewerFilesTests.swift", "ViewerLinkStatusTests.swift", "ViewerTextSizeTests.swift", "ViewerGroupsTests.swift", "ViewerRecordingTests.swift", "AppSearchTests.swift", "RecentWindowsTests.swift"], resources: [.copy("Fixtures/wire")]
        ),
        .target(name: "SillViewerKit", dependencies: ["SillClientCore", "StreamProtocol"]),
        .executableTarget(name: "SillViewer", dependencies: ["SillViewerKit", "SillClientCore", "StreamProtocol"]),
        .target(name: "StreamProtocol"),
        .target(name: "SillClientCore", dependencies: ["StreamProtocol", "SillAudio"]),
        // AudioToolbox and Foundation only, and nothing of the wire, so the checks and the sound's
        // harness compile its files as they are (Tests/checks/audio-*, Scripts/audio).
        .target(name: "SillAudio"),
        // The Mac host itself (capture, encode, network, input, virtual display), shared by the CLI
        // and the menu bar app; they reach it through `package` access. The folder keeps its old
        // name (Sources/SillHost) so the paths in the docs and the VirtualDisplayProbe symlink to
        // ../SillHost/VirtualDisplay.swift stay valid.
        .target(name: "SillHostCore", dependencies: ["StreamProtocol", "SillAudio"], path: "Sources/SillHost"),
        // The command-line host: flags, the run loop, the Terminal permission hint.
        .executableTarget(name: "SillHostCLI", dependencies: ["SillHostCore", "StreamProtocol"]),
        // One Mac app: host status and settings, Devices and viewer windows.
        .executableTarget(name: "SillMenuBar", dependencies: ["SillHostCore", "StreamProtocol", "SillViewerKit"]),
        // Milestone 3 spike: virtual display + window move + capture. Its VirtualDisplay.swift
        // is a symlink to the host's copy. Not shipped.
        .executableTarget(name: "CaptureProbe"),
        .executableTarget(name: "VirtualDisplayProbe"),
        // Step 0 of docs/pencil-pressure-plan.md: posts test strokes of synthesized tablet events
        // (PenEvents), to see whether drawing apps take their pressure and tilt. Posts to the Mac
        // only with --post-to-this-mac. Not shipped.
        .executableTarget(name: "PenProbe", dependencies: ["SillHostCore"]),
    ]
)
