"""JOB-0034 mutation harness: prove the new tests actually bite.

Each mutation is applied to one source file, the new test files are run, the raw
pytest output is kept, and the file is then restored **byte for byte** with a
SHA-256 check before/after. Run from ``D:\\WorldCreation``:

    python jobs/JOB-0034-training-growth/run_mutations.py

Writes ``jobs/JOB-0034-training-growth/_mutations/<id>.{mutated.py,pytest.txt,restore.txt}``.
The harness itself lives outside ``services/training``; the no-subprocess rule
applies to the package, not to this evidence tooling.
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
    "tests/test_redact.py",
    "tests/test_growth.py",
    "tests/test_growth_cli.py",
]


@dataclass(frozen=True)
class Mutation:
    ident: str
    title: str
    relative: str
    old: str
    new: str


MUTATIONS = (
    Mutation(
        ident="M1",
        title="redaction is a no-op (every text rule disabled, only r1 allowlist survives)",
        relative="worldcreation_training/redact.py",
        old=(
            "        if piece:\n"
            "            piece = dictionary.scrub(piece, applied)\n"
            "            piece = _apply_patterns(piece, applied)\n"
        ),
        new="        if piece:\n            pass\n",
    ),
    Mutation(
        ident="M2",
        title="input_hash is a constant, so provenance stops binding its input",
        relative="worldcreation_training/growth.py",
        old='    return hashlib.sha256(canonical_json(provenance_input)).hexdigest()\n',
        new='    return "0" * 64\n',
    ),
    Mutation(
        ident="M3",
        title="sample_hash drops messages, so a swapped message is undetectable",
        relative="worldcreation_training/growth.py",
        old="    content = {key: sample[key] for key in SAMPLE_HASH_KEYS}\n",
        new=(
            "    content = {\n"
            "        key: sample[key] for key in SAMPLE_HASH_KEYS if key != 'messages'\n"
            "    }\n"
        ),
    ),
    Mutation(
        ident="M4",
        title="being_anon ignores the being id, so all beings in a world collapse",
        relative="worldcreation_training/growth.py",
        old=(
            '    material = f"wc-growth-1|{world_id}|{being_id}|{salt}".encode("utf-8")\n'
        ),
        new='    material = f"wc-growth-1|{world_id}|{salt}".encode("utf-8")\n',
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
    for mutation in MUTATIONS:
        path = TRAINING / mutation.relative
        original = path.read_bytes()
        before = sha256(original)
        text = original.decode("utf-8")
        if text.count(mutation.old) != 1:
            failed_to_apply.append(mutation.ident)
            print(f"{mutation.ident}: applied {text.count(mutation.old)} times, skipped")
            continue

        mutated = text.replace(mutation.old, mutation.new).encode("utf-8")
        try:
            path.write_bytes(mutated)
            print(f"\n== {mutation.ident}: {mutation.title} ==")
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
            f"file {mutation.relative}\nbefore {before}\nafter  {after}\n"
            f"byte_identical {restored}\n",
            encoding="utf-8",
        )
        if not restored:
            print(f"{mutation.ident}: RESTORE FAILED", file=sys.stderr)
            return 1

    if failed_to_apply:
        print(f"\nnot applied: {', '.join(failed_to_apply)}", file=sys.stderr)
        return 1
    print("\nall mutations applied, observed and restored")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())