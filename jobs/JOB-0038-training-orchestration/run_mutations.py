"""JOB-0038 mutation harness: prove the orchestration tests actually bite.

Each mutation edits exactly one spot in one product module, runs the new test
files, keeps the raw pytest output, then restores the file **byte for byte** with a
SHA-256 check before and after. Run from ``D:\\WorldCreation``:

    python jobs/JOB-0038-training-orchestration/run_mutations.py

Writes ``jobs/JOB-0038-training-orchestration/_mutations/<id>.{mutated.py,pytest.txt,restore.txt}``.

Four of the six mutations are "cheat by changing semantics" mutations: they make a
test pass by weakening behaviour a real user depends on (a missing model reported
as zeros, a cancel downgraded to a hint, a crash auto-restarted instead of
reported, an unmeasured length printed as 0). They exist to show that the tests
would notice a lie, not just a typo.
"""

from __future__ import annotations

import hashlib
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

JOB_DIR = Path(__file__).resolve().parent
REPO = JOB_DIR.parent.parent
TRAINING = REPO / "services" / "training"
OUT = JOB_DIR / "_mutations"

TESTS = [
    "tests/test_no_spawn.py",
    "tests/test_artifact.py",
    "tests/test_progress.py",
    "tests/test_runstate.py",
    "tests/test_evalaudit.py",
]


@dataclass(frozen=True)
class Mutation:
    ident: str
    title: str
    kind: str
    relative: str
    old: str
    new: str


MUTATIONS = (
    Mutation(
        ident="M1",
        title="a missing adapter is reported as zeros instead of exit 3 (honesty regression)",
        kind="semantic-cheat",
        relative="worldcreation_training/evalmetrics.py",
        old=(
            "    if not root.is_dir():\n"
            "        raise EnvironmentUnavailable(\n"
            '            f"eval-audit: adapter directory not found: {root}; an audit of a run that "\n'
            '            "produced no adapter cannot be produced, and this is an environment "\n'
            '            "problem, not a zero",\n'
            '            code="adapter-missing",\n'
            "        )\n"
        ),
        new=(
            "    if not root.is_dir():\n"
            "        return {\n"
            '            "digest": "0" * 64,\n'
            '            "file_count": 0,\n'
            '            "total_bytes": 0,\n'
            '            "files": [],\n'
            '            "expected_present": [],\n'
            '            "missing_expected": list(EXPECTED_ADAPTER_FILES),\n'
            "        }\n"
        ),
    ),
    Mutation(
        ident="M2",
        title="a cancel becomes an ignorable hint: the phase never changes",
        kind="semantic-cheat",
        relative="worldcreation_training/progress.py",
        old=(
            '        self._cancel_reason = str(reason or "")\n'
            '        self._phase = "cancelling"\n'
        ),
        new='        self._cancel_reason = str(reason or "")\n',
    ),
    Mutation(
        ident="M3",
        title="plan_hash becomes a constant, so the artefact loses its tamper evidence",
        kind="tamper-evidence",
        relative="worldcreation_training/artifact.py",
        old='    body = {key: value for key, value in document.items() if key != "plan_hash"}\n',
        new='    return "0" * 64\n',
    ),
    Mutation(
        ident="M4",
        title="the schedule counts eval samples as training steps",
        kind="arithmetic",
        relative="worldcreation_training/artifact.py",
        old='    train_samples = int(summary.split_counts.get("train", 0))\n',
        new="    train_samples = int(summary.sample_count)\n",
    ),
    Mutation(
        ident="M5",
        title="a previous crash is silently reset instead of reported as inconsistent",
        kind="semantic-cheat",
        relative="worldcreation_training/runstate.py",
        old=(
            "    # Non-terminal phase: the previous process did not finish.\n"
            '    if on_interrupt == "fail":\n'
        ),
        new=(
            "    # Non-terminal phase: the previous process did not finish.\n"
            '    on_interrupt = "reset"\n'
            '    if on_interrupt == "fail":\n'
        ),
    ),
    Mutation(
        ident="M6",
        title="an unmeasured length distribution reports 0 instead of null",
        kind="semantic-cheat",
        relative="worldcreation_training/evalmetrics.py",
        old='            "count": 0,\n            "min": None,\n',
        new='            "count": 0,\n            "min": 0,\n',
    ),
)


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def run_tests() -> str:
    completed = subprocess.run(
        [sys.executable, "-m", "pytest", "-q", "--no-header", *TESTS],
        cwd=str(TRAINING),
        capture_output=True,
        text=True,
    )
    body = completed.stdout + completed.stderr
    return f"[exit code: {completed.returncode}]\n{body}"


def main() -> int:
    OUT.mkdir(parents=True, exist_ok=True)
    failed_to_apply: list[str] = []
    green: list[str] = []
    for mutation in MUTATIONS:
        path = TRAINING / mutation.relative
        original = path.read_bytes()
        before = sha256(original)
        text = original.decode("utf-8")
        occurrences = text.count(mutation.old)
        if occurrences != 1:
            failed_to_apply.append(mutation.ident)
            print(f"{mutation.ident}: anchor found {occurrences} times, skipped")
            continue

        mutated = text.replace(mutation.old, mutation.new).encode("utf-8")
        try:
            path.write_bytes(mutated)
            print(f"\n== {mutation.ident} [{mutation.kind}]: {mutation.title} ==")
            print(f"   file    {mutation.relative}")
            print(f"   before  {before}")
            print(f"   mutated {sha256(mutated)}")
            output = run_tests()
            print(output)
            (OUT / f"{mutation.ident}.mutated.py").write_bytes(mutated)
            (OUT / f"{mutation.ident}.pytest.txt").write_text(output, encoding="utf-8")
        finally:
            path.write_bytes(original)

        after = sha256(path.read_bytes())
        restored = after == before and path.read_bytes() == original
        print(f"   after   {after}  restored={restored}")
        (OUT / f"{mutation.ident}.restore.txt").write_text(
            f"file {mutation.relative}\nkind {mutation.kind}\nbefore {before}\n"
            f"after  {after}\nbyte_identical {restored}\n",
            encoding="utf-8",
        )
        if not restored:
            print(f"{mutation.ident}: RESTORE FAILED", file=sys.stderr)
            return 1
        if "[exit code: 0]" in output:
            green.append(mutation.ident)

    if failed_to_apply:
        print(f"\nnot applied: {', '.join(failed_to_apply)}", file=sys.stderr)
        return 1
    if green:
        print(f"\nmutations that did NOT turn the tests red: {', '.join(green)}", file=sys.stderr)
        return 1
    print(f"\nall {len(MUTATIONS)} mutations applied, observed red, and restored byte-identically")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
