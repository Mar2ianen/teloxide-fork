#!/usr/bin/env python3
"""Compile downstream public consumers against this checkout of Telorite.

Uses a disposable checkout and rewrites *only* matching Git dependencies
for the current or historical facade/core package names. It never commits to a consumer repository.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import subprocess
import tempfile
import tomllib


ROOT = Path(__file__).resolve().parent.parent
PROJECTS = tomllib.loads((ROOT / "downstream.toml").read_text())["project"]
SOURCE_URLS = {
    "https://github.com/telorite/telorite",
    "https://github.com/mar2ianen/teloxide-fork",
}
LOCAL_PACKAGES = {
    "telorite": "teloxide",
    "teloxide": "teloxide",
    "telorite-core": "teloxide-core",
    "teloxide-core": "teloxide-core",
}
SOURCE_FIELDS = {"git", "rev", "branch", "tag", "package"}
DEPENDENCY_TABLES = {
    "dependencies", "dev-dependencies", "build-dependencies", "dev_dependencies", "build_dependencies",
}
INLINE_DEP = re.compile(
    r"""^(?P<indent>[ \t]*)(?P<key>[A-Za-z0-9_-]+|"[A-Za-z0-9_-]+"|'[A-Za-z0-9_-]+')[ \t]*="""
    r"[ \t]*\{(?P<body>[^}]*?)\}(?P<suffix>[ \t]*(?:#.*)?)$"
)
TABLE_HEADER = re.compile(r"^[ \t]*\[.*\][ \t]*(?:#.*)?$")


def is_checkout_source(url: object) -> bool:
    # GitHub owner/repository paths are case-insensitive. Match the entire
    # source after stripping only one optional slash and one optional .git.
    return isinstance(url, str) and url.lower().removesuffix("/").removesuffix(".git") in SOURCE_URLS


def table_key(header: str) -> tuple[str, ...]:
    value = tomllib.loads(header)
    path = []
    while isinstance(value, dict) and len(value) == 1:
        key, value = next(iter(value.items()))
        path.append(key)
    return tuple(path) if value == {} else ()


def dependency_table(path: tuple[str, ...]) -> bool:
    return (
        len(path) == 1 and path[0] in DEPENDENCY_TABLES
        or path == ("workspace", "dependencies")
        or len(path) == 3 and path[0] == "target" and path[2] in DEPENDENCY_TABLES
    )


def retain_fields(body: str) -> list[str]:
    """Retain the raw TOML for features and other non-source settings."""
    fields = []
    start = depth = 0
    quote = None
    escaped = False
    for end, char in enumerate(body):
        if quote is not None:
            if escaped:
                escaped = False
            elif char == "\\" and quote == '"':
                escaped = True
            elif char == quote:
                quote = None
        elif char in {"'", '"'}:
            quote = char
        elif char in "[{":
            depth += 1
        elif char in "]}":
            depth -= 1
        elif char == "," and depth == 0:
            fields.append(body[start:end].strip())
            start = end + 1
    fields.append(body[start:].strip())
    return [field for field in fields if field and not SOURCE_FIELDS.intersection(tomllib.loads(field))]


def patch_manifest(path: Path) -> int:
    source = path.read_bytes().decode("utf-8")
    expected = tomllib.loads(source)
    count = 0
    table = None
    result = []
    for line in source.splitlines(keepends=True):
        text = line.rstrip("\r\n")
        if TABLE_HEADER.fullmatch(text):
            try:
                key = table_key(text)
            except tomllib.TOMLDecodeError:
                # A line looking like a table header can be quoted content.
                key = ()
            table = None
            if dependency_table(key):
                table = expected
                for part in key:
                    table = table.get(part, {})
            result.append(line)
            continue

        match = INLINE_DEP.fullmatch(text) if table is not None else None
        if not match:
            result.append(line)
            continue
        alias = match["key"].strip("'\"")
        try:
            values = tomllib.loads(text)[alias]
        except tomllib.TOMLDecodeError:
            result.append(line)
            continue
        name = values.get("package", alias)
        folder = LOCAL_PACKAGES.get(name) if isinstance(name, str) else None
        if not folder or values != table.get(alias) or not is_checkout_source(values.get("git")):
            result.append(line)
            continue

        local = ROOT / "crates" / folder
        if not (local / "Cargo.toml").exists():
            raise RuntimeError(f"missing local dependency: {local}")

        # Keep the original key (and hence its Rust import) alongside all
        # features, versions and other non-source settings.
        package = tomllib.loads((local / "Cargo.toml").read_text())["package"]["name"]
        source_fields = [f"path = {json.dumps(local.as_posix(), ensure_ascii=False)}"]
        fields = {key: value for key, value in values.items() if key not in SOURCE_FIELDS}
        fields["path"] = local.as_posix()
        if package != alias:
            source_fields.append(f'package = "{package}"')
            fields["package"] = package
        table[alias] = fields
        new_body = ", ".join(source_fields + retain_fields(match["body"]))
        result.append(f'{match["indent"]}{match["key"]} = {{ {new_body} }}{match["suffix"]}{line[len(text):]}')
        count += 1

    if count:
        updated = "".join(result)
        # Ensure quoted content or an unsupported lookup cannot be modified
        # accidentally by the single-line editor.
        if tomllib.loads(updated) != expected:
            raise RuntimeError(f"{path}: refusing to rewrite anything outside matched inline Git dependencies")
        path.write_bytes(updated.encode("utf-8"))
    return count


def run(project_id: str) -> None:
    options = {project["id"]: project for project in PROJECTS}
    project = options[project_id]
    repository = project["repository"]
    ref = project["ref"]

    with tempfile.TemporaryDirectory(prefix="teloxide-downstream-") as directory:
        checkout = Path(directory) / "consumer"
        subprocess.run(
            [
                "git", "clone", "--depth=1", "--branch", ref,
                f"https://github.com/{repository}.git", str(checkout),
            ],
            check=True,
        )
        changed = sum(
            patch_manifest(path)
            for path in checkout.rglob("Cargo.toml")
            if ".git" not in path.parts and "target" not in path.parts
        )
        if changed == 0:
            raise RuntimeError(f"{repository}: no pinned Telorite Git dependency found")

        print(f"{repository}: patched {changed} dependency references", flush=True)
        # --locked is intentionally omitted: path overrides change resolution.
        subprocess.run(
            ["cargo", "+stable", "check", "--workspace", "--lib"],
            cwd=checkout,
            check=True,
        )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project", choices=[p["id"] for p in PROJECTS])
    args = parser.parse_args()
    run(args.project)


if __name__ == "__main__":
    main()
