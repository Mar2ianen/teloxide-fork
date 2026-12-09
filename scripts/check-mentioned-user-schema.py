#!/usr/bin/env python3
"""Check review of Message paths reaching User or another Message in a typed TBA export.

This is an audit input, never a generation input. Treat User as a leaf;
walk all relevant graph edges once rather than recursively expanding messages.
"""
import argparse
import difflib
import hashlib
import json
from pathlib import Path
import sys


def references(typ):
    kind = typ["kind"]
    if kind == "reference":
        return {typ["name"]}
    if kind == "array":
        return references(typ["items"])
    if kind == "or":
        return {name for item in typ["items"] for name in references(item)}
    if kind in {"integer", "string", "bool", "float"}:
        return set()
    raise ValueError(f"unrecognized typed schema node: {kind}")


def validate_reachable(objects, by_object, reviewed_leaves):
    pending = [("Message", "Message")]
    checked = set()
    while pending:
        name, via = pending.pop()
        if name in checked or name == "User":
            continue
        if name not in objects:
            raise ValueError(f"{via}: unresolved reference {name}")
        checked.add(name)
        if objects[name]["kind"] == "unknown":
            if name not in reviewed_leaves:
                raise ValueError(f"{via}: unknown object shape {name}")
            continue
        for field, typ in sorted(by_object[name].items(), reverse=True):
            for target in sorted(references(typ), reverse=True):
                pending.append((target, f"{name}.{field}"))


def edges(doc, reviewed_leaves=()):
    objects = {}
    for obj in doc["objects"]:
        if obj["name"] in objects:
            raise ValueError(f"duplicate object {obj['name']}")
        objects[obj["name"]] = obj["data"]
    if not {"Message", "User"} <= objects.keys():
        raise ValueError("the typed export must contain Message and User")
    by_object = {}
    for name, obj in objects.items():
        fields = {}
        if obj["kind"] == "fields":
            for field in obj["fields"]:
                field_name = field["name"]
                if field_name in fields:
                    raise ValueError(f"duplicate field {name}.{field_name}")
                fields[field_name] = field["type"]
        elif obj["kind"] == "elements":
            fields["$variants"] = {"kind": "or", "items": obj["items"]}
        elif obj["kind"] != "unknown":
            raise ValueError(f"unrecognized object shape {name}: {obj['kind']}")
        by_object[name] = fields
    validate_reachable(objects, by_object, reviewed_leaves)
    forward = {
        name: {target for t in fields.values() for target in references(t)}
        for name, fields in by_object.items()
    }
    relevant = {"Message", "User"}
    while True:
        additions = {name for name, deps in forward.items() if deps & relevant} - relevant
        if not additions:
            break
        relevant.update(additions)
    pending = ["Message"]
    checked = set()
    result = {}
    while pending:
        name = pending.pop()
        if name in checked or name == "User":
            continue
        checked.add(name)
        for field, t in sorted(by_object[name].items()):
            refs = references(t)
            if refs & relevant:
                result[f"{name}.{field}"] = t
                pending.extend(sorted(refs & relevant - checked))
    return dict(sorted(result.items()))


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


def edge_lines(value):
    return [f"{path}: {json.dumps(shape, sort_keys=True)}" for path, shape in sorted(value.items())]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("export", type=Path, help="local typed TBA projection")
    parser.add_argument(
        "--review", type=Path,
        default=Path(__file__).resolve().parents[1] / "docs/bot-api-10.5/mentioned-user-coverage.json",
    )
    parser.add_argument("--verify-pinned", action="store_true", help="require the reviewed export SHA-256")
    args = parser.parse_args()
    try:
        review = read(args.review)
        raw = args.export.read_bytes()
        if args.verify_pinned:
            expected = review["source_shape"]["local_diagnostic_projection_sha256"]
            actual = hashlib.sha256(raw).hexdigest()
            if actual != expected:
                raise ValueError(f"projection SHA-256 mismatch: expected {expected}, got {actual}")
        observed = edges(json.loads(raw), review["reviewed_unknown_leaves"])
    except (OSError, KeyError, TypeError, ValueError) as error:
        print(f"Cannot audit Message schema: {error}", file=sys.stderr)
        return 1
    roots = {path.removeprefix("Message.") for path in observed if path.startswith("Message.")}
    if roots != review["root_policy"].keys():
        print(f"Unreviewed Message fields: {sorted(roots - review['root_policy'].keys())}", file=sys.stderr)
        print(f"Stale policy entries: {sorted(review['root_policy'].keys() - roots)}", file=sys.stderr)
        return 1
    if observed != review["reachable_edges"]:
        diff = difflib.unified_diff(edge_lines(review["reachable_edges"]),
                                    edge_lines(observed), "reviewed", "observed", lineterm="")
        print("\n".join(diff), file=sys.stderr)
        return 1
    print(f"{len(roots)} Message fields classified; {len(observed)} reachable typed edges unchanged.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
