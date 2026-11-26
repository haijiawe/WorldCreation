"""Mutation driver for the training measurement code (JOB-0060 unit B3).

Each round: restore pristine -> apply one mutation -> run pytest -q -> restore.
A mutation is KILLED when pytest fails, SURVIVED when it still passes.
"""

import hashlib
import pathlib
import subprocess
import sys

TRAINING = pathlib.Path(r"D:\WorldCreation\services\training")
EVIDENCE = pathlib.Path(r"D:\WorldCreation\.tmp\wave-0060-evidence")
EVIDENCE.mkdir(parents=True, exist_ok=True)

MEASURE = TRAINING / "worldcreation_training" / "measure.py"
EVALREPORT = TRAINING / "worldcreation_training" / "evalreport.py"

FILES = [MEASURE, EVALREPORT]

MUTATIONS = [
    (
        "M1 measure: emit an empty `events` map instead of omitting it",
        MEASURE,
        "    if events:\n        document[\"events\"] = _count(iter(events))",
        "    if True:\n        document[\"events\"] = _count(iter(events))",
    ),
    (
        "M2 measure: swap accepted and rejected counters",
        MEASURE,
        "        document[\"accepted\"] = accepted\n        document[\"rejected\"] = rejected",
        "        document[\"accepted\"] = rejected\n        document[\"rejected\"] = accepted",
    ),
    (
        "M3 measure: report the max as tick_first and the min as tick_last",
        MEASURE,
        'block: dict[str, Any] = {"tick_first": first, "tick_last": last, "tick_span": last - first}',
        'block: dict[str, Any] = {"tick_first": last, "tick_last": first, "tick_span": last - first}',
    ),
    (
        "M4 evalreport: claim zero duplicate rows regardless of the rows",
        EVALREPORT,
        '        "exact_duplicate_rows": duplicate_pairs,',
        '        "exact_duplicate_rows": 0,',
    ),
    (
        "M5 evalreport: claim zero redaction residue",
        EVALREPORT,
        '        "flagged_rows": flagged_rows,',
        '        "flagged_rows": 0,',
    ),
]


def digest(path: pathlib.Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def pytest() -> tuple[int, str]:
    proc = subprocess.run(
        [sys.executable, "-m", "pytest", "tests", "-q"],
        cwd=str(TRAINING),
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    out = (proc.stdout or "") + (proc.stderr or "")
    tail = [line for line in out.splitlines() if line.startswith(("FAILED", "ERROR")) or " passed" in line or " failed" in line]
    return proc.returncode, "\n".join(tail[-6:])


def main() -> int:
    pristine = {p: p.read_bytes() for p in FILES}
    prefix = {p.name: digest(p)[:16] for p in FILES}
    print("pristine:", prefix)
    (EVIDENCE / "pristine.txt").write_text(
        "\n".join(f"{n} {d} {len(pristine[[p for p in FILES if p.name == n][0]])} bytes" for n, d in prefix.items()) + "\n",
        encoding="utf-8",
        newline="\n",
    )

    rc, tail = pytest()
    print(f"baseline pytest exit={rc}\n{tail}")
    (EVIDENCE / "baseline.txt").write_text(f"exit={rc}\n{tail}\n", encoding="utf-8", newline="\n")
    if rc != 0:
        print("baseline is red; refusing to attribute")
        return 2

    results = []
    for name, path, old, new in MUTATIONS:
        try:
            text = pristine[path].decode("utf-8")
            if text.count(old) != 1:
                results.append((name, f"ANCHOR-MISS({text.count(old)})", ""))
                continue
            path.write_text(text.replace(old, new), encoding="utf-8", newline="\n")
            rc, tail = pytest()
            verdict = "KILLED" if rc != 0 else "SURVIVED"
            results.append((name, verdict, tail))
            (EVIDENCE / f"{name.split()[0]}.txt").write_text(
                f"{name}\nverdict={verdict} exit={rc}\n{tail}\n", encoding="utf-8", newline="\n"
            )
        finally:
            path.write_bytes(pristine[path])

    restored = all(digest(p) == digest_bytes for p, digest_bytes in [(p, hashlib.sha256(pristine[p]).digest()) for p in []] ) # placeholder
    same = all(p.read_bytes() == pristine[p] for p in FILES)
    print(f"restored identical: {same}")

    rc, tail = pytest()
    print(f"post-restore pytest exit={rc}\n{tail}")

    lines = [f"{n}: {v}\n{t}\n" for n, v, t in results]
    summary = "\n".join(lines) + f"\nrestored identical: {same}\npost-restore exit: {rc}\n"
    (EVIDENCE / "summary.txt").write_text(summary, encoding="utf-8", newline="\n")
    print(summary)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())