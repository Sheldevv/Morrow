#!/usr/bin/env python3
"""Build SHA256SUMS and machine-readable release metadata for a release.

Scans a directory of built archives named like the published downloads:

    morrow-<platform>-<arch>.(tar.gz|zip)
    morrowvm-<platform>-<arch>.(tar.gz|zip)
    morrow-vscode-<version>.vsix
    morrow-zed-<version>.tar.gz

and writes:

    <dist>/SHA256SUMS
    <dist>/release-metadata.json   (schema `morrow-release-metadata-v1`)

The support tier is derived from the platform and architecture. Only
artifacts that were actually built are listed. No third-party dependencies.
"""

from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import os
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NAME_PATTERN = re.compile(
    r"^(morrow|morrowvm)-(linux|macos|windows)-(x86_64|aarch64)\.(tar\.gz|zip)$"
)
IDE_PATTERN = re.compile(
    r"^morrow-(vscode|zed)-(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)\.(vsix|tar\.gz)$"
)
TIERS = {
    ("linux", "x86_64"): "fully-tested",
    ("linux", "aarch64"): "compiled-and-smoke-tested",
    ("macos", "x86_64"): "compiled-and-smoke-tested",
    ("macos", "aarch64"): "compiled-and-smoke-tested",
    ("windows", "x86_64"): "compiled-and-smoke-tested",
}
ARCHIVE_EXTENSIONS = (".tar.gz", ".zip", ".vsix")


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(65536), b""):
            digest.update(chunk)
    return digest.hexdigest()


def workspace_version() -> str:
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    in_package = False
    for line in text.splitlines():
        stripped = line.strip()
        if stripped.startswith("["):
            in_package = stripped == "[workspace.package]"
            continue
        if in_package:
            match = re.match(r'^version(?:\.workspace)?\s*=\s*"([^"]+)"', stripped)
            if match:
                return match.group(1)
    raise SystemExit("build_release_metadata: workspace version not found")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--dist", required=True, help="directory with built archives")
    parser.add_argument("--version", help="release version (defaults to workspace version)")
    parser.add_argument("--tag", help="release tag (defaults to v<version>)")
    parser.add_argument("--output", help="metadata output path (defaults to <dist>/release-metadata.json)")
    parser.add_argument("--base-url", default="", help="optional download base URL prefix")
    arguments = parser.parse_args()

    dist = Path(arguments.dist)
    if not dist.is_dir():
        print(f"build_release_metadata: `{dist}` is not a directory", file=sys.stderr)
        return 1
    version = arguments.version or workspace_version()
    tag = arguments.tag or f"v{version}"
    output = Path(arguments.output) if arguments.output else dist / "release-metadata.json"

    files = sorted(
        path for path in dist.iterdir()
        if path.is_file() and path.name.endswith(ARCHIVE_EXTENSIONS)
    )
    artifacts = []
    problems = []
    for path in files:
        match = NAME_PATTERN.match(path.name)
        if match:
            component, platform, arch, extension = match.groups()
            tier = TIERS.get((platform, arch), "experimental")
            artifacts.append(
                {
                    "name": path.name,
                    "component": "morrow-cli" if component == "morrow" else "morrowvm",
                    "file": path.name,
                    "format": "tar.gz" if extension == "tar.gz" else "zip",
                    "platform": platform,
                    "arch": arch,
                    "sha256": sha256_file(path),
                    "size": path.stat().st_size,
                    "tier": tier,
                    "supported": tier != "experimental",
                    "url": f"{arguments.base_url.rstrip('/')}/{path.name}" if arguments.base_url else "",
                }
            )
            continue
        ide_match = IDE_PATTERN.match(path.name)
        if ide_match:
            editor, ide_version, extension = ide_match.groups()
            if ide_version != version:
                problems.append(
                    f"IDE artifact `{path.name}` has version `{ide_version}`, expected `{version}`"
                )
                continue
            artifacts.append(
                {
                    "name": path.name,
                    "component": "vscode-extension" if editor == "vscode" else "zed-extension",
                    "file": path.name,
                    "format": "vsix" if extension == "vsix" else "tar.gz",
                    "platform": "any",
                    "arch": "any",
                    "sha256": sha256_file(path),
                    "size": path.stat().st_size,
                    "tier": "compiled-and-smoke-tested",
                    "supported": True,
                    "url": f"{arguments.base_url.rstrip('/')}/{path.name}" if arguments.base_url else "",
                }
            )
            continue
        problems.append(f"unexpected artifact name `{path.name}`")
    if problems:
        for problem in problems:
            print(f"build_release_metadata: {problem}", file=sys.stderr)
        return 1
    if not artifacts:
        print(f"build_release_metadata: no archives found in `{dist}`", file=sys.stderr)
        return 1

    checksum_lines = [f"{artifact['sha256']}  {artifact['file']}" for artifact in artifacts]
    (dist / "SHA256SUMS").write_text("\n".join(checksum_lines) + "\n", encoding="utf-8")

    metadata = {
        "schema": "morrow-release-metadata-v1",
        "version": version,
        "tag": tag,
        "generated_at": datetime.datetime.now(datetime.timezone.utc)
        .replace(microsecond=0)
        .isoformat()
        .replace("+00:00", "Z"),
        "release_url": f"https://github.com/Sheldevv/Morrow/releases/tag/{tag}",
        "checksums_file": "SHA256SUMS",
        "artifacts": artifacts,
        "support_policy": {
            "fully-tested": "Built and passed the full test suite and smoke tests in CI.",
            "compiled-and-smoke-tested": "Built in CI and passed CLI, VM and fused smoke tests, or the architecture check for cross-compiled macOS aarch64.",
            "experimental": "Built but not verified for release use.",
        },
    }
    output.write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {output} with {len(artifacts)} artifact(s) and {dist / 'SHA256SUMS'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
