# data/real — 真实校准数据

这里只放**已实际下载并用于校准**的公开数据，不放“准备以后用”的空表。

## 1. 年尺度：Alptal / Erlenbach

- 数据集：Longterm hydrological observatory Alptal (central Switzerland)
- DOI：`10.16904/envidat.380`
- 页面：https://www.envidat.ch/dataset/4de5d4cd-f265-48b9-98a1-290d6f78fb23
- 原始文件：`alptal_met.xlsx`、`alptal_runoff.xlsx`
- 用法：Erlenbach 日平均流量（L/s）→ mm/day；面积 0.73 km²；与 Erlenbach 气象站日降水配对；只保留 ≥300 天的年份。
- 派生文件：`alptal_annual.csv`（1978–2025，48 个完整年），可用 `python3 tools/build_real_data.py --write` 从原始 XLSX 重建。
- 关键结果：产流系数中位数 **0.735**，P10–P90 **0.643–0.815**。

## 2. 事件尺度：Studibach

- 数据集：Discharge, rainfall, and deuterium compositions ... four rainfall events
- DOI：`10.16904/envidat.310`
- 页面：https://www.envidat.ch/dataset/dd1a478e-23f4-49e5-a240-c1985147bf27
- 原始文件：`qp_eventa.csv`、`qp_eventb.csv`、`qp_eventc.csv`、`qp_extra.csv`
- 派生文件：`studibach_event_a.json`
- 用法：5 分钟 Q/P；降雨开始前 60 分钟的中位流量作基流；直接径流 = Σ max(Q−Qb,0)·Δt。
- 事件 A：降雨 7.8 mm、直接径流 5.89 mm、系数 **0.755**；同样由 `tools/build_real_data.py` 从 `qp_eventa.csv` 重建。
- 事件 B/C/extra：基流分离后 C>1，短窗口基流估计不可靠，**不纳入校准**。

## 3. 口径与边界

- 这是**一个**湿润高山森林流域，不是全球校准，也不是 10 km² 真实流域边界。
- 0.73 km² 的**面积归一化产流系数**被移植到 P0 的 10 km² 切片；没有做 10 km² 汇流、水库调蓄、取用水校准。
- `share=0.0005`、`cap=6 m³/day`、25×40 空间映射仍是 P0 抽象，不是实测值。
- 原始 XLSX/CSV 不改动；`alptal_annual.csv` 与 `studibach_event_a.json` 是派生层。
- 原始到派生已脚本化：`python3 tools/build_real_data.py --check` 校验，`--write` 重建。`worldsim/calibration.py` 只读取派生层做统计，不负责清洗。
- 许可：EnviDat 开放数据；引用时使用上面的 DOI。
