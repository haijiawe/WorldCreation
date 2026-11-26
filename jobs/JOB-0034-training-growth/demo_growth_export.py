"""Reproduce JOB-0034's end-to-end evidence: build a leaky growth journal, export
it through the real CLI entry points, then verify it and deliberately tamper.

Run from ``D:\\WorldCreation``:

    python jobs/JOB-0034-training-growth/demo_growth_export.py

Everything is written under ``jobs/JOB-0034-training-growth/_demo/`` (inside the
repository) and is safe to delete. This script is *evidence tooling*, not part of
``services/training``; it imports the package the way a user would, through the
installed module path.
"""

from __future__ import annotations

import hashlib
import json
import shutil
import subprocess
import sys
from pathlib import Path

JOB_DIR = Path(__file__).resolve().parent
REPO = JOB_DIR.parent.parent
TRAINING = REPO / "services" / "training"
DEMO = JOB_DIR / "_demo"

BEING_NAME = "沈墨白"
PLACE_NAME = "青石镇"
WORLD_NAME = "苍梧界"
EMAIL = "shen.mobai@example.com"
URL = "https://example.com/beings/shenmobai"
PATH = r"D:\NPC\notes\secret.txt"
SECRET = "sk-live-ABCDEFGH12345678"
HEX_ID = "0123456789abcdef0123456789abcdef"


def world_id(index: int) -> str:
    return hashlib.sha256(f"demo-world-{index}".encode("utf-8")).hexdigest()[:32]


def being_id(counter: int) -> str:
    return f"{((4 << 120) | counter):032x}"


def conversation(world: str, *, event_id: str, tick: int) -> dict:
    return {
        "event_id": event_id,
        "world_id": world,
        "kind": "being_growth",
        "tick": tick,
        "sequence": 0,
        "being_id": being_id(1),
        "event": "conversation",
        "payload": {
            "system": f"你是{BEING_NAME}，性格沉静。你住在{PLACE_NAME}。",
            "user": f"{BEING_NAME}，你还记得{PLACE_NAME}的北门吗？写信到 {EMAIL}",
            "assistant": f"记得。{PLACE_NAME}的北门三年前塌过。见 {URL} 或 {PATH}，令牌 {SECRET}。",
            "quality": 0.62,
            "subject_name": BEING_NAME,
        },
    }


def build_archive(root: Path) -> Path:
    worlds = [world_id(0), world_id(1)]
    names = {
        "schema_version": 1,
        "worlds": {
            world: {
                "being_names": [BEING_NAME],
                "place_names": [PLACE_NAME],
                "world_name": WORLD_NAME,
            }
            for world in worlds
        },
    }
    for index, world in enumerate(worlds):
        directory = root / "worlds" / world
        directory.mkdir(parents=True, exist_ok=True)
        records = [
            conversation(world, event_id=f"conv-{index}", tick=100),
            {
                "event_id": f"refl-{index}",
                "world_id": world,
                "kind": "being_growth",
                "tick": 200,
                "sequence": 1,
                "being_id": being_id(index + 1),
                "event": "reflection",
                "payload": {
                    "summary": f"{BEING_NAME}觉得自己在{PLACE_NAME}的这些年，不再害怕{HEX_ID}。",
                    "trigger": f"{BEING_NAME}独自站在{PLACE_NAME}的城墙上",
                    "level": 3,
                    "experience": 1200,
                },
            },
        ]
        body = "".join(
            json.dumps(record, ensure_ascii=True, separators=(",", ":")) + "\n"
            for record in records
        )
        (directory / "growth.jsonl").write_text(body, encoding="utf-8")
    (root / "names.json").write_text(
        json.dumps(names, ensure_ascii=True, indent=2) + "\n", encoding="utf-8"
    )
    return root


def run(argv: list[str]) -> int:
    completed = subprocess.run(
        [sys.executable, "-m", "worldcreation_training", *argv],
        cwd=str(TRAINING),
        capture_output=True,
        text=True,
    )
    print(f"$ python -m worldcreation_training {' '.join(argv)}")
    print(completed.stdout, end="")
    if completed.stderr:
        print(completed.stderr, end="")
    print(f"[exit code: {completed.returncode}]")
    return completed.returncode


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main() -> int:
    if DEMO.exists():
        shutil.rmtree(DEMO)
    archive = build_archive(DEMO / "archive")
    dataset = DEMO / "dataset"

    print("== 1. export ==")
    code = run(["growth-export", "--archive", str(archive), "--out", str(dataset)])
    if code != 0:
        return code

    print("\n== 2. verify the pristine export ==")
    code = run(["growth-verify", "--archive", str(archive), "--dataset", str(dataset)])
    if code != 0:
        return code

    print("\n== 3. the exported artifact carries no identifier ==")
    blob = (dataset / "growth_samples.jsonl").read_text(encoding="utf-8")
    for label, needle in (
        ("being name", BEING_NAME),
        ("place name", PLACE_NAME),
        ("world name", WORLD_NAME),
        ("e-mail", EMAIL),
        ("url", URL),
        ("path", PATH),
        ("secret", SECRET),
        ("hex id", HEX_ID),
    ):
        print(f"{label:12s} present={needle in blob}")
    first = json.loads(blob.splitlines()[0])
    print("provenance keys:", " ".join(first["provenance"]))
    print("sample_hash:", first["provenance"]["sample_hash"])
    print("input_hash :", first["provenance"]["input_hash"])

    print("\n== 4. determinism: re-export into a second directory ==")
    second = DEMO / "dataset-again"
    run(["growth-export", "--archive", str(archive), "--out", str(second)])
    for name in ("growth_samples.jsonl", "growth_manifest.json"):
        left, right = digest(dataset / name), digest(second / name)
        print(f"{name:24s} {left} == {right} -> {left == right}")

    print("\n== 5. tamper with one message and re-verify ==")
    lines = [json.loads(line) for line in blob.splitlines() if line.strip()]
    lines[0]["messages"][-1]["content"] = "edited after export"
    (dataset / "growth_samples.jsonl").write_bytes(
        "".join(
            json.dumps(line, ensure_ascii=True, separators=(",", ":")) + "\n"
            for line in lines
        ).encode("utf-8")
    )
    code = run(["growth-verify", "--archive", str(archive), "--dataset", str(dataset)])
    print(f"tampered verify exit code: {code}")

    print("\n== 6. after the tamper the untouched export still verifies ==")
    code = run(["growth-verify", "--archive", str(archive), "--dataset", str(second)])
    print(f"untouched copy verify exit code: {code}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())