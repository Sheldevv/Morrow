#!/usr/bin/env python3
"""Unified Morrow backend conformance harness.

Runs every official runnable example and every feature conformance test with
the four execution models:

  interpreter  `morrow run` (or `morrow test` for test-runner examples)
  bytecode     `morrow build --bytecode` + `morrowvm` (standalone VM)
  fused        `morrow build --fused` and run the fused executable
  native       `morrow build` and run the native executable

For each case the harness compares stdout byte for byte, checks the exit
status, and separates compilation failures from runtime failures. Native
`N001` diagnostics are reported as unsupported (never as passes). Feature
tests may declare `n001` in the `native_expect` column only for documented
native limitations; an unexpected success or a different failure fails the
run.

Feature cases live in `tests/conformance/cases/<name>/` and are copied into a
fresh temporary directory before every backend run. This supports multi-file
programs, `morrow.toml` projects, resource files and filesystem writes without
cross-test interference. Manifest columns (tab separated):

  name  category  args  expected_stdout  expected_exit  native_expect

`args` is `-` or whitespace-separated. `expected_stdout` is a path relative to
the repository root (`-` means empty). `native_expect` is `pass` or `n001`.

`--write-inventory` rewrites `docs/conformance/inventory.json`,
`docs/conformance/examples.md` and `docs/conformance/features.md`.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MORROW = ROOT / "target" / "debug" / "morrow"
MORROWVM = ROOT / "target" / "debug" / "morrowvm"
EXAMPLE_MANIFEST = ROOT / "examples" / "manifest.tsv"
FEATURE_MANIFEST = ROOT / "tests" / "conformance" / "manifest.tsv"
CASE_ROOT = ROOT / "tests" / "conformance" / "cases"
INVENTORY_DIR = ROOT / "docs" / "conformance"
WORK_ROOT = ROOT / "target" / "conformance"
BACKENDS = ["interpreter", "bytecode", "fused", "native"]
BUILD_TIMEOUT = 180
RUN_TIMEOUT = 25


def read_tsv(path: Path, columns: int) -> list[list[str]]:
    rows: list[list[str]] = []
    for number, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), start=1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        fields = raw.split("\t")
        if len(fields) != columns:
            raise SystemExit(f"{path}:{number}: expected {columns} tab-separated fields")
        rows.append([field.strip() for field in fields])
    return rows


def command(args: list[str], cwd: Path, timeout: int) -> tuple[int, str, str]:
    try:
        result = subprocess.run(
            args,
            cwd=cwd,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=timeout,
        )
        return result.returncode, result.stdout, result.stderr
    except subprocess.TimeoutExpired:
        return 124, "", f"timed out after {timeout}s"
    except OSError as error:
        return 127, "", str(error)


def first_diagnostic(stderr: str, stdout: str) -> str:
    text = (stderr or stdout).strip().splitlines()
    return text[0][:240] if text else "no diagnostic"


def n001_line(stderr: str, stdout: str) -> str | None:
    for line in (stderr + "\n" + stdout).splitlines():
        if "error[N001]" in line:
            marker = line.split("error[N001]:", 1)[-1].strip()
            return marker[:200] or "N001"
    return None


def backend_run(
    backend: str,
    source: Path,
    args: list[str],
    cwd: Path,
    label: str,
    out_dir: Path,
) -> dict:
    """Build (when needed) and execute one case on one backend."""
    out_dir.mkdir(parents=True, exist_ok=True)
    record = {
        "backend": backend,
        "status": "failed",
        "phase": None,
        "exit_code": None,
        "stdout": "",
        "diagnostic": "",
    }
    if backend == "interpreter":
        cmd = [str(MORROW), "run", str(source)]
        if args:
            cmd += ["--", *args]
        code, out, err = command(cmd, cwd, RUN_TIMEOUT)
        record.update(exit_code=code, stdout=out, phase="runtime")
    elif backend == "bytecode":
        image = out_dir / f"{label}.mbc"
        cmd = [str(MORROW), "build", "--bytecode", str(source), "-o", str(image)]
        code, out, err = command(cmd, cwd, BUILD_TIMEOUT)
        if code != 0:
            record.update(phase="compile", exit_code=code, stdout=out, diagnostic=err or out)
            return record
        code, out, err = command([str(MORROWVM), str(image), *args], cwd, RUN_TIMEOUT)
        record.update(phase="runtime", exit_code=code, stdout=out, diagnostic=err)
    elif backend in {"fused", "native"}:
        executable = out_dir / f"{label}-{backend}"
        flags = ["build", "--fused"] if backend == "fused" else ["build", "-O0"]
        cmd = [str(MORROW), *flags, str(source), "-o", str(executable)]
        code, out, err = command(cmd, cwd, BUILD_TIMEOUT)
        if code != 0:
            record.update(phase="compile", exit_code=code, stdout=out, diagnostic=err or out)
            return record
        code, out, err = command([str(executable), *args], cwd, RUN_TIMEOUT)
        record.update(phase="runtime", exit_code=code, stdout=out, diagnostic=err)
        try:
            executable.unlink()
        except OSError:
            pass
    return record


def evaluate(
    backend: str,
    record: dict,
    expected_stdout: str | None,
    expected_exit: int,
    native_expect: str | None = None,
) -> dict:
    result = {
        "backend": backend,
        "status": "passed",
        "phase": record["phase"],
        "exit_code": record["exit_code"],
        "detail": "",
    }
    if record["status"] == "skipped":
        result["status"] = "skipped"
        result["detail"] = record["detail"]
        return result
    diagnostic = record["diagnostic"]
    if record["phase"] == "compile":
        limit = n001_line(diagnostic, record["stdout"])
        if limit is not None:
            result["status"] = "unsupported"
            result["detail"] = limit
            if backend == "native" and native_expect == "n001":
                result["status"] = "unsupported-expected"
            return result
        result["status"] = "failed"
        result["detail"] = "compile: " + first_diagnostic(diagnostic, record["stdout"])
        return result
    if native_expect == "n001" and backend == "native":
        result["status"] = "failed"
        result["detail"] = "expected native N001 refusal, but the build succeeded"
        return result
    if record["exit_code"] != expected_exit:
        result["status"] = "failed"
        result["detail"] = (
            f"runtime exit {record['exit_code']} (expected {expected_exit}): "
            + first_diagnostic(diagnostic, record["stdout"])
        )
        return result
    if expected_stdout is not None and record["stdout"] != expected_stdout:
        result["status"] = "failed"
        result["detail"] = (
            "output mismatch: "
            f"expected {expected_stdout[:120]!r}, got {record['stdout'][:120]!r}"
        )
    return result


def prepare_example(row: list[str]) -> dict:
    name, mode, args, expected = row
    source = ROOT / "examples" / f"{name}.morrow"
    if not source.exists():
        raise SystemExit(f"missing example source: {source}")
    expected_path = None if expected == "-" else ROOT / expected
    return {
        "name": name,
        "mode": mode,
        "args": [] if args == "-" else args.split(),
        "expected_path": expected_path,
        "source": source,
        "kind": "example",
    }


def prepare_feature(row: list[str]) -> dict:
    name, category, args, expected, expected_exit, native_expect = row
    case = CASE_ROOT / name
    source = case / "main.morrow"
    if not source.exists():
        raise SystemExit(f"missing feature case: {source}")
    expected_path = None if expected == "-" else ROOT / expected
    if native_expect not in {"pass", "n001"}:
        raise SystemExit(f"feature {name}: native_expect must be `pass` or `n001`")
    return {
        "name": name,
        "category": category,
        "args": [] if args == "-" else args.split(),
        "expected_path": expected_path,
        "expected_exit": int(expected_exit),
        "native_expect": native_expect,
        "source": source,
        "case_dir": case,
        "kind": "feature",
    }


def run_case(case: dict, backends: list[str], refresh: bool) -> dict:
    entry = {
        "name": case["name"],
        "kind": case["kind"],
        "category": case.get("category", case.get("mode", "")),
        "args": case["args"],
        "backends": {},
    }
    expected_stdout = None
    if case["expected_path"] is not None:
        if refresh and case["kind"] == "feature":
            expected_stdout = None
        else:
            expected_stdout = case["expected_path"].read_text(encoding="utf-8")
    expected_exit = case.get("expected_exit", 0)
    label = case["name"]
    for backend in backends:
        temporary = None
        if case["kind"] == "feature":
            temporary = Path(tempfile.mkdtemp(prefix=f"{label}-", dir=WORK_ROOT))
            shutil.copytree(case["case_dir"], temporary, dirs_exist_ok=True)
            cwd = temporary
            source = temporary / "main.morrow"
            out_dir = WORK_ROOT / "build" / label
        else:
            cwd = ROOT
            source = case["source"]
            out_dir = WORK_ROOT / "build" / label
        if case["kind"] == "example" and case["mode"] == "check":
            if backend == "interpreter":
                code, out, err = command([str(MORROW), "check", str(source)], cwd, BUILD_TIMEOUT)
                record = {
                    "backend": backend,
                    "status": "failed",
                    "phase": "compile",
                    "exit_code": code,
                    "stdout": out,
                    "diagnostic": err or out,
                }
                if code == 0:
                    record.update(status="passed", phase="check", diagnostic="")
                result = evaluate(backend, record, None, 0)
            else:
                result = evaluate(
                    backend,
                    {"status": "skipped", "detail": "manifest mode `check` (compile-only example)", "phase": None, "exit_code": None, "stdout": "", "diagnostic": ""},
                    None,
                    0,
                )
        elif case["kind"] == "example" and case["mode"] == "test":
            if backend == "interpreter":
                code, out, err = command([str(MORROW), "test", str(source)], cwd, RUN_TIMEOUT)
                record = {
                    "backend": backend,
                    "status": "failed",
                    "phase": "runtime",
                    "exit_code": code,
                    "stdout": out,
                    "diagnostic": err,
                }
                result = evaluate(backend, record, expected_stdout, expected_exit)
            else:
                result = evaluate(
                    backend,
                    {"status": "skipped", "detail": "manifest mode `test` (test-runner example; no executable entry point)", "phase": None, "exit_code": None, "stdout": "", "diagnostic": ""},
                    None,
                    0,
                )
        else:
            record = backend_run(backend, source, case["args"], cwd, label, out_dir)
            result = evaluate(
                backend,
                record,
                expected_stdout,
                expected_exit,
                case.get("native_expect"),
            )
            if refresh and case["kind"] == "feature" and backend == "interpreter":
                if record["phase"] == "runtime" and record["exit_code"] == expected_exit:
                    path: Path = case["expected_path"]
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_text(record["stdout"], encoding="utf-8")
                    result["status"] = "passed"
                    result["detail"] = ""
        entry["backends"][backend] = result
        if temporary is not None:
            shutil.rmtree(temporary, ignore_errors=True)
    return entry


def summarize(entries: list[dict], backends: list[str]) -> dict:
    summary: dict = {"total": len(entries), "backends": {}}
    for backend in backends:
        counts: dict[str, int] = {}
        for entry in entries:
            status = entry["backends"][backend]["status"]
            counts[status] = counts.get(status, 0) + 1
        summary["backends"][backend] = counts
    return summary


def native_limitations(entries: list[dict]) -> list[dict]:
    grouped: dict[str, list[str]] = {}
    for entry in entries:
        result = entry["backends"].get("native", {})
        if result.get("status") in {"unsupported", "unsupported-expected"}:
            grouped.setdefault(result["detail"], []).append(entry["name"])
    return [
        {"diagnostic": diagnostic, "count": len(names), "cases": names}
        for diagnostic, names in sorted(grouped.items(), key=lambda item: (-len(item[1]), item[0]))
    ]


def write_inventory(examples: list[dict], features: list[dict]) -> None:
    INVENTORY_DIR.mkdir(parents=True, exist_ok=True)
    runnable = [entry for entry in examples if entry["category"] == "run"]
    inventory = {
        "schema": 1,
        "generated_by": "tools/conformance.py --write-inventory",
        "execution_models": {
            "interpreter": "morrow run (direct source execution)",
            "bytecode": "morrow build --bytecode + morrowvm standalone VM",
            "fused": "morrow build --fused standalone executable with embedded VM",
            "native": "morrow build genuine native executable (host C compiler)",
        },
        "example_manifest": {
            "total": len(examples),
            "runnable": len(runnable),
            "runnable_summary": summarize(runnable, BACKENDS),
            "all_summary": summarize(examples, BACKENDS),
        },
        "feature_tests": {
            "total": len(features),
            "summary": summarize(features, BACKENDS),
        },
        "examples": examples,
        "features": features,
        "native_limitations": native_limitations(examples + features),
    }
    (INVENTORY_DIR / "inventory.json").write_text(
        json.dumps(inventory, indent=2, sort_keys=False) + "\n", encoding="utf-8"
    )

    def status_table(entries: list[dict]) -> str:
        lines = ["| Case | Category | Interpreter | Bytecode VM | Fused VM | Native |", "|---|---|---|---|---|---|"]
        for entry in entries:
            cells = []
            for backend in BACKENDS:
                result = entry["backends"][backend]
                status = result["status"]
                if status == "passed":
                    cells.append("pass")
                elif status in {"unsupported", "unsupported-expected"}:
                    cells.append("N001 unsupported")
                elif status == "skipped":
                    cells.append("skipped")
                else:
                    cells.append("FAIL")
            lines.append(f"| `{entry['name']}` | {entry['category']} | " + " | ".join(cells) + " |")
        return "\n".join(lines)

    ex_summary = summarize(runnable, BACKENDS)
    ex_text = (
        "# Example conformance inventory\n\n"
        "Generated by `python3 tools/conformance.py --write-inventory`. Do not edit by hand.\n\n"
        f"Official manifest entries: {len(examples)}; runnable examples: {len(runnable)}.\n"
        "Manifest `check` and `test` entries are compile-only or test-runner cases and are marked skipped for executable backends.\n\n"
        + status_table(examples)
        + "\n\n## Runnable summary\n\n| Backend | Passed | N001 unsupported | Skipped | Failed |\n|---|---|---|---|---|\n"
    )
    for backend in BACKENDS:
        counts = ex_summary["backends"][backend]
        ex_text += (
            f"| {backend} | {counts.get('passed', 0)} | "
            f"{counts.get('unsupported', 0) + counts.get('unsupported-expected', 0)} | "
            f"{counts.get('skipped', 0)} | {counts.get('failed', 0)} |\n"
        )
    (INVENTORY_DIR / "examples.md").write_text(ex_text, encoding="utf-8")

    feat_summary = summarize(features, BACKENDS)
    feat_text = (
        "# Feature conformance inventory\n\n"
        "Generated by `python3 tools/conformance.py --write-inventory`. Do not edit by hand.\n"
        "Feature cases live in `tests/conformance/cases/`; `native_expect=n001` marks an\n"
        "intentional, documented native limitation verified by its diagnostic.\n\n"
        + status_table(features)
        + "\n\n## Feature summary\n\n| Backend | Passed | Expected N001 | Unexpected N001 | Failed |\n|---|---|---|---|---|\n"
    )
    for backend in BACKENDS:
        counts = feat_summary["backends"][backend]
        feat_text += (
            f"| {backend} | {counts.get('passed', 0)} | {counts.get('unsupported-expected', 0)} | "
            f"{counts.get('unsupported', 0)} | {counts.get('failed', 0)} |\n"
        )
    feat_text += "\n## Remaining native N001 limitations\n\n| Diagnostic | Cases |\n|---|---|\n"
    for item in inventory["native_limitations"]:
        feat_text += f"| `{item['diagnostic']}` | {item['count']} |\n"
    (INVENTORY_DIR / "features.md").write_text(feat_text, encoding="utf-8")


def print_report(examples: list[dict], features: list[dict], backends: list[str]) -> int:
    failures = 0
    for title, entries in [("examples", examples), ("features", features)]:
        print(f"== {title}: {len(entries)} cases ==")
        for backend in backends:
            counts: dict[str, int] = {}
            for entry in entries:
                status = entry["backends"][backend]["status"]
                counts[status] = counts.get(status, 0) + 1
            ordered = ", ".join(f"{key}={value}" for key, value in sorted(counts.items()))
            print(f"  {backend:12s} {ordered}")
        for entry in entries:
            for backend in backends:
                result = entry["backends"][backend]
                if result["status"] == "failed":
                    failures += 1
                    print(f"  FAIL {entry['name']} [{backend}] {result['detail']}")
    print("== native N001 limitations ==")
    for item in native_limitations(examples + features):
        print(f"  [{item['count']:2d}] {item['diagnostic']}")
    return 1 if failures else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--backend", choices=[*BACKENDS, "all"], default="all")
    parser.add_argument("--examples", action="store_true", help="only run official examples")
    parser.add_argument("--features", action="store_true", help="only run feature tests")
    parser.add_argument("--filter", default="", help="substring filter on case name")
    parser.add_argument("--write-inventory", action="store_true")
    parser.add_argument("--refresh-expected", action="store_true", help="rewrite feature expected outputs from the interpreter")
    options = parser.parse_args()

    if not MORROW.exists() or not MORROWVM.exists():
        print("missing target/debug binaries; run `cargo build --workspace --locked` first", file=sys.stderr)
        return 2
    WORK_ROOT.mkdir(parents=True, exist_ok=True)
    backends = BACKENDS if options.backend == "all" else [options.backend]
    run_examples = options.examples or not options.features
    run_features = options.features or not options.examples

    examples: list[dict] = []
    features: list[dict] = []
    if run_examples:
        for row in read_tsv(EXAMPLE_MANIFEST, 4):
            case = prepare_example(row)
            if options.filter and options.filter not in case["name"]:
                continue
            examples.append(run_case(case, backends, False))
    if run_features:
        for row in read_tsv(FEATURE_MANIFEST, 6):
            case = prepare_feature(row)
            if options.filter and options.filter not in case["name"]:
                continue
            features.append(run_case(case, backends, options.refresh_expected and "interpreter" in backends))

    code = print_report(examples, features, backends)
    if options.write_inventory and options.backend == "all" and not options.filter and not options.refresh_expected:
        if not run_examples or not run_features:
            print("--write-inventory needs both examples and features", file=sys.stderr)
            return 2
        write_inventory(examples, features)
        print(f"wrote {INVENTORY_DIR.relative_to(ROOT)}/inventory.json, examples.md, features.md")
    return code


if __name__ == "__main__":
    sys.exit(main())
