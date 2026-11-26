"""Apply each mutation to crates/agent-runtime/src/scene.rs, run the scene test target, capture the
raw failure text, then restore the file byte for byte.

Run from anywhere; every path is absolute. Nothing outside the module under test is touched, and
the original bytes are restored in a finally block even if cargo test explodes.
"""

import os
import pathlib
import subprocess

ROOT = pathlib.Path(r"D:\WorldCreation")
SRC = ROOT / "crates" / "agent-runtime" / "src" / "scene.rs"
EVID = ROOT / "jobs" / "JOB-0031-scene-editing" / "evidence"
TARGET = r"D:\WorldCreation\.tmp\target-scene"

MUTATIONS = [
    (
        "M1",
        "cycle-detection-removed",
        "删除循环跳转检测（check_acyclic 直接返回 Ok）",
        "fn check_acyclic(script: &SceneScript) -> Result<(), SceneError> {",
        "fn check_acyclic(script: &SceneScript) -> Result<(), SceneError> {\n    return Ok(());",
    ),
    (
        "M2",
        "jump-target-unchecked",
        "跳转目标不校验（require_target 恒返回 Ok）",
        "    if script.scene(target).is_some() {\n        return Ok(());\n    }",
        "    if true {\n        return Ok(());\n    }",
    ),
    (
        "M3",
        "determinism-broken",
        "破坏确定性（把进程级 AtomicU64 计数叠进 scene tick）",
        "    state.tick.checked_add(delta).ok_or_else(|| {",
        "    static NONCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);\n"
        "    let delta = delta.saturating_add(NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed));\n"
        "    state.tick.checked_add(delta).ok_or_else(|| {",
    ),
    (
        "M4",
        "denial-not-audited",
        "拒绝路径不审计（只在 granted 时 push 审计事件）",
        "            self.audit\n"
        "                .push(tick, session, name, outcome.capability(), outcome.verdict());",
        "            if outcome.verdict().is_granted() {\n"
        "                self.audit\n"
        "                    .push(tick, session, name, outcome.capability(), outcome.verdict());\n"
        "            }",
    ),
    (
        "M5",
        "control-char-flattened",
        "控制符与注入标记不再区分（check_text 一律报 ForbiddenMarkup）",
        "        let code = match finding {\n"
        "            ImportFinding::ControlCharacter | ImportFinding::BidiControl => {\n"
        "                SceneErrorCode::ControlCharacter\n"
        "            }\n"
        "            _ => SceneErrorCode::ForbiddenMarkup,\n"
        "        };",
        "        let code = SceneErrorCode::ForbiddenMarkup;",
    ),
]


def main() -> int:
    EVID.mkdir(parents=True, exist_ok=True)
    original = SRC.read_bytes()
    env = dict(os.environ, CARGO_TARGET_DIR=TARGET)
    failures = 0
    try:
        for mid, slug, title, old, new in MUTATIONS:
            old_bytes = old.encode()
            count = original.count(old_bytes)
            if count != 1:
                print(f"{mid}: ANCHOR NOT UNIQUE (count={count}) -- skipped")
                failures += 1
                continue
            SRC.write_bytes(original.replace(old_bytes, new.encode()))
            proc = subprocess.run(
                ["cargo", "test", "-p", "agent-runtime", "--test", "scene"],
                cwd=str(ROOT),
                env=env,
                capture_output=True,
                text=True,
                errors="replace",
            )
            text = (proc.stdout or "") + (proc.stderr or "")
            out = EVID / f"{mid}-{slug}.txt"
            out.write_text(text, encoding="utf-8", newline="\n")
            SRC.write_bytes(original)
            print(f"\n===== {mid} {title} ===== exit={proc.returncode} log={out.name}")
            for line in text.splitlines():
                stripped = line.strip()
                if (
                    stripped.startswith("---- ")
                    or "panicked at" in stripped
                    or stripped.startswith("left:")
                    or stripped.startswith("right:")
                    or stripped.startswith("assertion")
                    or stripped.startswith("test result:")
                    or stripped.startswith("error[")
                    or stripped.startswith("error:")
                ):
                    print("  " + stripped)
    finally:
        SRC.write_bytes(original)
    return failures


if __name__ == "__main__":
    raise SystemExit(main())