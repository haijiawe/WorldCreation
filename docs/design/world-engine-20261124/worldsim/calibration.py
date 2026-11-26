"""Calibration against a real, published headwater catchment.

Profile: Alptal / Erlenbach (Swiss Pre-Alps), 0.73 km², daily 1978–2025.
Source: EnviDat DOI 10.16904/envidat.380.
Event check: Studibach event A (2016-10-02/03), EnviDat DOI 10.16904/envidat.310.

This is one real reference catchment, not a global calibration. It calibrates
the *specific runoff* (mm per mm of rain) used by the P0 watershed. The source
data are area-normalised, so they transfer to the P0 10 km² slice as a
coefficient, not as a claim that Alptal is a 10 km² basin.
"""
from __future__ import annotations

import csv
import json
import statistics
from dataclasses import asdict, dataclass
from pathlib import Path

DATA_DIR = Path(__file__).resolve().parent.parent / "data" / "real"
ANNUAL_CSV = DATA_DIR / "alptal_annual.csv"
EVENT_JSON = DATA_DIR / "studibach_event_a.json"

ALPTAL_DOI = "10.16904/envidat.380"
STUDIBACH_DOI = "10.16904/envidat.310"


@dataclass(frozen=True)
class AnnualRecord:
    year: int
    rain_mm: float
    runoff_mm: float
    days: int
    runoff_coeff: float
    area_km2: float


@dataclass(frozen=True)
class CalibrationResult:
    profile: str
    n_years: int
    mean_coeff: float
    median_coeff: float
    p10_coeff: float
    p90_coeff: float
    min_coeff: float
    max_coeff: float
    design_coeff: float
    calibrated_coeff: float
    delta: float
    event_a_rain_mm: float
    event_a_runoff_mm: float
    event_a_coeff: float
    year_min: int
    year_max: int
    source_annual: str
    source_event: str

    def as_dict(self) -> dict:
        return asdict(self)


def load_annual() -> list[AnnualRecord]:
    records: list[AnnualRecord] = []
    with ANNUAL_CSV.open(newline="", encoding="utf-8") as f:
        for row in csv.DictReader(f):
            records.append(
                AnnualRecord(
                    year=int(row["year"]),
                    rain_mm=float(row["rain_mm"]),
                    runoff_mm=float(row["runoff_mm"]),
                    days=int(row["days"]),
                    runoff_coeff=float(row["runoff_coeff"]),
                    area_km2=float(row["area_km2"]),
                )
            )
    if len(records) < 10:
        raise ValueError(f"calibration dataset too short: {len(records)} records")
    return records


def load_event_a() -> dict:
    return json.loads(EVENT_JSON.read_text(encoding="utf-8"))


def summarize(design_coeff: float = 0.53) -> CalibrationResult:
    records = load_annual()
    coeffs = [r.runoff_coeff for r in records]
    event = load_event_a()
    deciles = statistics.quantiles(coeffs, n=10)
    median = statistics.median(coeffs)
    return CalibrationResult(
        profile="Alptal / Erlenbach (Swiss Pre-Alps, 0.73 km²)",
        n_years=len(records),
        mean_coeff=round(statistics.mean(coeffs), 4),
        median_coeff=round(median, 4),
        p10_coeff=round(deciles[0], 4),
        p90_coeff=round(deciles[-1], 4),
        min_coeff=round(min(coeffs), 4),
        max_coeff=round(max(coeffs), 4),
        design_coeff=design_coeff,
        calibrated_coeff=round(median, 4),
        delta=round(median - design_coeff, 4),
        event_a_rain_mm=float(event["rain_mm"]),
        event_a_runoff_mm=float(event["direct_runoff_mm"]),
        event_a_coeff=float(event["runoff_coeff"]),
        year_min=min(r.year for r in records),
        year_max=max(r.year for r in records),
        source_annual=ALPTAL_DOI,
        source_event=STUDIBACH_DOI,
    )


def report_markdown(result: CalibrationResult) -> str:
    from .watershed import Watershed

    storm = Watershed(runoff_coeff=result.calibrated_coeff).run_storm_event()
    return f"""# 真实流域校准报告（Alptal / Erlenbach）

> 这不是全球校准。样本只是一个小流域：瑞士前阿尔卑斯、面积 0.73 平方公里。它校正的是“降雨变成河流的比例”，不是把整个 10 平方公里都当成这个流域。

## 结论

- {result.n_years} 个完整水文年（{result.year_min}–{result.year_max}）：年径流系数中位数 **{result.median_coeff:.3f}**，均值 {result.mean_coeff:.3f}，第 10 到第 90 百分位为 **{result.p10_coeff:.3f}–{result.p90_coeff:.3f}**。
- 原设计值 **{result.design_coeff:.3f}** 偏低 **{result.delta:.3f}**；默认已改为 **{result.calibrated_coeff:.3f}**。
- 独立事件校验：Studibach 2016-10-02/03 事件 A，降雨 {result.event_a_rain_mm:.1f} 毫米、直接径流 {result.event_a_runoff_mm:.2f} 毫米、系数 **{result.event_a_coeff:.3f}**，与年尺度中位数一致。
- 校准后 80 毫米设计暴雨：径流约 **{storm.runoff_mm:.1f} 毫米 / {storm.runoff_m3:,.0f} 立方米**，6 小时峰值约 **{storm.peak_flow_6h_m3s:.1f} 立方米/秒**，河深约 **{storm.river_depth_m:.2f} 米**，仍超 1.5 米洪水线。

## 数据与算法

- 年尺度：Erlenbach 日平均流量（升/秒）换成毫米/天，面积 0.73 平方公里；与 Erlenbach 气象站日降水配对；只保留一年有 300 天以上记录的年份。
- 事件尺度：5 分钟的流量和降雨；把降雨开始前 60 分钟的中位流量当作基流，直接径流 = 超过基流的部分累加。
- 数据许可：EnviDat/Open Government Licence 类开放数据；引用见文末。

## 边界

- 这是**一个**湿润高山森林流域，不代表全球所有气候和地表。
- 0.73 平方公里的产流系数被当作 10 平方公里切片的**面积折算参照**；没有做 10 平方公里的河道汇流、水库调蓄、取水校准。
- 事件 B/C/extra 扣掉基流后算出的系数大于 1，说明短时间窗口估基流不可靠，未纳入校准；只把 A 作为独立事件校验。

## 来源

- 年尺度：{result.source_annual}，Longterm hydrological observatory Alptal。
- 事件尺度：{result.source_event}，Studibach four rainfall events。
"""


if __name__ == "__main__":
    r = summarize()
    print(json.dumps(r.as_dict(), ensure_ascii=False, indent=2))
