#!/usr/bin/env python3
"""Validate the Morrow example programs.

Current examples come from `examples/manifest.tsv`. Each line is:

    name<TAB>mode<TAB>args<TAB>expected-output

`mode` is `run`, `test` or `check`. `args` is `-` for none; otherwise it is a
space-separated argument list passed after `--`. The expected file is compared
byte for byte with stdout for `run` and `test`.

Every top-level `examples/*.morrow` must be listed; a new example that is not
in the manifest fails the coverage check. Historical programs in
`examples/v0.1/` are never part of the current set. Pass `--historical` to
type-check them too, without running them.

Failures distinguish syntax/type errors (`error[...]`), runtime panics
(exit 101), uncaught runtime errors (`error: ...`, exit 1), and unexpected
output. Exit status is non-zero when any example fails. No third-party
dependencies.
"""

from __future__ import annotations

import argparse
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BINARY = ROOT / "target" / "debug" / "morrow"
MANIFEST = ROOT / "examples" / "manifest.tsv"
HISTORICAL = ROOT / "examples" / "v0.1"


class Failure(Exception):
    pass


def read_manifest() -> list[tuple[str, str, list[str], Path | None]]:
    entries: list[tuple[str, str, list[str], Path | None]] = []
    seen: set[str] = set()
    for number, raw in enumerate(MANIFEST.read_text(encoding="utf-8").splitlines(), start=1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        fields = raw.split("\t")
        if len(fields) != 4:
            raise Failure(f"manifest.tsv:{number}: expected 4 tab-separated fields")
        name, mode, args, expected = fields
        if mode not in {"run", "test", "check"}:
            raise Failure(f"manifest.tsv:{number}: unknown mode `{mode}`")
        if name in seen:
            raise Failure(f"manifest.tsv:{number}: duplicate example `{name}`")
        seen.add(name)
        source = ROOT / "examples" / f"{name}.morrow"
        if not source.exists():
            raise Failure(f"manifest.tsv:{number}: missing {source.relative_to(ROOT)}")
        expected_path = None if expected == "-" else ROOT / expected
        if expected_path is not None and not expected_path.exists():
            raise Failure(
                f"manifest.tsv:{number}: missing expected file {expected_path.relative_to(ROOT)}"
            )
        entries.append((name, mode, [] if args == "-" else args.split(), expected_path))
    return entries


def check_coverage(entries: list[tuple[str, str, list[str], Path | None]]) -> None:
    listed = {name for name, _, _, _ in entries}
    files = {path.stem for path in (ROOT / "examples").glob("*.morrow")}
    missing = sorted(files - listed)
    if missing:
        raise Failure(
            "examples missing from manifest.tsv: " + ", ".join(missing)
        )


def failure_reason(returncode: int, stderr: str) -> str:
    if "error[" in stderr:
        return "syntax or type error"
    if returncode == 101 or "panicked at" in stderr:
        return "runtime panic"
    if "error:" in stderr:
        return "uncaught runtime error"
    return f"command failed (exit {returncode})"


def run_example(name: str, mode: str, args: list[str], expected: Path | None) -> None:
    source = f"examples/{name}.morrow"
    command = [str(BINARY), mode, source]
    if mode == "run" and args:
        command.append("--")
        command.extend(args)
    try:
        result = subprocess.run(
            command,
            cwd=ROOT,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=30,
        )
    except subprocess.TimeoutExpired as error:
        raise Failure(f"{name}: timed out after {error.timeout} seconds") from error

    if result.returncode != 0:
        detail = (result.stderr or result.stdout).strip().splitlines()
        reason = failure_reason(result.returncode, result.stderr)
        raise Failure(f"{name}: {reason} (exit {result.returncode})\n  " + "\n  ".join(detail[:12]))

    if expected is not None:
        wanted = expected.read_text(encoding="utf-8")
        if result.stdout != wanted:
            raise Failure(
                f"{name}: unexpected output\n"
                f"  expected: {wanted!r}\n"
                f"  actual:   {result.stdout!r}"
            )


def check_historical() -> int:
    count = 0
    for source in sorted(HISTORICAL.glob("*.morrow")):
        result = subprocess.run(
            [str(BINARY), "check", str(source.relative_to(ROOT))],
            cwd=ROOT,
            capture_output=True,
            text=True,
            timeout=30,
        )
        if result.returncode != 0:
            detail = (result.stderr or result.stdout).strip().splitlines()
            raise Failure(
                f"{source.name}: historical program no longer type-checks\n  "
                + "\n  ".join(detail[:12])
            )
        count += 1
    return count


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--historical",
        action="store_true",
        help="also type-check examples/v0.1, without running it",
    )
    options = parser.parse_args()

    if not BINARY.exists():
        print(f"missing {BINARY.relative_to(ROOT)}; run `cargo build` first", file=sys.stderr)
        return 2

    (ROOT / "target").mkdir(parents=True, exist_ok=True)

    try:
        entries = read_manifest()
        check_coverage(entries)
        for name, mode, args, expected in entries:
            run_example(name, mode, args, expected)
        historical = check_historical() if options.historical else 0
    except Failure as error:
        print(f"example check failed: {error}", file=sys.stderr)
        return 1

    print(f"current examples: {len(entries)} passed")
    if options.historical:
        print(f"historical examples: {historical} type-checked")
    return 0


if __name__ == "__main__":
    sys.exit(main())
