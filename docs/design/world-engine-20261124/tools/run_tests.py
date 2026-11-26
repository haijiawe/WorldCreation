import io
import json
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "out"


def main() -> int:
    OUT.mkdir(exist_ok=True)
    sys.path.insert(0, str(ROOT))
    suite = unittest.defaultTestLoader.discover(str(ROOT / "tests"), pattern="test*.py", top_level_dir=str(ROOT))
    stream = io.StringIO()
    result = unittest.TextTestRunner(stream=stream, verbosity=2).run(suite)
    count = result.testsRun
    failures = len(result.failures) + len(result.errors)
    skipped = len(result.skipped)
    status = "pass" if result.wasSuccessful() else "fail"
    payload = {
        "count": count,
        "status": status,
        "failures": failures,
        "skipped": skipped,
        "command": "python3 tools/run_tests.py",
    }
    (OUT / "test_status.json").write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(stream.getvalue())
    print(f"tests: {count} status={status} failures={failures} skipped={skipped}")
    return 0 if result.wasSuccessful() else 1


if __name__ == "__main__":
    raise SystemExit(main())
