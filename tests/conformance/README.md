# Feature conformance suite

`manifest.tsv` lists feature cases for `tools/conformance.py`. Each case is a
folder under `cases/<name>/` with `main.morrow` and optional sibling files
(resources, helper modules, `morrow.toml`). The harness copies the whole folder
to a fresh temporary directory before each backend run, so filesystem writes
and multi-file projects are isolated and reproducible.

Manifest columns (tab separated):

```
name  category  args  expected_stdout  expected_exit  native_expect
```

- `args`: `-` or whitespace-separated program arguments.
- `expected_stdout`: path relative to the repository root; `-` means empty.
- `expected_exit`: expected process exit status.
- `native_expect`: `pass`, or `n001` for an intentional native limitation that
  is documented in `docs/backends.md`. `n001` requires the native build to fail
  with `error[N001]` and write no executable; if it starts passing, the run
  fails so the manifest and documented limitation are updated together.

Interpreter, bytecode VM and fused VM must pass every case. Native must pass
every `pass` case and report the declared `N001` for every `n001` case.

```bash
# Run all feature cases on all four backends
python3 tools/conformance.py --features

# Update expected outputs from the interpreter while authoring a case
python3 tools/conformance.py --features --refresh-expected --filter my-case

# Regenerate the committed inventory
python3 tools/conformance.py --examples --features --write-inventory
```
