#!/usr/bin/env python3
"""Generate the static data used by the Morrow website.

Reads the repository Markdown (README, docs/, spec/, project documents) and
the API documentation produced by `morrow doc --json`, then writes:

    website/data/docs.json           current documentation (development channel)
    website/data/docs-stable.json    snapshot for the stable channel (release only)
    website/data/versions.json       documentation channels
    website/data/api-docs.json       raw API documentation from doc comments
    website/data/examples.json       runnable example programs for the playground

The website itself is plain HTML, CSS and JavaScript in `website/`. It reads
these JSON files and the registry API. Nothing here needs network access.

Options:
    --check            verify the generated files on disk are up to date
    --snapshot-stable  replace the stable docs snapshot with the current docs
    --morrow PATH      use this `morrow` binary for `morrow doc --json`
"""

from __future__ import annotations

import argparse
import html
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WEBSITE = ROOT / "website"
DATA = WEBSITE / "data"
REPO_URL = "https://github.com/Sheldevv/Morrow"
API_SOURCES = ["examples/morrow-library/src/lib.morrow"]

SECTION_ORDER = {
    "Learn": [
        "learn/README",
        "learn/01-your-first-program",
        "learn/02-values-and-variables",
        "learn/03-making-choices",
        "learn/04-repeating-actions",
        "learn/05-functions",
        "learn/06-collections",
        "learn/07-records-and-enums",
        "learn/08-errors-and-files",
        "learn/09-what-comes-next",
    ],
    "Guide": [
        "overview",
        "docs/getting-started",
        "docs/installation",
        "docs/cli",
        "docs/io",
        "docs/math",
        "docs/leniency",
        "docs/types-and-classes",
        "docs/modules",
        "docs/packages",
        "docs/registry",
        "docs/toolchains",
        "docs/plugins",
        "docs/libraries",
        "docs/editors",
        "docs/website",
        "docs/ci-cd",
        "docs/troubleshooting",
        "docs/contributing",
        "migration",
    ],
    "Specification": [],
    "Project": ["architecture", "decisions", "status", "spec/23-roadmap", "changelog"],
    "Reference": ["reference/api"],
}

TITLE_OVERRIDES = {
    "overview": "Morrow overview",
    "architecture": "Architecture",
    "decisions": "Design decisions",
    "status": "Implementation status",
    "migration": "Migration guide",
    "changelog": "Release notes",
    "reference/api": "Morrow API reference",
}


def slugify(text: str) -> str:
    text = re.sub(r"`([^`]*)`", r"\1", text)
    text = re.sub(r"\[([^\]]+)\]\([^)]*\)", r"\1", text)
    text = re.sub(r"[*_~]", "", text)
    text = text.strip().lower()
    text = re.sub(r"[^\w\s-]", "", text, flags=re.UNICODE)
    text = re.sub(r"\s+", "-", text)
    return text or "section"


def plain_text(text: str) -> str:
    text = re.sub(r"`([^`]*)`", r"\1", text)
    text = re.sub(r"\[([^\]]+)\]\([^)]*\)", r"\1", text)
    text = re.sub(r"[*_~>#]", "", text)
    return re.sub(r"\s+", " ", text).strip()


class Renderer:
    def __init__(self, docs_by_source: dict[str, dict[str, str]]):
        self.docs_by_source = docs_by_source
        self.headings: list[dict[str, object]] = []

    def resolve_link(self, url: str, source: str) -> str:
        if re.match(r"^[a-z][a-z0-9+.-]*:", url) or url.startswith("#"):
            return url
        target, _, anchor = url.partition("#")
        base_dir = Path(source).parent
        candidate = (base_dir / target).as_posix() if target else source
        while candidate.startswith("./"):
            candidate = candidate[2:]
        parts: list[str] = []
        for part in candidate.split("/"):
            if part in ("", "."):
                continue
            if part == "..":
                if parts:
                    parts.pop()
                continue
            parts.append(part)
        resolved = "/".join(parts)
        doc = self.docs_by_source.get(resolved)
        if doc is not None:
            if doc["id"].startswith("learn/"):
                link = f"#/learn/{doc['id'][6:]}"
            else:
                link = f"#/docs/{doc['id']}"
            return f"{link}#{anchor}" if anchor else link
        github = f"{REPO_URL}/blob/main/{resolved}"
        return f"{github}#{anchor}" if anchor else github

    def inline(self, text: str, source: str) -> str:
        placeholders: list[str] = []

        def stash(value: str) -> str:
            placeholders.append(value)
            return f"\x00{len(placeholders) - 1}\x00"

        def code(match: re.Match[str]) -> str:
            return stash(f"<code>{html.escape(match.group(1), quote=False)}</code>")

        text = re.sub(r"`([^`]+)`", code, text)

        def link(match: re.Match[str]) -> str:
            label = match.group(1)
            url = match.group(2).strip()
            resolved = self.resolve_link(url, source)
            return stash(
                f'<a href="{html.escape(resolved, quote=True)}">{self.inline(label, source)}</a>'
            )

        text = re.sub(r"\[([^\]]+)\]\(([^)\s]+)(?:\s+\"[^\"]*\")?\)", link, text)

        def autolink(match: re.Match[str]) -> str:
            url = match.group(1)
            return stash(f'<a href="{html.escape(url, quote=True)}">{html.escape(url)}</a>')

        text = re.sub(r"<(https?://[^>]+)>", autolink, text)
        text = html.escape(text, quote=False)
        text = re.sub(r"\*\*([^*]+)\*\*", r"<strong>\1</strong>", text)
        text = re.sub(r"(?<![\w*])\*([^*\s][^*]*?)\*(?![\w*])", r"<em>\1</em>", text)
        text = re.sub(r"~~([^~]+)~~", r"<del>\1</del>", text)

        def restore(_: re.Match[str]) -> str:
            index = int(_.group(1))
            return placeholders[index] if index < len(placeholders) else ""

        # Nested placeholders may need a second pass.
        for _ in range(3):
            text = re.sub(r"\x00(\d+)\x00", restore, text)
        return text

    def render(self, markdown: str, source: str) -> str:
        lines = markdown.replace("\r\n", "\n").split("\n")
        out: list[str] = []
        paragraph: list[str] = []
        list_kind: str | None = None
        list_items: list[str] = []
        quote_lines: list[str] = []

        def flush_paragraph() -> None:
            nonlocal paragraph
            if paragraph:
                out.append(f"<p>{self.inline(' '.join(paragraph), source)}</p>")
                paragraph = []

        def flush_list() -> None:
            nonlocal list_kind, list_items
            if list_kind and list_items:
                out.append(f"<{list_kind}>")
                for item in list_items:
                    out.append(f"<li>{self.inline(item, source)}</li>")
                out.append(f"</{list_kind}>")
            list_kind = None
            list_items = []

        def flush_quote() -> None:
            nonlocal quote_lines
            if quote_lines:
                rendered = self.render("\n".join(quote_lines), source)
                out.append(f"<blockquote>{rendered}</blockquote>")
                quote_lines = []

        def flush_all() -> None:
            flush_paragraph()
            flush_list()
            flush_quote()

        index = 0
        while index < len(lines):
            line = lines[index]
            fence = re.match(r"^\s*```(\S*)\s*$", line)
            if fence:
                flush_all()
                language = fence.group(1)
                code_lines: list[str] = []
                index += 1
                while index < len(lines) and not re.match(r"^\s*```\s*$", lines[index]):
                    code_lines.append(lines[index])
                    index += 1
                klass = f' class="language-{html.escape(language)}"' if language else ""
                out.append(f"<pre><code{klass}>{html.escape(chr(10).join(code_lines))}</code></pre>")
                index += 1
                continue
            heading = re.match(r"^(#{1,6})\s+(.*?)\s*#*\s*$", line)
            if heading:
                flush_all()
                level = len(heading.group(1))
                text = heading.group(2)
                identifier = slugify(text)
                if level > 1:
                    self.headings.append({"id": identifier, "text": plain_text(text), "level": level})
                out.append(f'<h{level} id="{html.escape(identifier)}">{self.inline(text, source)}</h{level}>')
                index += 1
                continue
            if re.match(r"^\s*((\*|-|_)\s*){3,}$", line) or re.match(r"^\s*(-{3,}|={3,})\s*$", line):
                flush_all()
                out.append("<hr>")
                index += 1
                continue
            if re.match(r"^\s*\|", line) and index + 1 < len(lines) and re.match(
                r"^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)+\|?\s*$", lines[index + 1]
            ):
                flush_all()
                rows: list[list[str]] = []

                def cells(row: str) -> list[str]:
                    row = row.strip()
                    if row.startswith("|"):
                        row = row[1:]
                    if row.endswith("|"):
                        row = row[:-1]
                    return [cell.strip() for cell in row.split("|")]

                alignments = [
                    "center" if cell.startswith(":") and cell.endswith(":") else "right" if cell.endswith(":") else "left"
                    for cell in cells(lines[index + 1])
                ]
                index += 2
                while index < len(lines) and re.match(r"^\s*\|", lines[index]):
                    rows.append(cells(lines[index]))
                    index += 1
                out.append('<div class="table-wrap"><table><thead><tr>')
                for number, cell in enumerate(rows[0] if rows else []):
                    align = alignments[number] if number < len(alignments) else "left"
                    out.append(f'<th style="text-align:{align}">{self.inline(cell, source)}</th>')
                out.append("</tr></thead><tbody>")
                for row in rows[1:]:
                    out.append("<tr>")
                    for number, cell in enumerate(row):
                        align = alignments[number] if number < len(alignments) else "left"
                        out.append(f'<td style="text-align:{align}">{self.inline(cell, source)}</td>')
                    out.append("</tr>")
                out.append("</tbody></table></div>")
                continue
            if line.startswith(">"):
                flush_paragraph()
                flush_list()
                quote_lines.append(line[1:].lstrip() if line.startswith("> ") else line[1:])
                index += 1
                continue
            unordered = re.match(r"^\s*[-*+]\s+(.*)$", line)
            ordered = re.match(r"^\s*\d+[.)]\s+(.*)$", line)
            if unordered or ordered:
                flush_paragraph()
                flush_quote()
                kind = "ul" if unordered else "ol"
                if list_kind != kind:
                    flush_list()
                    list_kind = kind
                list_items.append((unordered or ordered).group(1))
                index += 1
                continue
            if not line.strip():
                flush_all()
                index += 1
                continue
            flush_list()
            flush_quote()
            paragraph.append(line.strip())
            index += 1
        flush_all()
        return "\n".join(out) + "\n"


def first_heading(markdown: str, fallback: str) -> str:
    for line in markdown.splitlines():
        match = re.match(r"^#\s+(.*)$", line)
        if match:
            return plain_text(match.group(1))
    return fallback


def summary_of(markdown: str) -> str:
    paragraph: list[str] = []
    in_code = False
    for line in markdown.splitlines():
        if line.strip().startswith("```"):
            in_code = not in_code
            continue
        if in_code:
            continue
        stripped = line.strip()
        if not stripped:
            if paragraph:
                break
            continue
        if stripped.startswith(("#", "|", ">", "---", "<!--")) or stripped.startswith("- "):
            if paragraph:
                break
            continue
        paragraph.append(stripped)
    text = plain_text(" ".join(paragraph))
    return text[:200] + ("..." if len(text) > 200 else "")


def collect_sources() -> list[dict[str, str]]:
    sources: list[dict[str, str]] = []

    def add(path: Path, doc_id: str, section: str) -> None:
        if not path.is_file():
            return
        sources.append(
            {
                "path": path.relative_to(ROOT).as_posix(),
                "id": doc_id,
                "section": section,
            }
        )

    add(ROOT / "README.md", "overview", "Guide")
    for path in sorted((ROOT / "learn").glob("*.md")):
        add(path, f"learn/{path.stem}", "Learn")
    for path in sorted((ROOT / "docs").glob("*.md")):
        add(path, f"docs/{path.stem}", "Guide")
    for path in sorted((ROOT / "spec").glob("*.md")):
        add(path, f"spec/{path.stem}", "Specification")
    add(ROOT / "ARCHITECTURE.md", "architecture", "Project")
    add(ROOT / "DECISIONS.md", "decisions", "Project")
    add(ROOT / "IMPLEMENTATION_STATUS.md", "status", "Project")
    add(ROOT / "MIGRATION.md", "migration", "Guide")
    add(ROOT / "CHANGELOG.md", "changelog", "Project")
    return sources


def find_morrow(explicit: str | None) -> Path:
    candidates = []
    if explicit:
        candidates.append(Path(explicit))
    if "--morrow" in sys.argv:
        pass
    candidates += [ROOT / "target/debug/morrow", ROOT / "target/release/morrow"]
    for candidate in candidates:
        if candidate.is_file():
            return candidate
    raise SystemExit(
        "build_website: build the CLI first (`cargo build -p morrow-cli`) or pass --morrow PATH"
    )


def build_api_docs(binary: Path) -> tuple[list[dict[str, object]], str]:
    modules: list[dict[str, object]] = []
    sections: list[str] = []
    for source in API_SOURCES:
        path = ROOT / source
        result = subprocess.run(
            [str(binary), "doc", "--json", str(path)],
            cwd=ROOT,
            capture_output=True,
            text=True,
        )
        if result.returncode != 0:
            raise SystemExit(f"build_website: `morrow doc --json {source}` failed:\n{result.stderr}")
        document = json.loads(result.stdout)
        module = {
            "source": source,
            "package": document.get("package", {}),
            "items": document.get("items", []),
        }
        modules.append(module)
        package = module["package"]
        sections.append(
            f"<section class=\"api-module\"><h2 id=\"{slugify(str(package.get('name', 'module')))}\">"
            f"{html.escape(str(package.get('name', 'module')))} "
            f"<span class=\"api-version\">{html.escape(str(package.get('version', '')))}</span></h2>"
            f"<p class=\"api-kind\">{html.escape(str(package.get('kind', '')))} package</p>"
        )
        for item in module["items"]:
            docs = item.get("docs", {}) or {}
            name = html.escape(str(item.get("name", "")))
            kind = html.escape(str(item.get("kind", "")))
            signature = html.escape(str(item.get("signature", "")))
            summary = html.escape(str(docs.get("summary", "")))
            identifier = slugify(f"{item.get('kind', '')}-{item.get('name', '')}")
            badges = ""
            if item.get("deprecated"):
                badges += '<span class="badge badge-warn">deprecated</span>'
            if docs.get("internal"):
                badges += '<span class="badge">internal</span>'
            sections.append(
                f'<article class="api-item" id="{identifier}">'
                f'<div class="api-item-head"><code class="api-name">{name}</code>'
                f'<span class="badge">{kind}</span>{badges}</div>'
                f'<pre><code class="language-morrow">{signature}</code></pre>'
                f"<p>{summary}</p>"
            )
            params = docs.get("params") or {}
            if params:
                sections.append("<div class=\"api-detail\"><strong>Parameters</strong><ul>")
                for key, value in params.items():
                    sections.append(
                        f"<li><code>{html.escape(str(key))}</code>: {html.escape(str(value))}</li>"
                    )
                sections.append("</ul></div>")
            if docs.get("returns"):
                sections.append(
                    f"<p><strong>Returns:</strong> {html.escape(str(docs['returns']))}</p>"
                )
            for thrown in docs.get("throws") or []:
                sections.append(f"<p><strong>Throws:</strong> {html.escape(str(thrown))}</p>")
            for example in docs.get("examples") or []:
                sections.append(f'<pre><code class="language-morrow">{html.escape(str(example))}</code></pre>')
            meta = []
            if docs.get("since"):
                meta.append(f"since {html.escape(str(docs['since']))}")
            for see in docs.get("see") or []:
                meta.append(f"see {html.escape(str(see))}")
            if meta:
                sections.append(f'<p class="api-meta">{"; ".join(meta)}</p>')
            sections.append("</article>")
        sections.append("</section>")
    api_html = (
        "<p class=\"lead\">API documentation generated from Morrow doc comments with "
        "<code>morrow doc --json</code>. The same data drives the Morrow headers "
        "stored in <code>.mpk</code> packages and the language server.</p>\n"
        + "\n".join(sections)
    )
    return modules, api_html


def build_examples_payload() -> dict[str, object]:
    descriptions: dict[str, str] = {}
    readme = ROOT / "examples/README.md"
    if readme.is_file():
        for line in readme.read_text(encoding="utf-8").splitlines():
            match = re.match(
                r"^\|\s*\[([A-Za-z0-9_.-]+)\.morrow\]\([^)]*\)\s*\|\s*(.*?)\s*\|\s*$",
                line,
            )
            if match:
                descriptions[match.group(1)] = plain_text(match.group(2))
    examples: list[dict[str, object]] = []
    manifest = ROOT / "examples/manifest.tsv"
    if manifest.is_file():
        for line in manifest.read_text(encoding="utf-8").splitlines():
            stripped = line.strip()
            if not stripped or stripped.startswith("#"):
                continue
            fields = stripped.split("\t")
            if len(fields) < 3:
                continue
            name, mode, args = fields[0], fields[1], fields[2]
            source_path = ROOT / f"examples/{name}.morrow"
            if not source_path.is_file():
                continue
            source = source_path.read_text(encoding="utf-8")
            description = descriptions.get(name, "")
            if not description:
                for source_line in source.splitlines():
                    comment = source_line.strip()
                    if comment.startswith("//"):
                        description = plain_text(comment[2:].strip())
                        if description:
                            break
                    elif comment and not comment.startswith("#!"):
                        break
            examples.append(
                {
                    "name": name,
                    "file": f"examples/{name}.morrow",
                    "mode": mode,
                    "args": None if args == "-" else args,
                    "description": description,
                    "source": source,
                }
            )
    return {"schema": "morrow-examples-v1", "examples": examples}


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
    raise SystemExit("build_website: workspace version not found")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--snapshot-stable", action="store_true")
    parser.add_argument("--morrow", help="path to the morrow binary")
    arguments = parser.parse_args()

    version = workspace_version()
    sources = collect_sources()
    docs_by_source = {
        source["path"]: {"id": source["id"], "title": TITLE_OVERRIDES.get(source["id"], source["path"])}
        for source in sources
    }
    docs: list[dict[str, object]] = []
    for source in sources:
        path = ROOT / source["path"]
        markdown = path.read_text(encoding="utf-8")
        title = TITLE_OVERRIDES.get(source["id"]) or first_heading(markdown, source["path"])
        renderer = Renderer(docs_by_source)
        html_body = renderer.render(markdown, source["path"])
        docs.append(
            {
                "id": source["id"],
                "title": title,
                "section": source["section"],
                "source": source["path"],
                "summary": summary_of(markdown),
                "headings": renderer.headings,
                "html": html_body,
            }
        )

    # API reference, generated from `morrow doc --json`.
    binary = find_morrow(arguments.morrow)
    modules, api_html = build_api_docs(binary)
    docs_by_source["reference/api"] = {"id": "reference/api", "title": "Morrow API reference"}
    docs.append(
        {
            "id": "reference/api",
            "title": TITLE_OVERRIDES["reference/api"],
            "section": "Reference",
            "source": "examples/morrow-library (generated by `morrow doc --json`)",
            "summary": "Generated API documentation for Morrow libraries and their public headers.",
            "headings": [],
            "html": api_html,
        }
    )

    section_ids = {"Learn": "learn", "Guide": "guide", "Specification": "spec", "Project": "project", "Reference": "reference"}
    sections = []
    for section, order in SECTION_ORDER.items():
        in_section = [doc for doc in docs if doc["section"] == section]
        ordered: list[str] = []
        for doc_id in order:
            if any(doc["id"] == doc_id for doc in in_section) and doc_id not in ordered:
                ordered.append(doc_id)
        for doc in sorted(in_section, key=lambda item: str(item["id"])):
            if doc["id"] not in ordered:
                ordered.append(str(doc["id"]))
        if ordered:
            sections.append({"id": section_ids[section], "title": section, "docs": ordered})

    examples_payload = build_examples_payload()
    docs_payload = {
        "schema": "morrow-docs-v1",
        "version": version,
        "sections": sections,
        "docs": docs,
    }
    api_payload = {
        "schema": "morrow-api-docs-v1",
        "version": version,
        "modules": modules,
    }
    versions_path = DATA / "versions.json"
    if versions_path.is_file():
        existing = json.loads(versions_path.read_text(encoding="utf-8"))
        stable_version = existing.get("stable_version", version)
    else:
        stable_version = version
    if arguments.snapshot_stable:
        stable_version = version
    versions_payload = {
        "schema": "morrow-docs-versions-v1",
        "current": version,
        "stable_version": stable_version,
        "channels": [
            {
                "id": "stable",
                "label": f"Stable {stable_version}",
                "version": stable_version,
                "docs": "data/docs-stable.json",
            },
            {
                "id": "dev",
                "label": f"Development {version}",
                "version": version,
                "docs": "data/docs.json",
            },
        ],
    }

    outputs = {
        DATA / "docs.json": json.dumps(docs_payload, indent=2, ensure_ascii=False) + "\n",
        DATA / "api-docs.json": json.dumps(api_payload, indent=2, ensure_ascii=False) + "\n",
        DATA / "versions.json": json.dumps(versions_payload, indent=2, ensure_ascii=False) + "\n",
        DATA / "examples.json": json.dumps(examples_payload, indent=2, ensure_ascii=False) + "\n",
    }
    stable_path = DATA / "docs-stable.json"
    if arguments.snapshot_stable or not stable_path.is_file():
        outputs[stable_path] = outputs[DATA / "docs.json"]

    if arguments.check:
        stale = []
        for path, content in outputs.items():
            if not path.is_file() or path.read_text(encoding="utf-8") != content:
                stale.append(path.relative_to(ROOT).as_posix())
        if stale:
            print("build_website: generated files are out of date:", file=sys.stderr)
            for path in stale:
                print(f"  {path}", file=sys.stderr)
            print("Run `python3 tools/build_website.py` to regenerate them.", file=sys.stderr)
            return 1
        print(
            f"website data ok: {len(docs)} docs, {len(modules)} API module(s), "
            f"{len(examples_payload['examples'])} example(s), version {version}"
        )
        return 0

    DATA.mkdir(parents=True, exist_ok=True)
    for path, content in outputs.items():
        path.write_text(content, encoding="utf-8")
        print(f"wrote {path.relative_to(ROOT).as_posix()}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
