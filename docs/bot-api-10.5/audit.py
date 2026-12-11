#!/usr/bin/env python3
"""Check Bot API 10.5 models and method fields against the frozen official HTML."""
import argparse
import gzip
import hashlib
from html.parser import HTMLParser
import json
from pathlib import Path
import re

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent


class Tables(HTMLParser):
    def __init__(self):
        super().__init__()
        self.sections = {}
        self.object_tables = {}
        self.in_object_table = False
        self.header = None
        self.heading = None
        self.current = None
        self.row = None
        self.cell = None

    def handle_starttag(self, tag, attrs):
        if tag == "h4":
            self.heading = []
        elif tag == "tr":
            self.row = []
        elif tag == "table":
            self.in_object_table = False
        elif tag == "thead":
            self.header = []
        elif tag in ("td", "th"):
            self.cell = []

    def handle_data(self, data):
        if self.heading is not None:
            self.heading.append(data)
        if self.cell is not None:
            self.cell.append(data)

    def handle_endtag(self, tag):
        if tag == "h4":
            self.current = "".join(self.heading).strip()
            self.sections[self.current] = []
            self.heading = None
        elif tag in ("td", "th") and self.cell is not None:
            value = re.sub(r"\s+", " ", "".join(self.cell)).strip()
            self.cell = None
            if tag == "td":
                self.row.append(value)
            elif self.header is not None:
                self.header.append(value)
        elif tag == "thead":
            self.in_object_table = self.header == ["Field", "Type", "Description"]
            if self.in_object_table:
                if not self.current or self.current in self.object_tables:
                    raise ValueError(f"unattributed or duplicate object table: {self.current!r}")
                self.object_tables[self.current] = []
            self.header = None
        elif tag == "table":
            self.in_object_table = False
        elif tag == "tr" and self.row:
            if self.current:
                self.sections[self.current].append(self.row)
            if self.in_object_table:
                if len(self.row) != 3:
                    raise ValueError(f"malformed object field row in {self.current}: {self.row!r}")
                self.object_tables[self.current].append(self.row)
            self.row = None


def wire_type(info):
    kind = info["type"]
    if kind == "reference":
        return {"Recipient": "Integer or String"}.get(info["reference"], info["reference"])
    if kind == "array":
        return "Array of " + wire_type(info["array"])
    if kind == "any_of":
        return " or ".join(wire_type(item) for item in info["any_of"])
    if kind == "bool" and info.get("default") is True:
        return "True"
    return {
        "integer": "Integer", "float": "Float", "string": "String", "bool": "Boolean",
        "object": "Object", "null": "Null",
    }[kind]


def read_inputs():
    raw = gzip.decompress((HERE / "api.html.gz").read_bytes())
    source = json.loads((HERE / "source.json").read_text())
    if source["version"] != "10.5" or hashlib.sha256(raw).hexdigest() != source["sha256"]:
        raise ValueError("the frozen Bot API HTML does not match the pinned 10.5 source")
    parser = Tables()
    parser.feed(raw.decode())
    parser.close()
    schema = json.loads((ROOT / "tools/bot-api-dom/legacy/custom_v2.json").read_text())
    if schema["version"] != {"major": 10, "minor": 5, "patch": 0}:
        raise ValueError("the Rust schema check does not target Bot API 10.5")
    return parser, schema, source["sha256"]


def unique_by_name(records, label):
    result = {}
    for record in records:
        name = record["name"]
        if name in result:
            raise ValueError(f"duplicate {label}: {name}")
        result[name] = record
    return result


def object_field_drift(tables, schema):
    """Compare explicit field tables, before any Teloxide Rust shape conversion."""
    if not tables:
        raise ValueError("no object field tables found in frozen API HTML")
    objects = unique_by_name(schema["objects"], "schema object")
    drift = set()
    for name, rows in tables.items():
        seen = set()
        for field, _, _ in rows:
            if field in seen:
                raise ValueError(f"duplicate documented field: {name}.{field}")
            seen.add(field)
        obj = objects.get(name)
        if obj is None or obj["type"] != "properties":
            shape = obj["type"] if obj is not None else "absent"
            drift.add(f"{name}: object field table represented as {shape}")
            continue
        props = unique_by_name(obj["properties"], f"{name} property")
        for field, expected, description in rows:
            prop = props.get(field)
            key = f"{name}.{field}"
            if prop is None:
                required = "optional" if description.startswith("Optional") else "required"
                drift.add(f"{key}: missing {required} {expected} field")
                continue
            if prop["required"] != (not description.startswith("Optional")):
                drift.add(f"{key}: requiredness differs from official HTML")
            actual = wire_type(prop["type_info"])
            if sorted(actual.split(" or ")) != sorted(expected.split(" or ")):
                drift.add(f"{key}: type is {actual}, official HTML says {expected}")
    return drift


def check_coverage(tables, schema, known):
    actual = object_field_drift(tables, schema)
    new = actual - known
    resolved = known - actual
    if new or resolved:
        details = [*(f"new drift: {entry}" for entry in sorted(new)),
                   *(f"remove resolved debt: {entry}" for entry in sorted(resolved))]
        raise ValueError("legacy schema field coverage changed:\n" + "\n".join(details))
    return len(actual)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--strict-object-coverage", action="store_true",
                     help="reject even the inherited legacy coverage gaps")
    args = cli.parse_args()
    parser, schema, source_hash = read_inputs()
    baseline = json.loads((HERE / "legacy-object-field-debt.json").read_text())
    if baseline["html_sha256"] != source_hash:
        raise ValueError("legacy coverage debt does not belong to this HTML snapshot")
    entries = baseline["drift"]
    if len(set(entries)) != len(entries):
        raise ValueError("duplicate legacy coverage debt entries")
    known = set() if args.strict_object_coverage else set(entries)
    gaps = check_coverage(parser.object_tables, schema, known)
    print(f"Bot API 10.5: {len(parser.object_tables)} object field tables; "
          f"{gaps} pre-existing legacy discrepancies (not validated as compatible)")
    methods = {m["name"]: m for m in schema["methods"]}
    objects = {o["name"]: o for o in schema["objects"]}
    checks = 0

    def fields(name, actual, method=False):
        nonlocal checks
        expected = parser.sections[name]
        assert {r[0] for r in expected} == {p["name"] for p in actual}, name
        props = {p["name"]: p for p in actual}
        for row in expected:
            field, kind = row[:2]
            required = row[2] == "Yes" if method else not row[-1].startswith("Optional")
            assert props[field]["required"] == required, (name, field, "requiredness")
            assert wire_type(props[field]["type_info"]) == kind, (name, field, "type")
            checks += 1

    settings = "supports_inline_queries inline_query_placeholder needs_inline_query_location inline_feedback_share_denominator can_join_groups can_read_all_group_messages can_connect_to_business can_manage_bots supports_guest_queries supports_join_request_queries has_topics_enabled allows_users_to_create_topics has_topic_sidebar can_communicate_with_bots callback_query_mode".split()
    fields("setMySettings", methods["setMySettings"]["arguments"], method=True)
    assert [p["name"] for p in methods["setMySettings"]["arguments"]] == settings
    assert methods["setMySettings"]["return_type"] == {"type": "bool", "default": True}
    assert methods["getMe"]["return_type"] == {"type": "reference", "reference": "BotFullInfo"}
    checks += 2

    for name in ("BotFullInfo", "User", "WriteAccessAllowed", "RichBlockExpandableBlockQuotation", "InputRichBlockExpandableBlockQuotation"):
        fields(name, objects[name]["properties"])
    assert "inviter" in {p["name"] for p in objects["WriteAccessAllowed"]["properties"]}
    assert [p["name"] for p in objects["RichBlockExpandableBlockQuotation"]["properties"]][-2:] == ["blocks", "credit"]
    assert [p["name"] for p in objects["InputRichBlockExpandableBlockQuotation"]["properties"]][-2:] == ["blocks", "credit"]
    checks += 3
    print(f"Bot API 10.5 official snapshot: {checks} field/type/requiredness/return checks passed")


if __name__ == "__main__":
    main()
