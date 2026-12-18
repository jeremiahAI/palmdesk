#!/usr/bin/env python3
"""Local HTTP update feed server for testing Sill Windows updates.

Serves:
  GET /releases/latest                -> GitHub-shaped release JSON
  GET /assets/Palmdesk-Windows.zip        -> release zip from --dir
  GET /assets/Palmdesk-Windows.zip.manifest -> manifest from --dir (optionally with one flipped signature byte)
"""

import argparse
import base64
import json
import os
import subprocess
import tempfile
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


def parse_tag_from_manifest(manifest_bytes: bytes) -> str:
    for line in manifest_bytes.decode("ascii").splitlines():
        if line.startswith("tag "):
            return line[4:]
    raise ValueError("manifest has no tag line")


def corrupt_signature(manifest_bytes: bytes) -> bytes:
    lines = manifest_bytes.decode("ascii").splitlines()
    if not lines or not lines[-1].startswith("signature "):
        raise ValueError("manifest has no trailing signature line")
    sig_b64 = lines[-1][len("signature ") :]
    sig = bytearray(base64.b64decode(sig_b64, validate=True))
    if len(sig) != 64:
        raise ValueError("unexpected Ed25519 signature length")
    sig[0] ^= 0x01
    lines[-1] = "signature " + base64.b64encode(bytes(sig)).decode("ascii")
    return ("\n".join(lines) + "\n").encode("ascii")


def sign_release() -> int:
    """Use the existing Rust pack/sign/verify tool to produce the production feed."""
    parser = argparse.ArgumentParser(description="Package and sign a Windows release.")
    parser.add_argument("--dir", required=True, type=Path, help="Built release payload")
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--signer", required=True, type=Path)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--build", required=True)
    args = parser.parse_args(sys.argv[2:])

    encoded = os.environ.pop("PALMDESK_WINDOWS_UPDATE_KEY", "")
    try:
        seed = base64.b64decode(encoded.strip(), validate=True)
    except ValueError:
        parser.error("PALMDESK_WINDOWS_UPDATE_KEY must be a base64 Ed25519 seed")
    if len(seed) != 32:
        parser.error("PALMDESK_WINDOWS_UPDATE_KEY must decode to exactly 32 bytes")

    args.out.mkdir(parents=True, exist_ok=True)
    zip_path = args.out / "Palmdesk-Windows.zip"
    signer = args.signer.resolve()
    subprocess.run([signer, "pack", args.dir, zip_path], check=True)
    with tempfile.TemporaryDirectory() as directory:
        key_path = Path(directory) / "update.key"
        fd = os.open(key_path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(fd, "wb") as key:
            key.write(seed)
        subprocess.run(
            [signer, "sign", key_path, zip_path, "--tag", args.tag, "--build", args.build],
            check=True,
        )
    subprocess.run(
        [signer, "verify-release", zip_path, args.out / "Palmdesk-Windows.zip.manifest"],
        check=True,
    )
    return 0


def main() -> int:
    if sys.argv[1:2] == ["sign"]:
        return sign_release()

    parser = argparse.ArgumentParser(description="Serve a local Sill Windows update feed.")
    parser.add_argument(
        "--dir",
        required=True,
        type=Path,
        help="Directory containing Palmdesk-Windows.zip and Palmdesk-Windows.zip.manifest",
    )
    parser.add_argument(
        "--bind",
        default="127.0.0.1:8787",
        help="Address to bind as host:port (default: 127.0.0.1:8787)",
    )
    parser.add_argument(
        "--tag",
        default=None,
        help="Override tag_name in releases/latest JSON (default: read from manifest)",
    )
    parser.add_argument(
        "--bad-signature",
        action="store_true",
        help="Flip one byte in the served manifest signature to test signature refusal",
    )
    args = parser.parse_args()

    zip_path = args.dir / "Palmdesk-Windows.zip"
    manifest_path = args.dir / "Palmdesk-Windows.zip.manifest"
    if not zip_path.is_file() or not manifest_path.is_file():
        print(
            f"error: expected {zip_path} and {manifest_path}",
            file=sys.stderr,
        )
        return 1

    if ":" not in args.bind:
        print("error: --bind must be host:port", file=sys.stderr)
        return 1
    host, port_str = args.bind.rsplit(":", 1)
    host_clean = host.strip("[]")
    port = int(port_str)
    base_url = f"http://{host}:{port}"

    raw_manifest = manifest_path.read_bytes()
    served_manifest = corrupt_signature(raw_manifest) if args.bad_signature else raw_manifest
    tag = args.tag or parse_tag_from_manifest(raw_manifest)
    zip_size = zip_path.stat().st_size

    release_json = json.dumps(
        {
            "tag_name": tag,
            "draft": False,
            "prerelease": False,
            "html_url": f"{base_url}/releases/tag/{tag}",
            "assets": [
                {
                    "name": "Palmdesk-Windows.zip",
                    "browser_download_url": f"{base_url}/assets/Palmdesk-Windows.zip",
                    "size": zip_size,
                },
                {
                    "name": "Palmdesk-Windows.zip.manifest",
                    "browser_download_url": f"{base_url}/assets/Palmdesk-Windows.zip.manifest",
                    "size": len(served_manifest),
                },
            ],
        },
        indent=2,
    ).encode("utf-8")

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self) -> None:
            if self.path == "/releases/latest":
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(release_json)))
                self.end_headers()
                self.wfile.write(release_json)
            elif self.path == "/assets/Palmdesk-Windows.zip.manifest":
                self.send_response(200)
                self.send_header("Content-Type", "text/plain; charset=ascii")
                self.send_header("Content-Length", str(len(served_manifest)))
                self.end_headers()
                self.wfile.write(served_manifest)
            elif self.path == "/assets/Palmdesk-Windows.zip":
                self.send_response(200)
                self.send_header("Content-Type", "application/zip")
                self.send_header("Content-Length", str(zip_size))
                self.end_headers()
                with zip_path.open("rb") as f:
                    while chunk := f.read(64 * 1024):
                        self.wfile.write(chunk)
            elif self.path == f"/releases/tag/{tag}":
                body = f"Sill Windows {tag}\n".encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "text/plain; charset=utf-8")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
            else:
                self.send_response(404)
                self.send_header("Content-Length", "0")
                self.end_headers()

    server = ThreadingHTTPServer((host_clean, port), Handler)
    mode = " (BAD SIGNATURE MODE)" if args.bad_signature else ""
    print(f"Serving Sill update feed for {tag}{mode} at {base_url}/releases/latest")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
