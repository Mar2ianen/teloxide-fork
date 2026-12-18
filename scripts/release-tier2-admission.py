#!/usr/bin/env python3
"""Read-only admission check for an explicitly reviewed Telorite release."""
import argparse
import json
import re
import subprocess
import sys
import tomllib

REPO = "Telorite/telorite"
REPO_ID = 1314387664
PATH = ".github/workflows/release-tier2-platforms.yml"
JOBS = {
    "Tier 2 release platforms required": ("Require every Tier 2 platform",),
    "Bind reviewed release candidate": ("Validate exact release candidate",),
    "Tier 2 macOS native": ("Run macOS ordinary lifecycle",),
    "Tier 2 Windows native": ("Run Windows ordinary lifecycle",),
    "Tier 2 Linux ARM64 native": ("Run Linux ARM64 ordinary lifecycle",),
    "Tier 2 Windows ARM64 native": ("Run Windows ARM64 ordinary lifecycle",),
    "Tier 2 FreeBSD VM": ("Run FreeBSD ordinary lifecycle in guest",),
    "Tier 2 WASM runtimes": (
        "Run Workerd ordinary lifecycle", "Run portable WASM ordinary lifecycle",
    ),
}

RUNNER_LABELS = {
    "Tier 2 release platforms required": "ubuntu-26.04",
    "Bind reviewed release candidate": "ubuntu-26.04",
    "Tier 2 macOS native": "macos-26",
    "Tier 2 Windows native": "windows-2025",
    "Tier 2 FreeBSD VM": "ubuntu-26.04",
    "Tier 2 WASM runtimes": "ubuntu-26.04",
    "Tier 2 Linux ARM64 native": "ubuntu-26.04-arm",
    "Tier 2 Windows ARM64 native": "windows-11-arm",
}


class Blocked(ValueError):
    pass


def require(condition, reason):
    if not condition:
        raise Blocked(reason)


def command(*args):
    try:
        return subprocess.check_output(args, text=True, timeout=60).strip()
    except (OSError, subprocess.SubprocessError) as error:
        raise Blocked(f"{args[0]} failed: {error}") from error


def api(suffix="", *, pages=False):
    args = ("--paginate", "--slurp") if pages else ()
    root = f"repos/{REPO}"
    return json.loads(command("gh", "api", "--hostname", "github.com", *args,
                              f"{root}/{suffix}" if suffix else root))


def check_run(run, version, candidate, run_id, workflow_id):
    require(run["id"] == run_id and run["workflow_id"] == workflow_id
            and run["event"] == "workflow_dispatch"
            and run["path"].split("@", 1)[0] == PATH
            and all(run[key]["id"] == REPO_ID and run[key]["full_name"] == REPO
                    for key in ("repository", "head_repository")),
            "run is not a dispatch of the canonical repository workflow")
    require(run["head_branch"] == "master",
            "release admission requires a dispatch from canonical master")
    require(run["head_sha"] == candidate
            and run["display_title"] == f"Tier 2 release / {version} / {candidate}",
            "run does not bind the exact approved commit and version")
    require(run["status"] == "completed" and run["conclusion"] == "success",
            f"current run attempt is not successful: {run['status']}/{run['conclusion']}")
    return run["run_attempt"]


def check_jobs(pages, run_id, attempt, candidate):
    jobs = [job for page in pages for job in page["jobs"]]
    require(len(jobs) == len(JOBS) and {j["name"] for j in jobs} == JOBS.keys(),
            "run does not have the exact expected Tier 2 job set")
    summary = []
    for job in jobs:
        name = job["name"]
        require(job["run_id"] == run_id and job["run_attempt"] == attempt
                and job["head_sha"] == candidate and job["status"] == "completed"
                and job["conclusion"] == "success",
                f"{name}: not successful in the current exact attempt")
        require(job["labels"] == [RUNNER_LABELS[name]],
                f"{name}: incorrect hosted runner label")
        for step in JOBS[name]:
            statuses = [(s["status"], s["conclusion"]) for s in job["steps"] if s["name"] == step]
            require(statuses == [("completed", "success")],
                    f"{name}: required runner step didn't complete successfully: {step}")
        summary.append((name, job["id"]))
    return sorted(summary)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version", help="exact release Cargo version, without v prefix")
    parser.add_argument("approved_commit", help="full SHA of the independently reviewed release")
    parser.add_argument("run_id", type=int, help="hosted GitHub Actions run ID")
    args = parser.parse_args()
    version, candidate, run_id = args.version, args.approved_commit, args.run_id
    require(re.fullmatch(r"[a-f0-9]{40}", candidate), "expected a full lowercase release SHA")
    require(run_id > 0, "expected a positive Actions run ID")
    require(command("git", "rev-parse", "--show-prefix") == "", "run from the repository root")
    require(command("git", "rev-parse", "HEAD") == candidate, "checkout is not the approved commit")
    require(not command("git", "status", "--porcelain", "--untracked-files=all"),
            "release checkout is not clean")
    manifest = command("git", "show", f"{candidate}:crates/teloxide/Cargo.toml")
    require(tomllib.loads(manifest)["package"]["version"] == version,
            "release version differs from the checked-in facade Cargo version")
    command("git", "cat-file", "-e", f"{candidate}:{PATH}")
    repo = api()
    require(repo["id"] == REPO_ID and repo["full_name"] == REPO, "canonical repository identity changed")
    require(api("branches/master")["commit"]["sha"] == candidate,
            "the exact approved candidate is not the canonical master tip")
    workflow = api(f"actions/workflows/{PATH.rsplit('/', 1)[1]}")
    require(workflow["path"] == PATH and workflow["state"] == "active",
            "canonical Tier 2 workflow is missing or inactive")
    run_path = f"actions/runs/{run_id}"
    attempt = check_run(api(run_path), version, candidate, run_id, workflow["id"])
    jobs = check_jobs(api(f"{run_path}/attempts/{attempt}/jobs?per_page=100", pages=True),
                      run_id, attempt, candidate)
    require(check_run(api(run_path), version, candidate, run_id, workflow["id"]) == attempt,
            "run changed during verification")
    require(api("branches/master")["commit"]["sha"] == candidate
            and command("git", "rev-parse", "HEAD") == candidate
            and not command("git", "status", "--porcelain", "--untracked-files=all"),
            "canonical master or local checkout changed during verification")
    print(f"PASS Tier 2: {REPO} {version} {candidate}, run {run_id} attempt {attempt}")
    for name, job_id in jobs:
        print(f"  {name}: https://github.com/{REPO}/actions/runs/{run_id}/job/{job_id}")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError) as error:
        print(f"BLOCKED Tier 2 release: {error}", file=sys.stderr)
        sys.exit(1)
