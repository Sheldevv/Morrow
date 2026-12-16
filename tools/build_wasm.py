#!/usr/bin/env python3
"""Build the WebAssembly playground compiler for the website.

Builds the `morrow-wasm` crate with the `wasm` Cargo profile and copies the
result to `website/wasm/morrow.wasm`. The website loads that file in the
browser; no server is involved when a program runs.

Prerequisites: the Rust target must be installed once with

    rustup target add wasm32-unknown-unknown
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = ROOT / "target/wasm32-unknown-unknown/wasm/morrow_wasm.wasm"
OUTPUT = ROOT / "website/wasm/morrow.wasm"


def main() -> int:
    cargo = shutil.which("cargo")
    if not cargo:
        print("build_wasm: `cargo` was not found in PATH", file=sys.stderr)
        return 1
    env = os.environ.copy()
    cargo_home = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")
    remaps = [
        f"--remap-path-prefix={cargo_home}=/cargo",
        f"--remap-path-prefix={ROOT}=/morrow",
    ]
    existing = env.get("RUSTFLAGS", "").strip()
    env["RUSTFLAGS"] = " ".join(([existing] if existing else []) + remaps)
    result = subprocess.run(
        [
            cargo,
            "build",
            "--profile",
            "wasm",
            "-p",
            "morrow-wasm",
            "--target",
            "wasm32-unknown-unknown",
        ],
        cwd=ROOT,
        env=env,
    )
    if result.returncode != 0:
        return result.returncode
    if not TARGET.is_file():
        print(
            "build_wasm: missing build output; run `rustup target add wasm32-unknown-unknown`",
            file=sys.stderr,
        )
        return 1
    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(TARGET, OUTPUT)
    OUTPUT.chmod(0o644)
    print(f"wrote {OUTPUT.relative_to(ROOT).as_posix()} ({OUTPUT.stat().st_size} bytes)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
