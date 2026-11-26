"""Capture the gate evidence for JOB-0038 into ``_gates/``.

Every command is run with an explicit exit code recorded next to its raw output,
so ``verification.md`` can quote the raw text instead of a paraphrase. Run from
anywhere::

    python D:\\WorldCreation\\jobs\\JOB-0038-training-orchestration\\capture_gates.py
"""

from __future__ import annotations

import hashlib
import json
import subprocess
import sys
from pathlib import Path

JOB_DIR = Path(__file__).resolve().parent
REPO = JOB_DIR.parent.parent
PROJECT_DIR = REPO / "services" / "training"
GATES = JOB_DIR / "_gates"


def run(argv: list[str], *, cwd: Path = PROJECT_DIR) -> tuple[int, str]:
    completed = subprocess.run(argv, cwd=str(cwd), capture_output=True, text=True)
    return completed.returncode, completed.stdout + completed.stderr


def record(name: str, argv: list[str], *, cwd: Path = PROJECT_DIR) -> int:
    code, output = run(argv, cwd=cwd)
    text = f"$ {' '.join(argv)}\n[exit code: {code}]\n{output}"
    (GATES / f"{name}.txt").write_text(text, encoding="utf-8")
    print(f"{name:<28} exit {code}")
    return code


def main() -> int:
    GATES.mkdir(parents=True, exist_ok=True)
    failures = 0

    cli = [sys.executable, "-m", "worldcreation_training"]
    failures += record("pytest_full", [sys.executable, "-m", "pytest", "-q", "--no-header"])
    failures += record(
        "pytest_new",
        [sys.executable, "-m", "pytest", "-q", "--no-header",
         "tests/test_artifact.py", "tests/test_progress.py", "tests/test_runstate.py",
         "tests/test_evalaudit.py", "tests/test_no_spawn.py"],
    )
    failures += record("help_root", cli + ["--help"])
    for command in ("eval-audit", "plan-export", "plan-verify", "progress", "run-state"):
        failures += record(f"help_{command.replace('-', '_')}", cli + [command, "--help"])

    # --- a dataset built from an archive that this script writes itself ----------
    work = GATES / "_work"
    if work.exists():
        import shutil

        shutil.rmtree(work)
    (work / "worlds").mkdir(parents=True)
    import hashlib as _hashlib

    for index in range(3):
        world_id = _hashlib.sha256(f"world-{index}".encode()).hexdigest()[:32]
        world_dir = work / "worlds" / world_id
        world_dir.mkdir(parents=True)
        lines = []
        for tick in range(40):
            raw = (4 << 120) | (1 + tick)
            payload = (bytes([1]) + raw.to_bytes(16, "big") + bytes([1])).hex()
            lines.append(
                json.dumps(
                    {
                        "proposal_id": f"{world_id[:8]}-{tick}-0",
                        "world_id": world_id,
                        "kind": "being_action",
                        "base_tick": tick,
                        "sequence": 0,
                        "accepted": True,
                        "content_hash": _hashlib.sha256(world_id.encode()).hexdigest(),
                        "payload_hex": payload,
                    },
                    sort_keys=True,
                )
            )
        (world_dir / "proposals.jsonl").write_text(
            "\n".join(lines) + "\n", encoding="utf-8", newline="\n"
        )

    dataset = work / "dataset"
    failures += record("export", cli + ["export", "--archive", str(work), "--out", str(dataset)])

    # --- determinism: two independent plan-export runs -------------------------
    base_model = "qwen2.5-7b-instruct"
    for label in ("a", "b"):
        failures += record(
            f"plan_export_{label}",
            cli + ["plan-export", "--dataset", str(dataset), "--base-model", base_model,
                   "--out", str(work / f"plan-{label}"), "--json"],
        )
    for label in ("a", "b"):
        failures += record(
            f"config_{label}",
            cli + ["config", "--dataset", str(dataset), "--base-model", base_model,
                   "--out", str(work / f"config-{label}")],
        )

    digests: dict[str, list[str]] = {}
    for name in ("train_plan.json", "trainer_command.json", "peft_config.json"):
        digests[name] = [
            hashlib.sha256((work / f"plan-{label}" / name).read_bytes()).hexdigest()
            for label in ("a", "b")
        ]
    digests["train_config.json"] = [
        hashlib.sha256((work / f"config-{label}" / "train_config.json").read_bytes()).hexdigest()
        for label in ("a", "b")
    ]
    plan_hash = json.loads((work / "plan-a" / "train_plan.json").read_text(encoding="utf-8"))["plan_hash"]
    config_hash = json.loads((work / "config-a" / "train_config.json").read_text(encoding="utf-8"))["config_hash"]

    adapter = work / "adapter"
    adapter.mkdir()
    (adapter / "adapter_config.json").write_text('{"peft_type": "LORA"}\n', encoding="utf-8")
    (adapter / "adapter_model.safetensors").write_bytes(b"not-a-real-adapter\n")

    failures += record("eval_audit", cli + ["eval-audit", "--dataset", str(dataset), "--adapter", str(adapter), "--json"])
    failures += record("eval_audit_missing_adapter", cli + ["eval-audit", "--dataset", str(dataset),
                                                            "--adapter", str(work / "no-adapter"), "--json"])
    failures += record("eval_placeholder", cli + ["eval", "--dataset", str(dataset), "--adapter", str(adapter)])
    failures += record("progress_running", cli + ["progress", "--total-steps", "30", "--step", "12",
                                                  "--seconds-per-step", "0.9", "--json"])
    failures += record("progress_cancel_refuses_advance",
                       cli + ["progress", "--total-steps", "30", "--step", "12", "--cancel", "user pressed stop",
                              "--after-cancel", "advance", "--json"])
    failures += record("progress_help_after_cancel_acknowledge",
                       cli + ["progress", "--total-steps", "30", "--cancel", "stop", "--after-cancel", "acknowledge", "--json"])

    run_dir = work / "run"
    plan_path = work / "plan-a" / "train_plan.json"
    failures += record("run_state_inspect_absent", cli + ["run-state", "--out", str(run_dir), "--action", "inspect",
                                                         "--plan", str(plan_path), "--json"])
    failures += record("run_state_begin", cli + ["run-state", "--out", str(run_dir), "--action", "begin",
                                                 "--plan", str(plan_path), "--json"])
    failures += record("run_state_step", cli + ["run-state", "--out", str(run_dir), "--action", "step",
                                                "--plan", str(plan_path), "--step", "12", "--json"])
    failures += record("run_state_checkpoint", cli + ["run-state", "--out", str(run_dir), "--action", "checkpoint",
                                                      "--plan", str(plan_path), "--step", "12", "--json"])
    failures += record("run_state_begin_after_crash", cli + ["run-state", "--out", str(run_dir), "--action", "begin",
                                                             "--plan", str(plan_path), "--json"])
    failures += record("run_state_resume", cli + ["run-state", "--out", str(run_dir), "--action", "begin",
                                                  "--plan", str(plan_path), "--on-interrupt", "resume", "--json"])
    failures += record("run_state_plan_verify", cli + ["plan-verify", "--plan", str(work / "plan-a"), "--json"])

    summary = {
        "digests": digests,
        "identical": {name: value[0] == value[1] for name, value in digests.items()},
        "plan_hash": plan_hash,
        "config_hash": config_hash,
        "expectations": {
            "exit 1 expected from": [
                "progress_cancel_refuses_advance",
                "run_state_begin_after_crash",
            ],
            "exit 3 expected from": ["eval_audit_missing_adapter"],
        },
    }
    (GATES / "digests.json").write_text(json.dumps(summary, indent=2, ensure_ascii=True) + "\n", encoding="utf-8")
    print(json.dumps(summary, indent=2, ensure_ascii=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
