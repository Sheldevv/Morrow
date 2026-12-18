#!/usr/bin/env python3
"""Validate release metadata before a GitHub Release is built.

Checks:
  1. The tag has the form vX.Y.Z (optionally with a pre-release suffix).
  2. The version matches `[workspace.package].version` in Cargo.toml.
  3. CHANGELOG.md has a section for that version.
  4. Optional: `--write-notes FILE` writes that CHANGELOG section as the
     release notes body; `--notes` prints it.

No third-party dependencies. Exit status is non-zero when a check fails.
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TAG_PATTERN = re.compile(r"^v(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)$")
HEADING_PATTERN = re.compile(r"^##\s+(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)\b")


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
    raise SystemExit("check_release: [workspace.package].version not found in Cargo.toml")


def changelog_sections() -> dict[str, str]:
    text = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    sections: dict[str, list[str]] = {}
    current: str | None = None
    for line in text.splitlines():
        match = HEADING_PATTERN.match(line)
        if match:
            current = match.group(1)
            sections[current] = [line]
            continue
        if line.startswith("## "):
            current = None
            continue
        if current is not None:
            sections[current].append(line)
    return {version: "\n".join(lines).strip() + "\n" for version, lines in sections.items()}


def release_notes(tag: str, version: str, changelog: str) -> str:
    """Append installation, verification and support notes to the changelog."""
    base = f"https://github.com/Sheldevv/Morrow/releases/download/{tag}"
    return changelog + f"""

## Installation and verification

The Assets section below contains the CLI archives, standalone MorrowVM
runtime archives, VS Code and Zed extension packages, `SHA256SUMS` and
`release-metadata.json`. Download the file for your platform, then verify it
before extracting:

```bash
# Linux (from a directory containing the downloaded archive and SHA256SUMS)
curl -LO {base}/SHA256SUMS
curl -LO {base}/morrow-linux-x86_64.tar.gz
curl -LO {base}/morrowvm-linux-x86_64.tar.gz
sha256sum -c SHA256SUMS --ignore-missing

# macOS (replace linux with macos and use the matching architecture)
shasum -a 256 morrow-macos-aarch64.tar.gz

# Windows PowerShell
Get-FileHash .\\morrow-windows-x86_64.zip -Algorithm SHA256
```

Extract the CLI archive and add its directory to `PATH`; the standalone VM
archive contains `morrowvm` for `morrow build --fused-vm` and direct VM use.

```bash
tar -xzf morrow-linux-x86_64.tar.gz
export PATH="$PWD/morrow-linux-x86_64:$PATH"
morrow --version
morrowvm --version
```

```powershell
Expand-Archive .\\morrow-windows-x86_64.zip -DestinationPath .
.\\morrow-windows-x86_64\\morrow.exe --version
.\\morrow-windows-x86_64\\morrowvm.exe --version
```

| Platform | CLI archive | Runtime archive | Support level |
|---|---|---|---|
| Linux x86_64 | `morrow-linux-x86_64.tar.gz` | `morrowvm-linux-x86_64.tar.gz` | Fully tested |
| Linux ARM64 | `morrow-linux-aarch64.tar.gz` | `morrowvm-linux-aarch64.tar.gz` | Compiled and smoke-tested |
| macOS Intel | `morrow-macos-x86_64.tar.gz` | `morrowvm-macos-x86_64.tar.gz` | Compiled and smoke-tested |
| macOS Apple silicon | `morrow-macos-aarch64.tar.gz` | `morrowvm-macos-aarch64.tar.gz` | Compiled and smoke-tested |
| Windows x86_64 | `morrow-windows-x86_64.zip` | `morrowvm-windows-x86_64.zip` | Compiled and smoke-tested |

Install editor extensions with
`code --install-extension morrow-vscode-{version}.vsix` (VS Code) or the Zed
extension package `morrow-zed-{version}.tar.gz` / `.json`.

Build from source with a stable Rust toolchain and a C11 compiler:

```bash
git clone https://github.com/Sheldevv/Morrow.git
cd Morrow
cargo build --release --workspace --bins
./target/release/morrow --version
```

## True VM-fused builds in {version}

`morrow build --fused-vm [FILE]` combines a prebuilt target MorrowVM runtime
with the embedded MPK payload for the host runtime target by default. Use
`--target linux-x86_64`, repeated `--target NAME` values or `--target all` for
the five targets above, plus `--release`, `--asset`/`--assets`, `--offline`,
`--no-download` and `--runtime-tag`. Pure-Morrow programs and applications
with packaged C libraries work without a local C compiler, cross-compiler or
SDK. For C libraries, each dependency needs a prebuilt shared library for the
target under `native/<platform>/`; static-only or missing target libraries
fail clearly. Runtime FFI supports scalar integers/floats, booleans, chars,
strings, text lists, integer arrays/pointers and `void *`; structs by value,
callbacks, variadic calls and non-char pointer returns are not supported and
report an explicit error. See `docs/cli.md` and `docs/libraries.md` in the
repository, or the website documentation, for the complete reference and
compatibility limits.

Runtime downloads use this release's tag (`{tag}`) by default, verify SHA-256
against release metadata, and cache the extracted runtime under the Morrow
cache. Supported platforms are listed in the table above; unsupported
platforms have no release artifact and are not available for `--fused-vm`.
"""


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--tag", required=True, help="release tag, for example v0.6.0")
    parser.add_argument("--write-notes", metavar="FILE", help="write release notes for this version")
    parser.add_argument("--notes", action="store_true", help="print release notes for this version")
    arguments = parser.parse_args()

    errors: list[str] = []
    tag_match = TAG_PATTERN.match(arguments.tag)
    if not tag_match:
        errors.append(f"tag `{arguments.tag}` is not of the form vX.Y.Z")
        tag_version = None
    else:
        tag_version = tag_match.group(1)

    version = workspace_version()
    if tag_version is not None and tag_version != version:
        errors.append(
            f"tag `{arguments.tag}` does not match workspace version `{version}`"
        )

    sections = changelog_sections()
    notes = sections.get(version)
    if notes is None:
        errors.append(f"CHANGELOG.md has no `## {version}` section")

    if errors:
        for error in errors:
            print(f"check_release: {error}", file=sys.stderr)
        return 1

    print(f"release metadata ok: tag {arguments.tag} matches version {version}")
    if notes is not None and (arguments.notes or arguments.write_notes):
        notes = release_notes(arguments.tag, version, notes)
        if arguments.write_notes:
            Path(arguments.write_notes).write_text(notes, encoding="utf-8")
            print(f"wrote release notes to {arguments.write_notes}")
        else:
            print()
            print(notes, end="")
    return 0


if __name__ == "__main__":
    sys.exit(main())
