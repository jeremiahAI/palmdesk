#!/bin/bash
# Run once on the owner's Mac, with a directory on a private encrypted volume.
# Public keys are printed; the private keys are written only to files.
set -euo pipefail
umask 077

usage() { echo "Usage: $0 [--windows] DIRECTORY" >&2; exit 2; }
windows=0
if [ "${1:-}" = --windows ]; then windows=1; shift; fi
[ "$#" = 1 ] || usage
mkdir -p "$1"
directory="$(cd "$1" && pwd)"

# CryptoKit's Ed25519 rawRepresentation is the same 32-byte seed used by ring.
# macOS signers read it as base64 text; the Windows signer reads raw bytes.
swift - "$directory" "$windows" <<'SWIFT'
import CryptoKit
import Foundation

let directory = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
let windows = CommandLine.arguments[2] == "1"
let names = windows ? ["windows-update"] : ["release", "nightly"]

for name in names {
    for suffix in [".key", ".pub"] {
        let path = directory.appendingPathComponent(name + suffix)
        guard !FileManager.default.fileExists(atPath: path.path) else {
            throw CocoaError(.fileWriteFileExists, userInfo: [NSFilePathErrorKey: path.path])
        }
    }
}

for name in names {
    let key = Curve25519.Signing.PrivateKey()
    let publicKey = key.publicKey.rawRepresentation.base64EncodedString()
    let privateBytes = windows ? key.rawRepresentation : Data(key.rawRepresentation.base64EncodedString().utf8)
    let privatePath = directory.appendingPathComponent(name + ".key")
    let publicPath = directory.appendingPathComponent(name + ".pub")
    try privateBytes.write(to: privatePath, options: .withoutOverwriting)
    try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: privatePath.path)
    try Data((publicKey + "\n").utf8).write(to: publicPath, options: .withoutOverwriting)
    try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: publicPath.path)
    print("\(name) public key: \(publicKey)")
    if windows {
        print("windows/src/update/manifest.rs:")
        print("pub const RELEASE_KEYS: &[&str] = &[\"\(publicKey)\"];")
    } else {
        print("Sources/SillMenuBar/UpdateManifest.swift:")
        print("    static let \(name)Keys: [String] = [\"\(publicKey)\"]")
    }
}
SWIFT
