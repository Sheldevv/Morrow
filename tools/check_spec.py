#!/usr/bin/env python3
"""Consistency checks for the Morrow specification.

Checks:
  1. Every ```morrow code block is free of constructs the language rejects
     (&mut, impl, async/await, String, Vec, ::, semicolons, attributes).
  2. Delimiters are balanced in every morrow block (strings/comments removed).
  3. Every relative markdown link resolves to a file, and every #anchor resolves
     to a heading slug (GitHub-compatible).
  4. Reports block counts per file.

Exit status is non-zero when a check fails. No third-party dependencies.
"""

from __future__ import annotations

import re
import sys
import unicodedata
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MD_FILES = [
    p
    for p in sorted(ROOT.glob("*.md"))
    + sorted((ROOT / "spec").glob("*.md"))
    + sorted((ROOT / "docs").glob("*.md"))
    + sorted((ROOT / "examples").rglob("*.md"))
    if p.name != "PROMPT.md"
]

FORBIDDEN = [
    (r"&mut\b", "&mut is not Morrow syntax; use `mut T`"),
    (r"\bimpl\b", "`impl` is not Morrow syntax; use `extend`"),
    (r"\bpub\s+struct\b", "no `struct` keyword; use `type X = { .. }`"),
    (r"\bstruct\b", "no `struct` keyword; use `type X = { .. }`"),
    (r"\bString\b", "use `Text`, not `String`"),
    (r"\bVec\s*<", "use `List<T>`, not `Vec<T>`"),
    (r"::", "no `::`; use `.` for paths and omit type args at call sites"),
    (r"\basync\b", "no async keyword; suspension is an effect"),
    (r"\bawait\b", "no await keyword; suspension is an effect"),
    (r"\bclass\b", "no class keyword; use type + trait"),
    (r"\bnull\b", "no null; use Option<T>"),
    (r"println!", "no macro syntax; use print/println"),
    (r"#\[", "no Rust-style attributes; use @name"),
]

REQUIRED_SNIPPETS = {
    "README.md": ["Write naturally. Understand completely. Build anything.", "mut T"],
}


def strip_code(code: str) -> str:
    """Remove comments, strings and char literals so delimiters/semicolons can be checked."""
    out = []
    i = 0
    n = len(code)
    while i < n:
        if code.startswith("//", i):
            j = code.find("\n", i)
            i = n if j == -1 else j
            continue
        if code.startswith("/*", i):
            depth = 1
            i += 2
            while i < n and depth:
                if code.startswith("/*", i):
                    depth += 1
                    i += 2
                elif code.startswith("*/", i):
                    depth -= 1
                    i += 2
                else:
                    i += 1
            continue
        if code.startswith('"""', i):
            j = code.find('"""', i + 3)
            i = n if j == -1 else j + 3
            continue
        if code.startswith('r"', i) or code.startswith('b"', i):
            quote = i + 1
            j = code.find('"', quote + 1)
            i = n if j == -1 else j + 1
            continue
        if code[i] == '"':
            i += 1
            while i < n:
                if code[i] == "\\":
                    i += 2
                    continue
                if code[i] == '"':
                    i += 1
                    break
                i += 1
            continue
        if code[i] == "'" and i + 2 < n:
            m = re.match(r"'(\\.[^']*|[^'\\])'", code[i:])
            if m:
                i += m.end()
                continue
        out.append(code[i])
        i += 1
    return "".join(out)


def check_block(rel: str, start_line: int, code: str, problems: list[str]) -> None:
    stripped = strip_code(code)

    for pattern, why in FORBIDDEN:
        for m in re.finditer(pattern, stripped):
            line = start_line + stripped[: m.start()].count("\n")
            problems.append(f"{rel}:{line}: {why}  (found {m.group(0)!r})")

    # A semicolon inside square brackets is an array type or repeat, not a
    # statement terminator.
    depth = 0
    for idx, ch in enumerate(stripped):
        if ch == "[":
            depth += 1
        elif ch == "]":
            depth = max(0, depth - 1)
        elif ch == ";" and depth == 0:
            line = start_line + stripped[:idx].count("\n")
            problems.append(f"{rel}:{line}: semicolon in example (the formatter removes them)")

    pairs = {")": "(", "]": "[", "}": "{"}
    stack: list[tuple[str, int]] = []
    for idx, ch in enumerate(stripped):
        if ch in "([{":
            stack.append((ch, start_line + stripped[:idx].count("\n")))
        elif ch in ")]}":
            if not stack or stack[-1][0] != pairs[ch]:
                line = start_line + stripped[:idx].count("\n")
                problems.append(f"{rel}:{line}: unmatched {ch!r}")
                return
            stack.pop()
    if stack:
        ch, line = stack[0]
        problems.append(f"{rel}:{line}: unclosed {ch!r}")


def slugify(heading: str) -> str:
    text = heading.strip().lower()
    text = re.sub(r"`|\*|_", "", text)
    keep = []
    for ch in text:
        if ch.isalnum() or ch in " -_":
            keep.append(ch)
    text = "".join(keep)
    text = re.sub(r"\s+", "-", text.strip())
    return text


def headings(path: Path) -> set[str]:
    found = set()
    in_code = False
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.startswith("```"):
            in_code = not in_code
            continue
        if in_code:
            continue
        m = re.match(r"^(#{1,6})\s+(.*)$", line)
        if m:
            found.add(slugify(m.group(2)))
    return found


def check_links(path: Path, problems: list[str]) -> int:
    text = path.read_text(encoding="utf-8")
    count = 0
    for m in re.finditer(r"\]\(([^)\s]+)\)", text):
        target = m.group(1)
        if target.startswith(("http://", "https://", "mailto:", "#")):
            continue
        count += 1
        file_part, _, anchor = target.partition("#")
        dest = (path.parent / file_part).resolve()
        if not dest.exists():
            line = text[: m.start()].count("\n") + 1
            problems.append(f"{path.relative_to(ROOT)}:{line}: link target missing: {file_part}")
            continue
        if anchor and dest.suffix == ".md":
            if anchor not in headings(dest):
                line = text[: m.start()].count("\n") + 1
                problems.append(
                    f"{path.relative_to(ROOT)}:{line}: anchor not found: {file_part}#{anchor}"
                )
    return count


def main() -> int:
    problems: list[str] = []
    blocks = 0
    links = 0

    for path in MD_FILES:
        rel = str(path.relative_to(ROOT))
        text = path.read_text(encoding="utf-8")
        in_block = False
        start = 0
        buf: list[str] = []
        for lineno, line in enumerate(text.splitlines(), start=1):
            if line.strip().startswith("```morrow"):
                in_block = True
                start = lineno + 1
                buf = []
                continue
            if in_block and line.strip().startswith("```"):
                in_block = False
                blocks += 1
                check_block(rel, start, "\n".join(buf), problems)
                continue
            if in_block:
                buf.append(line)
        if in_block:
            problems.append(f"{rel}: unclosed ```morrow block")

        links += check_links(path, problems)

        for snippet in REQUIRED_SNIPPETS.get(rel, []):
            if snippet not in text:
                problems.append(f"{rel}: missing required snippet {snippet!r}")

    print(f"files: {len(MD_FILES)}  morrow blocks: {blocks}  relative links: {links}")
    if problems:
        print(f"problems: {len(problems)}")
        for p in problems:
            print("  " + p)
        return 1
    print("all checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
