import importlib.util
import tempfile
import unittest
from pathlib import Path

SPEC = importlib.util.spec_from_file_location(
    "check_utf16_lean_axioms", Path(__file__).with_name("check_utf16_lean_axioms.py")
)
CHECKER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(CHECKER)


def audit_source(imports, listed):
    import_lines = "\n".join(f"import {module}" for module in imports)
    listed_lines = ", ".join(f"`{module}" for module in listed)
    return (
        f"{import_lines}\n\n"
        f"private def utf16AuditSourceModules : Array Lean.Name :=\n"
        f"  #[{listed_lines}]\n"
    )


class AuditModuleCoverageTests(unittest.TestCase):
    def run_coverage(self, files, source):
        with tempfile.TemporaryDirectory() as tmp:
            lean_dir = Path(tmp)
            for relative, text in files.items():
                path = lean_dir / relative
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8")
            CHECKER.check_audit_module_coverage(source, lean_dir)

    def test_listed_and_transitively_imported_theorem_module_passes(self):
        self.run_coverage(
            {
                "Spec/Foo.lean": "theorem foo : True := trivial\n",
                "Proofs/Bar.lean": "import Spec.Foo\ntheorem bar : True := trivial\n",
            },
            audit_source(["Proofs.Bar"], ["Spec.Foo", "Proofs.Bar"]),
        )

    def test_unlisted_theorem_module_fails_and_names_file(self):
        with self.assertRaisesRegex(SystemExit, r"Spec[\\/]NewThing\.lean \(Spec\.NewThing\)"):
            self.run_coverage(
                {
                    "Spec/NewThing.lean": "theorem new_thing : True := trivial\n",
                    "Proofs/Bar.lean": "import Spec.NewThing\ntheorem bar : True := trivial\n",
                },
                audit_source(["Proofs.Bar"], ["Proofs.Bar"]),
            )

    def test_listed_but_not_imported_theorem_module_fails(self):
        with self.assertRaisesRegex(SystemExit, "not in the transitive import closure"):
            self.run_coverage(
                {"Spec/Foo.lean": "theorem foo : True := trivial\n"},
                audit_source([], ["Spec.Foo"]),
            )

    def test_private_theorem_module_must_be_listed(self):
        with self.assertRaisesRegex(SystemExit, r"Spec[\\/]Priv\.lean"):
            self.run_coverage(
                {
                    "Spec/Priv.lean": "private theorem helper : True := trivial\n",
                    "Proofs/Bar.lean": "import Spec.Priv\ntheorem bar : True := trivial\n",
                },
                audit_source(["Proofs.Bar"], ["Proofs.Bar"]),
            )

    def test_theorem_free_unlisted_module_passes(self):
        # Mirrors Spec/EphemeralAddress.lean / Spec/MarkdownLink.lean today:
        # definitions only, hence no markers to miss.
        self.run_coverage(
            {
                "Spec/OnlyDefs.lean": "def code : Nat := 0\n",
                "Proofs/Bar.lean": "theorem bar : True := trivial\n",
            },
            audit_source(["Proofs.Bar"], ["Proofs.Bar"]),
        )

    def test_parse_audited_modules(self):
        source = audit_source([], ["Spec.Foo", "Proofs.Bar"])
        self.assertEqual(
            CHECKER.parse_audited_modules(source), {"Spec.Foo", "Proofs.Bar"}
        )

    def test_import_closure_follows_indirect_modules(self):
        sources = {
            "Proofs.Bar": "import LeanRustGen.Obligation\n",
            "LeanRustGen.Obligation": "import Spec.Foo\n",
            "Spec.Foo": "",
        }
        self.assertEqual(
            CHECKER.import_closure(["Proofs.Bar"], sources),
            {"Proofs.Bar", "LeanRustGen.Obligation", "Spec.Foo"},
        )


if __name__ == "__main__":
    unittest.main()
