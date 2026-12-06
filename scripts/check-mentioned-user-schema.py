#!/usr/bin/env python3
"""Check review of Message paths reaching User or another Message in a typed TBA export.

This is an audit input, never a generation input. Treat User as a leaf;
walk all relevant graph edges once rather than recursively expanding messages.
"""
import argparse
import difflib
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
    return set()


def edges(doc):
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
        by_object[name] = fields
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


def dump(value):
    return json.dumps(value, indent=2, sort_keys=True, ensure_ascii=False) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("export", type=Path, help="local typed TBA projection")
    parser.add_argument(
        "--review", type=Path,
        default=Path(__file__).resolve().parents[1] / "docs/bot-api-10.5/mentioned-user-coverage.json",
    )
    args = parser.parse_args()
    typed = read(args.export)
    review = read(args.review)
    observed = edges(typed)
    roots = {path.removeprefix("Message.") for path in observed if path.startswith("Message.")}
    if roots != review["root_policy"].keys():
        print(f"Unreviewed Message fields: {sorted(roots - review['root_policy'].keys())}", file=sys.stderr)
        print(f"Stale policy entries: {sorted(review['root_policy'].keys() - roots)}", file=sys.stderr)
        return 1
    if observed != review["reachable_edges"]:
        diff = difflib.unified_diff(dump(review["reachable_edges"]).splitlines(),
                                    dump(observed).splitlines(), "reviewed", "observed", lineterm="")
        print("\n".join(diff), file=sys.stderr)
        return 1
    print(f"{len(roots)} Message fields classified; {len(observed)} reachable typed edges unchanged.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
