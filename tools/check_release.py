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
        if arguments.write_notes:
            Path(arguments.write_notes).write_text(notes, encoding="utf-8")
            print(f"wrote release notes to {arguments.write_notes}")
        else:
            print()
            print(notes, end="")
    return 0


if __name__ == "__main__":
    sys.exit(main())
