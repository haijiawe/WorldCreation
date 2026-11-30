# 校准数据（派生层）

这两个文件从设计包 `docs/design/world-engine-20261124/data/real/` 原样复制，只用于 `world-hydro` 的校准回读测试，不参与运行时。

| 文件 | 内容 | 来源 |
|---|---|---|
| `alptal_annual.csv` | Alptal/Erlenbach 1978–2025 共 48 个完整水文年，列：`year,rain_mm,runoff_mm,days,runoff_coeff,area_km2,source` | EnviDat [`10.16904/envidat.380`](https://doi.org/10.16904/envidat.380)，WSL |
| `studibach_event_a.json` | Studibach 事件 A（2016-10-02/03）：7.8 mm 降雨、5.89 mm 直接径流、系数 0.7551 | EnviDat [`10.16904/envidat.310`](https://doi.org/10.16904/envidat.310) |

## 派生方法

- 年尺度：Erlenbach 日平均流量（L/s）→ mm/day，面积 0.73 km²；与气象站日降水配对；只保留一年 ≥300 天的年份；年径流系数 = 年径流 / 年降水。
- 事件尺度：5 分钟 Q/P；降雨前 60 分钟中位流量作基流；直接径流 = Σ max(Q−Qb,0)·Δt。
- 设计包内的重建脚本：`docs/design/world-engine-20261124/tools/build_real_data.py --check/--write`。本仓不复制原始 XLSX，只保留派生层。

## 边界

- 这是**一个**湿润高山森林流域（0.73 km²），不是全球校准，也不是 10 km² 真实流域边界。
- 面积归一化的产流系数可以移植到 10 km² 切片；汇流、水库调蓄、取用水仍未校准。
- 数据许可：EnviDat 开放数据；引用时使用上面的 DOI。
