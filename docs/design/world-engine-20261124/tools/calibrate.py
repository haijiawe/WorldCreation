import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from worldsim.calibration import report_markdown, summarize  # noqa: E402
from worldsim.watershed import DESIGN_RUNOFF_COEFF  # noqa: E402

OUT = ROOT / "out"


def main() -> None:
    OUT.mkdir(exist_ok=True)
    result = summarize(DESIGN_RUNOFF_COEFF)
    (OUT / "calibration.json").write_text(
        json.dumps(result.as_dict(), ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    (OUT / "校准报告.md").write_text(report_markdown(result), encoding="utf-8")
    print(f"calibration: median={result.median_coeff} delta={result.delta:+.3f} years={result.n_years}")


if __name__ == "__main__":
    main()
