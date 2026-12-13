#!/usr/bin/env python3
"""Check optimized LLVM of the production policy against the independent Lean spec."""

import argparse
import hashlib
import pathlib
import re
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
POLICY = ROOT / "crates/teloxide/src/config_limits.rs"
SPEC = pathlib.Path(__file__).with_name("Spec.lean")
TOOLCHAIN = "+nightly-2026-04-01"
TARGETS = {
    "x86_64-unknown-linux-gnu": 64,
    "i686-unknown-linux-gnu": 32,
    "wasm32-unknown-emscripten": 32,
}
WRAPPERS = """#[path = "policy.rs"]
mod policy;
#[no_mangle]
pub extern "C" fn check_queue(x: usize, cap: usize) -> bool {
    policy::worker_queue_size_valid(x, cap)
}
#[no_mangle]
pub extern "C" fn check_limit(x: u8) -> bool { policy::polling_limit_valid(x) }
#[no_mangle]
pub extern "C" fn check_timeout(x: u64) -> bool { policy::polling_timeout_valid(x) }
"""
# Starting from the existing valid program, independently alter each boundary.
MUTATIONS = {
    "queue_admits_zero": (
        "check_queue", "size != 0 && size <= max_permits", "size <= max_permits", "0 1",
    ),
    "queue_rejects_max": ("check_queue", "size <= max_permits", "size < max_permits", "1 1"),
    "poll_accepts_101": ("check_limit", "limit <= 100", "limit <= 101", "101"),
    "timeout_accepts_2p32": (
        "check_timeout", "seconds <= u32::MAX as u64",
        "seconds <= (u32::MAX as u64 + 1)", "4294967296",
    ),
}
REG = r"%[-.A-Za-z0-9_]+"
OPERAND = rf"(?:{REG}|-?\d+|true|false)"


def run(cmd, cwd):
    return subprocess.run(cmd, cwd=cwd, text=True, capture_output=True, check=False, timeout=30)


def need(condition, message):
    if not condition:
        raise ValueError(message)


def parse_function(ir, name, args):
    matches = re.findall(
        rf"^define [^\n]*\bi1 @{name}\(([^\n()]*)\)[^\n]* \{{\n(.*?)^\}}",
        ir,
        re.M | re.S,
    )
    need(len(matches) == 1, f"expected exactly one i1 definition for {name}")
    signature, body = matches[0]
    args_ir = signature.split(", ")
    need(len(args_ir) == len(args), f"unexpected arity in {name}")
    values = {}
    for arg_ir, (width, variable) in zip(args_ir, args):
        match = re.fullmatch(rf"i{width}(?: noundef| zeroext)* ({REG})", arg_ir)
        need(match is not None, f"unsupported argument: {arg_ir}")
        need(match[1] not in values, f"duplicate argument: {arg_ir}")
        values[match[1]] = (width, variable)

    def get(token, width):
        if token.startswith("%"):
            actual, expression = values[token]
            need(actual == width, f"operand width mismatch: {token}")
            return expression
        if width == 1:
            need(token in {"true", "false"}, f"unsupported i1 literal: {token}")
            return token
        value = int(token)
        need(-(1 << (width - 1)) <= value < (1 << width), "out-of-range LLVM literal")
        return str(value % (1 << width))

    # Translate only single-block SSA. Unsupported LLVM (including flags that
    # could introduce poison, loads, calls, branches, and signed comparisons)
    # fails closed rather than being erased.
    lines = [line.strip() for line in body.strip().splitlines()]
    need(lines[0] == "start:", f"unexpected basic block in {name}")
    for line in lines[1:-1]:
        match = re.fullmatch(
            rf"({REG}) = (add|icmp (?:eq|ne|ult|ule|ugt|uge)|and|or|xor) "
            rf"i(1|8|32|64) ({OPERAND}), ({OPERAND})",
            line,
        )
        need(match is not None, f"unsupported LLVM instruction: {line}")
        reg, op, width, left, right = match.groups()
        width = int(width)
        left, right = get(left, width), get(right, width)
        need(reg not in values, f"redefined SSA register {reg}")
        if op == "add":
            need(width != 1, "unsupported add i1")
            values[reg] = (width, f"(({left} + {right}) % {1 << width})")
        elif op.startswith("icmp "):
            relation = {"eq": "=", "ne": "≠", "ult": "<", "ule": "≤", "ugt": ">", "uge": "≥"}
            need(width != 1, "unsupported icmp i1")
            values[reg] = (1, f"(decide ({left} {relation[op[5:]]} {right}))")
        else:
            need(width == 1, f"unsupported width for {op}")
            operator = {"and": "Bool.and", "or": "Bool.or", "xor": "Bool.xor"}[op]
            values[reg] = (1, f"({operator} {left} {right})")
    ret = re.fullmatch(rf"ret i1 ({OPERAND})", lines[-1])
    need(ret is not None, f"unsupported terminator: {lines[-1]}")
    return get(ret[1], 1)


def generate(ir, queue_width, mutant=None, witness=None):
    spec = SPEC.read_text()
    scope = "namespace Teloxide.ConfigLimits.BitProof"
    proof = [scope]
    targets = [
        ("check_queue", [(queue_width, "x"), (queue_width, "cap")], "queue"),
        ("check_limit", [(8, "x")], "pollingLimit"),
        ("check_timeout", [(64, "x")], "pollingTimeout"),
    ]
    for name, args, oracle in targets:
        variables = " ".join(f"({v} : Nat)" for _, v in args)
        applied = " ".join(v for _, v in args)
        formula = parse_function(ir, name, args)
        proof.append(f"def llvm_{name} {variables} : Bool := {formula}")
        if name == mutant:
            proof.extend([
                f"theorem {name}_counterexample :",
                f"    llvm_{name} {witness} ≠ {oracle} {witness} := by decide",
                f"#print axioms {name}_counterexample",
            ])
        else:
            width = args[0][0]
            modulus = 1 << width
            premises = " ".join(
                f"({'_' if name == 'check_timeout' else ''}h{v} : {v} < {1 << w})"
                for w, v in args
            )
            cap = "cap" if name == "check_queue" else "100"
            cap_bound = "by omega" if name == "check_queue" else "by decide"
            proof.extend([
                f"theorem {name}_refines {variables} {premises} :",
                f"    llvm_{name} {applied} = {oracle} {applied} := by",
                f"  unfold llvm_{name} {oracle}",
                "  rw [decide_eq_decide]",
            ])
            if name == "check_timeout":
                proof[-1] += " <;> rfl"
            else:
                proof.append(f"  exact shiftedLt x {cap} {modulus} hx ({cap_bound})")
            proof.append(f"#print axioms {name}_refines")
    proof.append("end Teloxide.ConfigLimits.BitProof")
    return spec + "\n" + "\n".join(proof) + "\n"


def verify(target, lean, rustc, out):
    width = TARGETS[target]
    original = POLICY.read_text()
    for label in (None, *MUTATIONS):
        name = None
        witness = None
        source_path = POLICY
        if label:
            name, old, new, witness = MUTATIONS[label]
            need(original.count(old) == 1, f"cannot uniquely mutate {label}")
            source_path = out / "policy.rs"
            source_path.write_text(original.replace(old, new))
        (out / "wrapper.rs").write_text(
            WRAPPERS.replace('"policy.rs"', '"' + source_path.as_posix() + '"')
        )
        rust = run(
            [rustc, TOOLCHAIN, "--target", target, "--crate-type", "lib", "--edition", "2021",
             "--emit", "llvm-ir", "-C", "opt-level=1", "wrapper.rs", "-o", "policy.ll"],
            out,
        )
        need(rust.returncode == 0, rust.stderr or "rustc failed")
        ir = (out / "policy.ll").read_text()
        need(f'target triple = "{target}"' in ir, f"unexpected target triple for {target}")
        proof_file = out / "Proof.lean"
        if label:
            # First verify the original refinement really fails. Infrastructure
            # failures and errors in unrelated theorems do not count.
            code = generate(ir, width)
            proof_file.write_text(code)
            result = run([lean, "Proof.lean"], out)
            output = result.stdout + result.stderr
            errors = re.findall(r"^Proof\.lean:(\d+):\d+: error", output, re.M)
            lines = code.splitlines()
            start = next(i for i, line in enumerate(lines, 1)
                         if line.startswith(f"theorem {name}_refines "))
            end = lines.index(f"#print axioms {name}_refines") + 1
            need(result.returncode == 1 and errors and
                 all(start <= int(line) < end for line in errors),
                 f"{label} did not fail its refinement (Lean exit {result.returncode}): {output}")
        proof_file.write_text(generate(ir, width, name, witness))
        result = run([lean, "Proof.lean"], out)
        output = result.stdout + result.stderr
        need(result.returncode == 0, f"Lean exit {result.returncode}: {output}")
        axiom_lists = re.findall(r"depends on axioms: \[([^\]]*)\]", output)
        need(len(axiom_lists) + output.count("does not depend on any axioms") == 4,
             f"missing kernel audit: {output}")
        for axioms in axiom_lists:
            allowed = {"propext", "Classical.choice", "Quot.sound"}
            need(set(re.split(r",\s*", axioms.strip())) <= allowed, f"nonstandard axioms: {axioms}")
        if label is None:
            print(f"{target}: 3 kernel-checked refinements")
        else:
            print(f"{target}: kernel-checked counterexample rejects {label}")
        print(output.rstrip())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lean", default="lean", help="Lean v4.35.0 executable")
    parser.add_argument("--rustc", default="rustc", help="rustup rustc proxy")
    parser.add_argument("--target", action="append", choices=TARGETS)
    args = parser.parse_args()
    version = run([args.lean, "--version"], ROOT)
    need(version.returncode == 0 and "version 4.35.0," in version.stdout, version.stdout + version.stderr)
    print(f"Production policy SHA-256: {hashlib.sha256(POLICY.read_bytes()).hexdigest()}")
    for target in args.target or TARGETS:
        with tempfile.TemporaryDirectory(prefix="teloxide-config-proof-") as workdir:
            verify(target, args.lean, args.rustc, pathlib.Path(workdir))


if __name__ == "__main__":
    main()
