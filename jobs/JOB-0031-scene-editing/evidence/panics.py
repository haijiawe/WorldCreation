"""Print the raw panic blocks (location line + the message lines that follow) from one evidence log."""

import io
import sys

path = sys.argv[1]
window = int(sys.argv[2]) if len(sys.argv) > 2 else 4
sys.stdout.reconfigure(encoding="utf-8")
lines = io.open(path, encoding="utf-8").read().splitlines()
seen = set()
for index, line in enumerate(lines):
    if "panicked at" in line:
        start = max(0, index - 1)
        key = start
        if key in seen:
            continue
        seen.add(key)
        print("\n".join(lines[start : start + window]))
        print("-" * 70)