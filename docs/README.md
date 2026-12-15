# Morrow documentation

These guides explain how to use the reference toolchain in this repository.
They describe what the toolchain does today.

| Guide | What it covers |
|---|---|
| [Getting started](getting-started.md) | build the compiler, run your first program, use the four execution models |
| [Command reference](cli.md) | every implemented command, build options and exit codes |
| [Libraries and packages](libraries.md) | Morrow libraries, C libraries, headers, docs and dependencies |
| [Editor support](editors.md) | the language server, the VS Code extension and the Zed extension |
| [Troubleshooting](troubleshooting.md) | common errors and what they mean |
| [Example programs](../examples/README.md) | a guided index of every example |

## Design documents

The guides are practical. The design is in:

- [README.md](../README.md) — the language and the thesis.
- [spec/](../spec/00-vision.md) — the numbered specification.
- [ARCHITECTURE.md](../ARCHITECTURE.md) — how the compiler is built.
- [DECISIONS.md](../DECISIONS.md) — the decisions and their reasons.
- [IMPLEMENTATION_STATUS.md](../IMPLEMENTATION_STATUS.md) — what works and
  what does not.

When a guide and `IMPLEMENTATION_STATUS.md` disagree, the status file is
correct.
