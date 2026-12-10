#!/usr/bin/env python3
"""Extract teloxide-specific override tables from current schema.ron.

Output: tools/bot-api-dom/ron-overrides.json — data the DOM candidate
generator cannot derive from the frozen HTML. Provenance per section.
"""
import json, os, re, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# schema.ron was deleted by the JSON-IR flip; extract from git history:
#   git show e713df42153c86f7177ed1a6e4678d30f923607e:crates/teloxide-core/schema.ron > /tmp/schema.ron
RON_PATH = Path(os.environ.get("SCHEMA_RON", ROOT / "crates/teloxide-core/schema.ron"))
RON = RON_PATH.read_text()
IR = json.loads((ROOT / "tools/bot-api-dom/expected-ir.json").read_text())

def balanced(text, start):
    """start at '('; return (inside, end_index_after_close)."""
    depth = 0; i = start; instr = False; esc = False
    while i < len(text):
        c = text[i]
        if instr:
            if esc: esc = False
            elif c == "\\": esc = True
            elif c == '"': instr = False
        elif c == '"': instr = True
        elif c == "(": depth += 1
        elif c == ")":
            depth -= 1
            if depth == 0: return text[start+1:i], i+1
        i += 1
    raise ValueError("unbalanced")

def unquote(s):
    return json.loads(s) if s.startswith('"') else s

def parse_method_blocks(text):
    blocks = []
    for m in re.finditer(r"\bMethod\(", text):
        inside, _ = balanced(text, m.end()-1)
        blocks.append(inside)
    return blocks

def field(body, name):
    m = re.search(rf"\b{name}:\s*", body)
    if not m: return None
    rest = body[m.end():]
    if rest.startswith("("):
        inside, _ = balanced(body, m.end())
        return ("tuple", inside)
    if rest.startswith("["):
        # list until matching ]
        depth = 0; instr = False; esc = False
        for i, c in enumerate(rest):
            if instr:
                if esc: esc = False
                elif c == "\\": esc = True
                elif c == '"': instr = False
            elif c == '"': instr = True
            elif c == "[": depth += 1
            elif c == "]":
                depth -= 1
                if depth == 0: return ("list", rest[1:i])
        return ("list", rest)
    # scalar/expr until top-level comma
    depth = 0; instr = False; esc = False
    for i, c in enumerate(rest):
        if instr:
            if esc: esc = False
            elif c == "\\": esc = True
            elif c == '"': instr = False
        elif c == '"': instr = True
        elif c == "(": depth += 1
        elif c == ")": depth -= 1
        elif c == "," and depth == 0:
            return ("expr", rest[:i].strip())
    return ("expr", rest.strip())

def expr_str(f):
    return f[1] if f else None

def parse_ty(expr):
    return expr.strip()

# --- DOM base mapping (mirrors the Rust generator) ---
def dom_base(t, required):
    k = t["kind"]
    if k == "integer": b = "i64"
    elif k == "string": b = "String"
    elif k == "float": b = "f64"
    elif k == "bool": b = "True" if t.get("const") is True else "bool"
    elif k == "reference": b = f'RawTy("{t["name"]}")'
    elif k == "array": b = f"ArrayOf({dom_base(t['items'], True)})"
    elif k == "or":
        # placeholder; overrides cover union params in practice
        b = "union"
    else: b = k
    return b if required else f"Option({b})"

methods = {}
for body in parse_method_blocks(RON):
    names_raw = expr_str(field(body, "names"))
    tup = re.findall(r'"([^"]*)"', names_raw)
    if len(tup) != 3: continue
    camel = tup[0]
    ret = parse_ty(expr_str(field(body, "return_ty")))
    params = {}
    plist = field(body, "params")
    if plist and plist[0] == "list":
        inner = plist[1]
        for pm in re.finditer(r"\bParam\(", inner):
            pinside, _ = balanced(inner, pm.end()-1)
            pname = unquote(expr_str(field(pinside, "name")).strip())
            pty = parse_ty(expr_str(field(pinside, "ty")))
            params[pname] = pty
    sibling_f = field(body, "sibling")
    sibling = None
    if sibling_f and sibling_f[0] == "expr" and sibling_f[1].startswith("Some"):
        sibling = unquote(re.search(r'"([^"]*)"', sibling_f[1]).group(1))
    validation_f = field(body, "validation")
    validation = None
    if validation_f and validation_f[0] == "expr" and validation_f[1].startswith("Some"):
        validation = unquote(re.search(r'"([^"]*)"', validation_f[1]).group(1))
    mp_f = field(body, "multipart")
    multipart = []
    if mp_f and mp_f[0] == "list":
        multipart = re.findall(r'"([^"]*)"', mp_f[1])
    tgcat = field(body, "tg_category"); tgdoc = field(body, "tg_doc")
    methods[camel] = {
        "tg_category": unquote(expr_str(tgcat).strip()) if tgcat else None,
        "tg_doc": unquote(expr_str(tgdoc).strip()) if tgdoc else None,
        "validation": validation,
        "sibling": sibling,
        "multipart": multipart,
        "return_ty": ret,
        "params": params,
    }

print("ron methods parsed:", len(methods))

# --- diffs vs DOM base -> overrides ---
patch_ty = [
    {"method": "setWebhook", "param": "url", "from": "String", "to": "Url"},
    {"method": "answerCallbackQuery", "param": "url", "from": "Option(String)", "to": "Option(Url)"},
    {"method": "sendInvoice", "param": "photo_url", "from": "Option(String)", "to": "Option(Url)"},
    {"method": "sendPoll", "param": "close_date", "from": "Option(u64)", "to": "Option(DateTime)"},
    {"method": "banChatMember", "param": "until_date", "from": "Option(u64)", "to": "Option(DateTime)"},
    {"method": "kickChatMember", "param": "until_date", "from": "Option(u64)", "to": "Option(DateTime)"},
    {"method": "restrictChatMember", "param": "until_date", "from": "Option(u64)", "to": "Option(DateTime)"},
    {"method": "approveSuggestedPost", "param": "send_date", "from": "Option(u64)", "to": "Option(DateTime)"},
    {"method": "createChatInviteLink", "param": "expire_date", "from": "Option(i64)", "to": "Option(DateTime)"},
    {"method": "editChatInviteLink", "param": "expire_date", "from": "Option(i64)", "to": "Option(DateTime)"},
    {"method": "setUserEmojiStatus", "param": "emoji_status_expiration_date", "from": "Option(i64)", "to": "Option(DateTime)"},
]

ir_methods = {m["name"]: m for m in IR["methods"]}
overrides = {"_provenance": {
    "source": "extracted from crates/teloxide-core/schema.ron + src/codegen/patch.rs at teloxide PR510 base 7fd5c910 for the replacement-readiness candidate generator",
    "patch_ty": "patch.rs patch_ty list (11 entries), teloxide type choices not present in HTML",
    "param_ty/return_ty": "present only where the RON type differs from the DOM-derived base mapping; teloxide newtypes/widths/unions",
    "sibling/validation/multipart/tg_*": "verbatim teloxide generation metadata with no HTML source",
}, "patch_ty": patch_ty, "methods": {}}
# tg_categories
tci = RON.find("tg_categories:")
tgc_text = RON[tci:]
tg_categories = dict(re.findall(r'"([^"]+)":\s*"([^"]*)"', tgc_text.split("]")[0] if "]" in tgc_text else tgc_text))
# tg_categories block ends at file end typically; restrict to lines with colon-string pattern before final }
tg_categories = {}
for line in tgc_text.splitlines():
    m = re.match(r'\s*"([^"]+)":\s*"([^"]*)"', line)
    if m: tg_categories[m.group(1)] = m.group(2)
overrides["tg_categories"] = tg_categories
ver = re.search(r'api_version:\s*ApiVersion\(ver:\s*"([^"]*)",\s*date:\s*"([^"]*)"', RON)
overrides["api_version"] = {"ver": ver.group(1), "date": ver.group(2)} if ver else {}

n_ov = 0
for name, m in ir_methods.items():
    ron = methods.get(name)
    if ron is None: continue
    entry = {}
    if ron["tg_category"]: entry["tg_category"] = ron["tg_category"]
    if ron["tg_doc"]: entry["tg_doc"] = ron["tg_doc"]
    if ron["validation"]: entry["validation"] = ron["validation"]
    if ron["sibling"]: entry["sibling"] = ron["sibling"]
    if ron["multipart"]: entry["multipart"] = ron["multipart"]
    base_ret = dom_base(m["return_type"], True)
    if ron["return_ty"] != base_ret:
        entry["return_ty"] = ron["return_ty"]; n_ov += 1
    pov = {}
    for a in m["args"]:
        rty = ron["params"].get(a["name"])
        if rty is None: continue
        base = dom_base(a["type"], a["required"])
        if rty != base:
            pov[a["name"]] = rty; n_ov += 1
    if pov: entry["param_ty"] = pov
    if entry: overrides["methods"][name] = entry
print("type overrides:", n_ov, "methods with any override:", len(overrides["methods"]))
print("tg_categories:", len(tg_categories), "api_version:", overrides["api_version"])


# --- synthetic (RON-only) methods: teloxide inventions with no HTML source ---
def parse_doc(body):
    m = re.search(r"Doc\(", body)
    if not m: return {"md": "", "md_links": {}}
    inside, _ = balanced(body, m.end()-1)
    md_f = field(inside, "md")
    md = unquote(expr_str(md_f).strip()) if md_f else ""
    links = {}
    lm = re.search(r"md_links:\s*\{", inside)
    if lm:
        # scan to matching close brace, string-aware
        depth = 0; instr = False; esc = False; ltext = ""
        for i in range(lm.end()-1, len(inside)):
            c = inside[i]
            if instr:
                if esc: esc = False
                elif c == "\\": esc = True
                elif c == '"': instr = False
            elif c == '"': instr = True
            elif c == "{": depth += 1
            elif c == "}":
                depth -= 1
                if depth == 0:
                    ltext = inside[lm.end():i]; break
        for km in re.finditer(r'"((?:[^"\\]|\\.)*)":\s*"((?:[^"\\]|\\.)*)"', ltext):
            links[json.loads('"'+km.group(1)+'"')] = json.loads('"'+km.group(2)+'"')
    return {"md": md, "md_links": links}

synthetic = {}
for body in parse_method_blocks(RON):
    names_raw = expr_str(field(body, "names"))
    tup = re.findall(r'"([^"]*)"', names_raw)
    if len(tup) != 3: continue
    camel = tup[0]
    if camel in ir_methods: continue
    params = []
    plist = field(body, "params")
    if plist and plist[0] == "list":
        inner = plist[1]
        for pm in re.finditer(r"\bParam\(", inner):
            pinside, _ = balanced(inner, pm.end()-1)
            pname = unquote(expr_str(field(pinside, "name")).strip())
            pty = parse_ty(expr_str(field(pinside, "ty")))
            descr_f = field(pinside, "descr")
            descr = {"md": "", "md_links": {}}
            if descr_f and descr_f[0] == "tuple":
                descr = parse_doc("Doc(" + descr_f[1] + ")")
            elif descr_f and descr_f[0] == "expr" and descr_f[1].startswith("Doc("):
                descr = parse_doc(descr_f[1])
            params.append({"name": pname, "ty": pty, "descr": descr})
    sibling_f = field(body, "sibling")
    sibling = None
    if sibling_f and sibling_f[0] == "expr" and sibling_f[1].startswith("Some"):
        sibling = unquote(re.search(r'"([^"]*)"', sibling_f[1]).group(1))
    validation_f = field(body, "validation")
    validation = None
    if validation_f and validation_f[0] == "expr" and validation_f[1].startswith("Some"):
        validation = unquote(re.search(r'"([^"]*)"', validation_f[1]).group(1))
    mp_f = field(body, "multipart")
    multipart = re.findall(r'"([^"]*)"', mp_f[1]) if mp_f and mp_f[0] == "list" else []
    synthetic[camel] = {
        "names": tup,
        "return_ty": parse_ty(expr_str(field(body, "return_ty"))),
        "doc": parse_doc(body),
        "tg_doc": unquote(expr_str(field(body, "tg_doc")).strip()) if field(body, "tg_doc") else None,
        "tg_category": unquote(expr_str(field(body, "tg_category")).strip()) if field(body, "tg_category") else None,
        "validation": validation,
        "sibling": sibling,
        "multipart": multipart,
        "params": params,
    }
overrides["synthetic_methods"] = synthetic
overrides["_provenance"]["synthetic_methods"] = "methods present in schema.ron but absent from the documented API (sibling *Inline splits, aliases); emitted verbatim as teloxide-owned data"
print("synthetic methods:", sorted(synthetic.keys()))



# --- destination overrides: RON-only params replace documented destination params ---
dest_overrides = {}
for body in parse_method_blocks(RON):
    names_raw = expr_str(field(body, "names"))
    tup = re.findall(r'"([^"]*)"', names_raw)
    if len(tup) != 3: continue
    camel = tup[0]
    if camel not in ir_methods: continue
    ron_params = {}
    plist = field(body, "params")
    if plist and plist[0] == "list":
        inner = plist[1]
        for pm in re.finditer(r"\bParam\(", inner):
            pinside, _ = balanced(inner, pm.end()-1)
            pname = unquote(expr_str(field(pinside, "name")).strip())
            pty = parse_ty(expr_str(field(pinside, "ty")))
            descr = {"md": "", "md_links": {}}
            descr_f = field(pinside, "descr")
            if descr_f and descr_f[0] == "expr" and descr_f[1].startswith("Doc("):
                descr = parse_doc(descr_f[1])
            ron_params[pname] = {"ty": pty, "descr": descr}
    ir_param_names = {a["name"] for a in ir_methods[camel]["args"]}
    only_ron = [n for n in ron_params if n not in ir_param_names]
    only_ir = [n for n in ir_param_names if n not in ron_params]
    sibling_f2 = field(body, "sibling")
    has_sibling = bool(sibling_f2 and sibling_f2[0] == "expr" and sibling_f2[1].startswith("Some"))
    if only_ir and (only_ron or has_sibling):
        dest_overrides[camel] = {
            "drop": sorted(only_ir),
            "add": [{"name": n, "ty": ron_params[n]["ty"], "descr": ron_params[n]["descr"]} for n in only_ron],
        }
overrides["destination_overrides"] = dest_overrides
overrides["_provenance"]["destination_overrides"] = "RON-only destination params (e.g. synthetic TargetMessage) replacing documented chat_id/message_id/inline_message_id; derived as set difference RON vs IR"
print("destination overrides:", {k: (v["drop"], [a["name"] for a in v["add"]]) for k, v in dest_overrides.items()})

# Historical input uses RON spellings; emitted type overrides use
# externally tagged JSON for the Rust Type enum, not expression strings.
def structured_type(expr):
    if expr in {"True", "u8", "u16", "u32", "i32", "u64", "i64", "f64",
                "bool", "String", "Url", "DateTime"}:
        return expr
    match = re.fullmatch(r"(Option|ArrayOf|RawTy)\((.*)\)", expr)
    if not match:
        raise ValueError(f"unknown historical type expression: {expr!r}")
    key, inner = match.groups()
    return {key: json.loads(inner) if key == "RawTy" else structured_type(inner)}


for rule in overrides["methods"].values():
    if "return_ty" in rule:
        rule["return_ty"] = structured_type(rule["return_ty"])
    if "param_ty" in rule:
        rule["param_ty"] = {name: structured_type(ty) for name, ty in rule["param_ty"].items()}
for rule in overrides["destination_overrides"].values():
    for param in rule["add"]:
        param["ty"] = structured_type(param["ty"])
for method in overrides["synthetic_methods"].values():
    if "return_ty" in method:
        method["return_ty"] = structured_type(method["return_ty"])
    for param in method["params"]:
        param["ty"] = structured_type(param["ty"])
for rule in overrides["patch_ty"]:
    for key in ("from", "to"):
        rule[key] = structured_type(rule[key])


out = ROOT / "crates/teloxide-core/src/codegen/schema_overrides.json"
out.write_text(json.dumps(overrides, indent=1, sort_keys=True) + "\n")
print("wrote", out)
