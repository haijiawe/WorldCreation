"""Mutation round for JOB-0063: crates/app-api/src/growth.rs.

Each round: restore pristine -> apply one mutation -> run the crate's growth tests -> restore and
verify bytes. A wall-clock timeout guards the loop, because a mutation that hangs (or a driver
killed mid-run) previously left the source in the mutated state.
"""

import hashlib
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(r"D:\WorldCreation")
FILE = ROOT / "crates" / "app-api" / "src" / "growth.rs"
EVIDENCE = ROOT / ".tmp" / "growth-0063-evidence"
PRistine = FILE.read_bytes()
PRistine_sha = hashlib.sha256(PRistine).hexdigest()[:16]
TIMEOUT = 900

MUTATIONS = [
    (
        "M1-drop-being-filter",
        """        let Some(being_name) = being_name_of(state, row) else {
            skipped.subject_is_not_a_being += 1;
            continue;
        };""",
        """        let being_name = being_name_of(state, row).unwrap_or("unknown");""",
    ),
    (
        "M2-reverse-the-journal-order",
        "    for row in &rows {",
        "    let mut rows = rows.clone();\n    rows.reverse();\n    for row in &rows {",
    ),
    (
        "M3-drop-the-verbatim-prose",
        "            assistant: &row.text,",
        "            assistant: row.kind.as_str(),",
    ),
    (
        "M4-truncate-the-being-id",
        '        being_id: format!("{:032x}", being.raw()),',
        '        being_id: format!("{:016x}", being.raw()),',
    ),
    (
        "M5-claim-the-best-quality",
        "            quality: QUALITY_UNASSESSED,",
        "            quality: 1.0,",
    ),
]

EVIDENCE.mkdir(parents=True, exist_ok=True)


def run(cmd):
    try:
        out = subprocess.run(
            cmd,
            cwd=ROOT,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=TIMEOUT,
            shell=True,
        )
        return out.returncode, (out.stdout or "") + (out.stderr or "")
    except subprocess.TimeoutExpired as expired:
        captured = (expired.stdout or "") + (expired.stderr or "")
        if isinstance(captured, bytes):
            captured = captured.decode("utf-8", "replace")
        return 124, captured + "\n<driver: timed out>\n"


def failures(text):
    return sorted(set(re.findall(r"^failures:\n((?:    \S+\n)+)", text, re.MULTILINE)))


def test_command():
    # Two invocations on purpose: `--lib ... --test growth` makes cargo run only one of them, and a
    # mutation that only the other target catches would be recorded as SURVIVED.
    return (
        'set "CARGO_TARGET_DIR=D:\\WorldCreation\\.tmp\\target-main" && '
        "(cargo test -p app-api --lib growth:: -- --test-threads=1"
        " && cargo test -p app-api --test growth -- --test-threads=1)"
    )


def summarise(text):
    names = []
    for block in re.findall(r"^---- (\S+) stdout ----", text, re.MULTILINE):
        names.append(block)
    if not names:
        for block in re.findall(r"^failures:\n((?:    \S+\n)+)", text, re.MULTILINE):
            names.extend(line.strip() for line in block.strip().splitlines())
    return names


def main():
    print(f"pristine growth.rs sha256[:16] = {PRistine_sha}")
    (EVIDENCE / "pristine.txt").write_text(
        f"sha256 = {hashlib.sha256(PRistine).hexdigest()}\nbytes = {len(PRistine)}\n",
        encoding="utf-8",
        newline="\n",
    )

    code, output = run(test_command())
    (EVIDENCE / "baseline.txt").write_text(output, encoding="utf-8", newline="\n")
    if code != 0:
        print(f"REFUSING: the pristine tree is red (exit {code}); see baseline.txt")
        return 1
    print("baseline: green")

    results = []
    for name, old, new in MUTATIONS:
        if PRistine.decode("utf-8").count(old) != 1:
            print(f"REFUSING {name}: anchor count {PRistine.decode('utf-8').count(old)}")
            return 1
        mutated = PRistine.decode("utf-8").replace(old, new).encode("utf-8")
        try:
            FILE.write_bytes(mutated)
            code, output = run(test_command())
            (EVIDENCE / f"{name}.txt").write_text(output, encoding="utf-8", newline="\n")
            compiled = "error[E" not in output and "could not compile" not in output
            if code == 124:
                verdict = "TIMEOUT"
            elif not compiled:
                verdict = "BUILD ERROR"
            elif code == 0:
                verdict = "SURVIVED"
            else:
                verdict = "KILLED"
            killers = summarise(output)
            results.append((name, verdict, killers))
            print(f"{name}: {verdict} ({code})" + (f" <- {', '.join(killers[:3])}" if killers else ""))
        finally:
            FILE.write_bytes(PRistine)
            restored = FILE.read_bytes()
            same = hashlib.sha256(restored).hexdigest() == hashlib.sha256(PRistine).hexdigest()
            print(f"  restore identical: {same}")

    code, output = run(test_command())
    (EVIDENCE / "post-restore.txt").write_text(output, encoding="utf-8", newline="\n")
    killed = sum(1 for _, verdict, _ in results if verdict == "KILLED")
    lines = [f"pristine = {PRistine_sha}", f"killed = {killed}/{len(results)}", ""]
    for name, verdict, killers in results:
        lines.append(f"{name}: {verdict}")
        for killer in killers:
            lines.append(f"    captured by {killer}")
    lines.append(f"\npost-restore exit = {code}")
    (EVIDENCE / "summary.txt").write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    print("\n".join(lines))
    return 0 if killed == len(results) and code == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
