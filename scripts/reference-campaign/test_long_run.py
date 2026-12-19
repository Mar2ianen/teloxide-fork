import importlib.util
from pathlib import Path
import tempfile
import types
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("long_run", Path(__file__).with_name("long-run.py"))
runner = importlib.util.module_from_spec(spec)
spec.loader.exec_module(runner)


class LongRunTests(unittest.TestCase):
    def test_seed_matrix_is_reproducible_unique_and_separate_from_ci(self):
        commit = "1" * 40
        seeds = runner.seeds(commit, 7, 32)
        self.assertEqual(seeds, runner.seeds(commit, 7, 32))
        self.assertEqual(seeds[:8], runner.seeds(commit, 7, 8))
        self.assertEqual(len(set(seeds)), 32)
        self.assertFalse(set(seeds) & {156159, 271828, 314159})
        self.assertNotEqual(seeds, runner.seeds("2" * 40, 7, 32))

    def test_absence_partial_and_failure_are_distinguishable(self):
        with tempfile.TemporaryDirectory() as tmp:
            lane = Path(tmp)
            self.assertEqual(runner.state(lane), (0, "PENDING"))
            first = lane / "attempt-0001"
            first.mkdir()
            self.assertEqual(runner.state(lane), (1, "INTERRUPTED"))
            runner.exclusive(first / "result.json", {"status": "FAIL"})
            self.assertEqual(runner.state(lane), (1, "FAIL"))
            with self.assertRaises(FileExistsError):
                runner.exclusive(first / "result.json", {"status": "PASS"})

    def test_rust_harness_must_execute_the_reviewed_test(self):
        with tempfile.TemporaryDirectory() as tmp:
            plan = {"binaries": {"oracle": {"path": "oracle"}, "render-tests": {"path": "tests"}},
                    "cases": 1}

            def empty(argv, work, deadline, env, stdout):
                self.assertIn("--exact", argv)
                self.assertNotIn("TELOXIDE_TOKEN", env)
                stdout.write(b"test result: ok. 0 passed; 0 failed; 0 ignored;")

            with patch.object(runner, "command", empty):
                with self.assertRaisesRegex(ValueError, "exactly one"):
                    runner.run_lane(plan, "render", 7, Path(tmp), 0)

    def test_short_windows_resume_without_overwriting_evidence(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp)
            evidence = output / "build.txt"
            evidence.touch()
            runner.exclusive(output / "plan.json", {
                "format": 1, "python": runner.sys.version, "lanes": runner.LANES,
                "candidate": "1" * 40, "upstream": {"path": tmp},
                "seeds": [7], "binaries": {},
                "build_record": {"path": str(evidence), "sha256": runner.digest(evidence)},
            })
            args = types.SimpleNamespace(
                out=output, plan_sha256=runner.digest(output / "plan.json"),
                limit=1, seconds=2, status=False, retry_timeout=False,
            )
            with (
                patch.object(runner, "check_checkout"),
                patch.object(runner, "run_lane") as lane,
                patch.object(runner.shutil, "disk_usage", return_value=types.SimpleNamespace(free=runner.MIN_FREE)),
                patch("builtins.print"),
            ):
                self.assertEqual(runner.run_window(args), 1)
                result = output / f"{7:020d}" / "wire/attempt-0001/result.json"
                first = result.read_bytes()
                self.assertEqual(runner.run_window(args), 1)
                self.assertEqual(first, result.read_bytes())
                self.assertEqual([call.args[1] for call in lane.call_args_list], ["wire", "render"])

    def test_status_checks_immutable_plan_before_executing(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(runner, "run_lane") as lane:
            output = Path(tmp)
            runner.exclusive(output / "plan.json", {"info": "not the approved plan"})
            args = types.SimpleNamespace(out=output, plan_sha256="0" * 64)
            with self.assertRaisesRegex(ValueError, "plan digest changed"):
                runner.run_window(args)
            lane.assert_not_called()


if __name__ == "__main__":
    unittest.main()
