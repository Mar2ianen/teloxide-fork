import tempfile
import tomllib
import unittest
from pathlib import Path

from check_downstream import ROOT, patch_manifest


class DownstreamManifestTests(unittest.TestCase):
    def rewrite(self, source: str, expected_count: int) -> str:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "Cargo.toml"
            path.write_bytes(source.encode())
            self.assertEqual(patch_manifest(path), expected_count)
            updated = path.read_bytes()
            self.assertEqual(patch_manifest(path), 0)
            self.assertEqual(path.read_bytes(), updated)
            return updated.decode()

    def test_current_and_historical_sources_keep_import_keys_and_options(self):
        for base in (
            "https://github.com/Telorite/telorite",
            "https://github.com/Mar2ianen/teloxide-fork",
        ):
            for suffix in ("", ".git", "/", ".git/"):
                with self.subTest(base=base, suffix=suffix):
                    source = f"""[dependencies]
teloxide = {{ git = "{base}{suffix}", branch = "next", features = ["macros"], default-features = false }}
telorite-core = {{ version = ">=0.16, <1", git = '{base}{suffix}', rev = "abc", optional = true }}
"tg_sdk" = {{ package = "telorite", git = "{base}{suffix}", tag = "v1" }} # keep alias
client_alias = {{ package = "teloxide-core", git = "{base}{suffix}" }}
"""
                    updated = self.rewrite(source, 4)
                    entries = tomllib.loads(updated)["dependencies"]
                    facade = (ROOT / "crates/teloxide").as_posix()
                    core = (ROOT / "crates/teloxide-core").as_posix()
                    self.assertEqual(entries, {
                        "teloxide": {
                            "path": facade, "package": "telorite",
                            "features": ["macros"], "default-features": False,
                        },
                        "telorite-core": {
                            "path": core, "version": ">=0.16, <1", "optional": True,
                        },
                        "tg_sdk": {"path": facade, "package": "telorite"},
                        "client_alias": {"path": core, "package": "telorite-core"},
                    })
                    self.assertIn('"tg_sdk" =', updated)
                    self.assertIn("# keep alias", updated)

    def test_other_sources_and_packages_are_unchanged(self):
        source = """[dependencies]
teloxide = { git = "https://github.com/teloxide/teloxide" }
telorite = { git = "https://github.com/Telorite/telorite-example" }
nearby = { package = "telorite", git = "https://github.com/Telorite/telorite/other" }
embedded = { package = "telorite", git = "https://example.test/https://github.com/Telorite/telorite" }
query = { package = "telorite", git = "https://github.com/Telorite/telorite?x=y" }
foreign = { package = "unrelated", git = "https://github.com/Telorite/telorite" }
unlisted = { git = "https://github.com/Telorite/telorite" }
registry_only = { package = "telorite", version = "0.21" }
local_only = { package = "telorite-core", path = "../core" }
[package.metadata]
telorite = { git = "https://github.com/Telorite/telorite" }
"""
        self.assertEqual(self.rewrite(source, 0), source)

    def test_dependency_tables_and_crlf(self):
        source = """[workspace.dependencies]
root = { package = "telorite", git = "https://github.com/Telorite/telorite" }
[target.'cfg(unix)'.dev-dependencies]
unix_core = { package = "teloxide-core", git = "https://github.com/Mar2ianen/teloxide-fork.git" }
[build-dependencies]
telorite = { git = "https://github.com/Telorite/telorite/" }
[patch.crates-io]
telorite = { git = "https://github.com/Telorite/telorite" }
""".replace("\n", "\r\n")
        updated = self.rewrite(source, 3)
        self.assertEqual(updated.count("\r\n"), source.count("\r\n"))
        entries = tomllib.loads(updated)
        self.assertIn("path", entries["workspace"]["dependencies"]["root"])
        self.assertIn("path", entries["target"]["cfg(unix)"]["dev-dependencies"]["unix_core"])
        self.assertIn("path", entries["build-dependencies"]["telorite"])
        self.assertEqual(entries["patch"]["crates-io"]["telorite"]["git"],
                         "https://github.com/Telorite/telorite")

    def test_quoted_manifest_example_is_unchanged(self):
        source = """[package.metadata]
example = '''
[dependencies]
telorite = { git = "https://github.com/Telorite/telorite" }
'''
[dependencies]
telorite-core = { git = "https://github.com/Telorite/telorite" }
"""
        updated = self.rewrite(source, 1)
        self.assertEqual(tomllib.loads(updated)["package"]["metadata"],
                         tomllib.loads(source)["package"]["metadata"])


if __name__ == "__main__":
    unittest.main()
