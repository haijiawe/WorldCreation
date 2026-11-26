"""JOB-0038 reproduction script: the whole orchestration slice, end to end.

Run from ``D:\\WorldCreation\\services\\training`` (or any directory; the script sets
its own paths)::

    python D:\\WorldCreation\\jobs\\JOB-0038-training-orchestration\\demo_orchestration.py

It builds a small archive, exports a dataset, then drives the new CLI subcommands
and prints every exit code plus the SHA-256 of every artefact, twice where the
point is determinism. **It starts no training process and uses no GPU**: the
artefact it writes is a *draft* for some other host to run.

Everything it writes lands in a fresh temp directory that it prints and leaves
behind; nothing outside that directory and the job directory is touched.
"""

from __future__ import annotations

import hashlib
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

JOB_DIR = Path(__file__).resolve().parent
REPO = JOB_DIR.parent.parent
PROJECT_DIR = REPO / "services" / "training"

INTENT_FORAGE = 1


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    return sha256_bytes(path.read_bytes())


def world_id(index: int) -> str:
    return hashlib.sha256(f"world-{index}".encode("utf-8")).hexdigest()[:32]


def payload_hex(counter: int = 1, intent_code: int = INTENT_FORAGE, *, kind: int = 4, schema: int = 1) -> str:
    """Encode the frozen 18-byte being_action payload (proposal.rs)."""
    raw = (kind << 120) | counter
    data = bytes([schema]) + raw.to_bytes(16, "big") + bytes([intent_code])
    return data.hex()


def build_archive(root: Path, worlds: int = 3, per_world: int = 40) -> Path:
    archive = root / "archive"
    for index in range(worlds):
        identifier = world_id(index)
        world_dir = archive / "worlds" / identifier
        world_dir.mkdir(parents=True, exist_ok=True)
        with (world_dir / "proposals.jsonl").open("w", encoding="utf-8", newline="\n") as handle:
            for tick in range(per_world):
                record = {
                    "proposal_id": f"{identifier[:8]}-{tick}-0",
                    "world_id": identifier,
                    "kind": "being_action",
                    "base_tick": tick,
                    "sequence": 0,
                    "accepted": True,
                    "content_hash": hashlib.sha256(identifier.encode("utf-8")).hexdigest(),
                    "payload_hex": payload_hex(counter=1 + tick),
                }
                handle.write(json.dumps(record, sort_keys=True) + "\n")
    return archive


def run(*argv: str) -> tuple[int, str, str]:
    completed = subprocess.run(
        [sys.executable, "-m", "worldcreation_training", *argv],
        cwd=str(PROJECT_DIR),
        capture_output=True,
        text=True,
    )
    return completed.returncode, completed.stdout, completed.stderr


def report(label: str, argv: tuple[str, ...]) -> tuple[int, str, str]:
    code, out, err = run(*argv)
    print(f"\n$ worldcreation-training {' '.join(argv)}")
    print(f"  exit {code}")
    for line in (out + err).splitlines():
        print(f"  | {line}")
    return code, out, err


def main() -> int:
    if not (PROJECT_DIR / "worldcreation_training").is_dir():
        print(f"cannot find the package under {PROJECT_DIR}", file=sys.stderr)
        return 2
    root = Path(tempfile.mkdtemp(prefix="wc-training-demo-"))
    print(f"temp workspace: {root}")

    archive = build_archive(root)
    dataset = root / "dataset"
    code, out, err = run("export", "--archive", str(archive), "--out", str(dataset))
    print(f"\n$ worldcreation-training export --archive <archive> --out <dataset>")
    print(f"  exit {code}")
    for line in (out + err).splitlines():
        print(f"  | {line}")
    if code != 0:
        return 1

    base_model = "qwen2.5-7b-instruct"
    plan_a = root / "artefact-a"
    plan_b = root / "artefact-b"
    code_a, out_a, err_a = report(
        "plan-export A", ("plan-export", "--dataset", str(dataset), "--base-model", base_model, "--out", str(plan_a))
    )
    code_b, out_b, err_b = report(
        "plan-export B", ("plan-export", "--dataset", str(dataset), "--base-model", base_model, "--out", str(plan_b))
    )
    print("\n  artefact bytes:")
    identical = True
    for name in ("train_plan.json", "trainer_command.json", "peft_config.json"):
        digest_a = sha256_file(plan_a / name)
        digest_b = sha256_file(plan_b / name)
        same = (plan_a / name).read_bytes() == (plan_b / name).read_bytes()
        identical = identical and same
        print(f"    {name:<22} {digest_a}  same={same}")
    plan_hash = json.loads((plan_a / "train_plan.json").read_text(encoding="utf-8"))["plan_hash"]
    print(f"    plan_hash              {plan_hash}")
    print(f"    two independent runs byte-identical: {identical}")

    config_a = root / "config-a"
    config_b = root / "config-b"
    report("config A", ("config", "--dataset", str(dataset), "--base-model", base_model, "--out", str(config_a)))
    report("config B", ("config", "--dataset", str(dataset), "--base-model", base_model, "--out", str(config_b)))
    config_digest_a = sha256_file(config_a / "train_config.json")
    config_digest_b = sha256_file(config_b / "train_config.json")
    config_hash = json.loads((config_a / "train_config.json").read_text(encoding="utf-8"))["config_hash"]
    print(f"\n  train_config.json A    {config_digest_a}")
    print(f"  train_config.json B    {config_digest_b}")
    print(f"  same={config_digest_a == config_digest_b}")
    print(f"  config_hash            {config_hash}")

    adapter = root / "adapter"
    adapter.mkdir()
    (adapter / "adapter_config.json").write_text('{"peft_type": "LORA"}\n', encoding="utf-8")
    (adapter / "adapter_model.safetensors").write_bytes(b"not-a-real-adapter\n")
    audit_1 = root / "audit-1"
    audit_2 = root / "audit-2"
    audit_1.mkdir()
    audit_2.mkdir()
    report(
        "eval-audit 1 (writes the file)",
        ("eval-audit", "--dataset", str(dataset), "--adapter", str(adapter), "--out", str(audit_1)),
    )
    report(
        "eval-audit 2 (writes the file)",
        ("eval-audit", "--dataset", str(dataset), "--adapter", str(adapter), "--out", str(audit_2)),
    )
    audit_digest_1 = sha256_file(audit_1 / "eval_audit.json")
    audit_digest_2 = sha256_file(audit_2 / "eval_audit.json")
    print(f"\n  eval_audit.json 1 {audit_digest_1}")
    print(f"  eval_audit.json 2 {audit_digest_2}")
    print(f"  same={audit_digest_1 == audit_digest_2}")
    json_argv = ("eval-audit", "--dataset", str(dataset), "--adapter", str(adapter), "--json")
    json_code_1, json_out_1, json_err_1 = run(*json_argv)
    json_code_2, json_out_2, json_err_2 = run(*json_argv)
    json_same = (json_out_1, json_err_1, json_code_1) == (json_out_2, json_err_2, json_code_2)
    print(f"  --json stdout sha256  {sha256_bytes(json_out_1.encode('utf-8'))}")
    print(f"  --json stdout sha256  {sha256_bytes(json_out_2.encode('utf-8'))}")
    print(f"  --json byte-identical twice: {json_same} (exit {json_code_1}, {json_code_2})")
    missing_adapter_code, missing_out, missing_err = run(
        "eval-audit", "--dataset", str(dataset), "--adapter", str(root / "no-such-adapter"), "--json"
    )
    print(f"\n$ eval-audit --adapter <a directory that does not exist>")
    print(f"  exit {missing_adapter_code} (3 = environment, never a zero score)")
    for line in (missing_out + missing_err).splitlines():
        print(f"  | {line}")

    progress_argv = ("progress", "--total-steps", "30", "--step", "12", "--seconds-per-step", "0.9", "--json")
    report("progress 1", progress_argv)
    report("progress 2", progress_argv)
    code_cancel, cancel_out, cancel_err = report(
        "progress after cancel advance",
        ("progress", "--total-steps", "30", "--step", "12", "--cancel", "user pressed stop", "--after-cancel", "advance", "--json"),
    )

    run_dir = root / "run"
    plan_path = plan_a / "train_plan.json"
    report("run-state inspect (empty)", ("run-state", "--out", str(run_dir), "--action", "inspect", "--plan", str(plan_path), "--json"))
    report("run-state begin", ("run-state", "--out", str(run_dir), "--action", "begin", "--plan", str(plan_path), "--json"))
    report("run-state step 12", ("run-state", "--out", str(run_dir), "--action", "step", "--plan", str(plan_path), "--step", "12", "--json"))
    report("run-state checkpoint", ("run-state", "--out", str(run_dir), "--action", "checkpoint", "--plan", str(plan_path), "--step", "12", "--json"))
    code_crash, crash_out, crash_err = report(
        "run-state begin again (the crashed run)", ("run-state", "--out", str(run_dir), "--action", "begin", "--plan", str(plan_path), "--json")
    )
    recovery_code, recovery_out, recovery_err = report(
        "run-state begin --on-interrupt resume",
        ("run-state", "--out", str(run_dir), "--action", "begin", "--plan", str(plan_path), "--on-interrupt", "resume", "--json"),
    )
    report("run-state inspect after resume", ("run-state", "--out", str(run_dir), "--action", "inspect", "--plan", str(plan_path), "--json"))

    print("\n=== summary ===")
    summary = {
        "export_exit": code,
        "plan_export_exit": [code_a, code_b],
        "plan_artifacts_byte_identical": identical,
        "plan_hash": plan_hash,
        "config_hash": config_hash,
        "config_byte_identical": config_digest_a == config_digest_b,
        "eval_audit_byte_identical": audit_digest_1 == audit_digest_2,
        "eval_audit_missing_adapter_exit": missing_adapter_code,
        "progress_after_cancel_exit": code_cancel,
        "crashed_run_begin_exit": code_crash,
        "resume_exit": recovery_code,
        "temp_workspace": str(root),
    }
    for key, value in summary.items():
        print(f"  {key}: {value}")

    checks = {
        "export": code == 0,
        "plan-export both runs": (code_a, code_b) == (0, 0),
        "plan artefacts deterministic": identical,
        "config deterministic": config_digest_a == config_digest_b,
        "eval audit deterministic": audit_digest_1 == audit_digest_2,
        "missing adapter is exit 3": missing_adapter_code == 3,
        "advance after cancel is refused (exit 1)": code_cancel == 1,
        "crashed run is refused (exit 1)": code_crash == 1,
        "resume is allowed (exit 0)": recovery_code == 0,
    }
    print("\n=== checks ===")
    failures = 0
    for label, ok in checks.items():
        print(f"  [{'OK' if ok else 'FAIL'}] {label}")
        failures += 0 if ok else 1
    print(f"\nfailures: {failures}")
    if failures == 0:
        shutil.rmtree(root, ignore_errors=True)
        print("temp workspace removed")
    else:
        print(f"temp workspace kept for inspection: {root}")

    print("\n=== help exit codes ===")
    help_failures = 0
    for command in ("eval-audit", "plan-export", "plan-verify", "progress", "run-state"):
        code_help, out_help, err_help = run(command, "--help")
        print(f"  {command:<12} --help exit {code_help}  ({len((out_help + err_help).splitlines())} lines)")
        help_failures += 0 if code_help == 0 else 1

    return 0 if failures == 0 and help_failures == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
