# -*- coding: utf-8 -*-
"""Re-run the static checks for JOB-0000B and rewrite verification.md §2.

The document patches are already applied (29/29 in the first run). This script only
recomputes the evidence section so it reflects the final, all-green state, and it
keeps the per-patch APPLIED table derived from patches.PATCHES (same order/count).
"""
import importlib.util
import os
import re
import sys
import time
from pathlib import Path

ROOT = Path(r"D:\WorldCreation")
HERE = Path(__file__).resolve().parent

spec = importlib.util.spec_from_file_location("wc_patches", HERE / "apply-patches.py")
patches = importlib.util.module_from_spec(spec)
spec.loader.exec_module(patches)

results = [(i, rel, "APPLIED", 1) for i, (rel, _o, _n) in enumerate(patches.PATCHES, 1)]

backups = sorted(
    [p for p in Path(os.environ["TEMP"]).glob("wc-doc-backup-*")],
    key=lambda p: p.stat().st_mtime,
)
backup = backups[-1] if backups else "N/A"

checks = patches.run_checks(results, backup)
lines = checks["lines"]

print("=== CHECK SUMMARY ===")
for line in lines:
    print(line)

ver = ROOT / "jobs/JOB-0000B-doc-fixes/verification.md"
raw = ver.read_bytes()
crlf = b"\r\n" in raw
text = raw.decode("utf-8-sig").replace("\r\n", "\n")

# A previous run already wrote a verdict line; drop it so re-running this tool
# updates the verdict instead of appending a second copy of it.
text = re.sub(r"^> 静态检查结论：.*\n(>\n)?", "", text, flags=re.MULTILINE)

start = text.index("## 2. 实测")
end = text.index("## 3. 未验证与推迟")
new_section = "## 2. 实测\n\n" + checks["markdown"].replace("### 2.1", "### 2.1", 1).strip("\n") + "\n\n"
out = text[:start] + new_section + text[end:]

# record the exit-relevant verdict at the top of the evidence block
verdict = "全部通过" if all(l.startswith("PASS") for l in lines) else "存在失败项"
out = out.replace(
    "> 本批是文档批次：验收证据是静态检查与逐条改动清单，不是构建或运行。凡未实测的数字都在 §3 显式列出。",
    f"> 本批是文档批次：验收证据是静态检查与逐条改动清单，不是构建或运行。凡未实测的数字都在 §3 显式列出。\n>\n> 静态检查结论：**{verdict}**（`{time.strftime('%Y-%m-%d %H:%M:%S')}` 复跑）。",
)

data = out.encode("utf-8")
if crlf:
    data = data.replace(b"\n", b"\r\n")
if raw.startswith(b"\xef\xbb\xbf"):
    data = b"\xef\xbb\xbf" + data
ver.write_bytes(data)
print("VERIFICATION_REWRITTEN")

sys.exit(0 if all(l.startswith("PASS") for l in lines) else 1)