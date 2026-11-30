# r3-alptal-calibration-readback 验收

## 已实测

| 检查 | 命令 | 结果 |
| --- | --- | --- |
| 新增回读测试 | `cargo test -p world-hydro --test calibration_data` | exit 0；3 passed / 0 failed |
| `world-hydro` 全量测试 | `cargo test -p world-hydro` | exit 0；9 + 19 + 3 = 31 passed / 0 failed；doc-tests 0 |
| 格式 | `cargo fmt --check` | exit 0（先 `cargo fmt -p world-hydro` 修过换行） |
| Clippy（测试） | `cargo clippy -p world-hydro --tests -- -D warnings` | exit 0（修过 1 条 `manual_is_multiple_of`） |
| 144 格审计 | `node jobs/grid-audit-v2/verify-grid-audit.mjs` | exit 0；15 / 15 PASS；D1 81 / D2 19 / D3 0 / N/A 44 |
| 空白错误 | `git diff --check` | exit 0 |
| 全量门禁（尝试） | `just verify` | **未完整 exit 0**：setup / generated / repo-map / boundaries / assets / kernel-vectors / world-golden / fmt / clippy / pnpm lint 全过；卡在 `python -m ruff` 的缓存初始化（本机 `.ruff_cache` 拒绝访问） |
| Ruff（绕缓存） | `python -m ruff check --no-cache services/training --select E4,E7,E9,F` | exit 0；All checks passed |
| 全量测试（cargo + pnpm） | `just test` | cargo 段全过；pnpm 段 84 文件 / 1,275 测试全过；Python 段因环境缺 pytest 未启动 |
| Python 测试（临时 pytest） | `python -m pytest tests -q --basetemp=../../.tmp/pytest-base` | exit 0；704 passed / 1 skipped |

### 全量计数

- cargo：**197 段 / 3,827 passed / 9 ignored / 0 failed**（R10 时 196 段 / 3,824；R11a 新增 3 条）。
- pnpm：84 个测试文件 / 1,275 条通过。
- Python：704 passed / 1 skipped。

### 测试实际断言

- `annual_dataset_is_complete_and_from_the_reference_catchment`：48 行、1978–2025、每年 ≥300 天、面积 0.73 km²、`runoff_mm / rain_mm` 与 `runoff_coeff` 一致；年均降水落在 2,000–2,800 mm。
- `the_calibrated_constant_is_the_median_of_the_real_years`：中位数 = `ALPTAL_RUNOFF_PPM`（±0.001）；均值 0.7316（±0.001）；P10 0.6432、P90 0.8148（±0.001）。
- `event_a_is_within_the_annual_band`：事件 A 7.8 mm / 5.89 mm / 0.7551；与年中位数差 < 0.05；落在年尺度 P10–P90 内。

实测数据（Node 旁路核对，仅用于文档）：48 年均降水 **2,298 mm**（范围 1,777–2,935）；设计年雨 `80 × 365 × 0.35 = 10,220 mm`，差 **4.45 倍**。

> **R11b 后记（2026-11-28）**：上面这条「10,220 mm / 4.45 倍」是错误口径——80 mm 是 `world-hydro` 的单场暴雨情景，不是 `world-sim` 的日雨。旧默认实际是 `350‰ / 40 mm`，年雨 **2,618.875 mm**，只比 Alptal 高 **14.0%**。R11b 已改成 `572‰ / 21 mm`（年雨 2,296.58 mm、湿润日 57.2%），见 `jobs/r11b-rain-calibration/verification.md`。本记录保留原文作为当时事实，不拿错误口径继续引用。

## 推断

- 0.735 现在可以从仓内数据复算，不再只是 `calibration.rs` 里的一个字面量。
- 事件 A 与年尺度中位数差 0.02，说明 0.735 不是单一年份的偶然值。
- 生产代码零改动，所以 `world-sim` 的水账、食物、人口读数不受影响。

## 未验证

- **`just verify` 未完整 exit 0（环境问题，不是代码失败）**：本机 `just verify` 在 `python -m ruff` 的缓存初始化处报“拒绝访问”；同一份 lint 用 `--no-cache` 通过。`just test` 的 cargo / pnpm 段通过，Python 段因环境缺 pytest 未启动，另用临时 pytest 跑出 704 passed / 1 skipped。下次在有正常 `.ruff_cache` 与 pytest 的机器上应重跑完整 `just verify`。
- **未做逐日 / 逐事件回放**：只有年尺度系数进入测试，没有用 Alptal 的日降雨序列驱动 `world-hydro` 的日模型。因此 **D3 不成立**，`docs/15` 的 D3 仍为 0。
- **未改默认日雨**：R11b 未做；`RAIN_MM=80`、`RAIN_CHANCE_PER_MILLE=350` 原样保留。
- **未从原始 XLSX 重新派生**：数据是从设计包的派生层原样复制，未重跑 `build_real_data.py`。

## 偏差

- `crates/world-hydro/Cargo.toml` 新增 `serde_json` 的 dev-dependency。根 workspace 已有 `serde_json = "1.0"`，不新增生产依赖。
- `CALIBRATION.md` 的结论仍是 D2，没有因为“数据进仓”升级；新增段落明确写“不证明 80 mm 暴雨或 10 km² 流域”。
- `docs/15-144-grid-audit.csv` 未改：本批不升任何格的 D 级，S5-E3 仍是 D1（真实 GIS 流域边界仍缺）。

## 剩余风险

- 年雨缺口会继续让水账、作物、人口读数偏离现实参照。**R11b 已修正口径并关闭该缺口**：旧默认不是 10,220 mm，而是 2,618.875 mm（+14.0%）；真正的问题是湿润日频率 35% 对 56.49%、湿润日均 20.5 mm 对 11.14 mm。新参数 572‰ / 21 mm 已落地；极端尾与湿干持续仍留给 R11c。
- Alptal 是 0.73 km² 湿润高山森林流域；面积归一化的系数可移植，但汇流、调蓄、取用水不可移植。
- 设计包数据若更新，`tests/data/` 会漂移；需要重跑 `build_real_data.py --check` 并重新复制。
- 数据许可与引用：EnviDat `10.16904/envidat.380`、`10.16904/envidat.310`；对外展示时保留 DOI。

## 回滚

```powershell
Remove-Item -Recurse -Force crates/world-hydro/tests/data
Remove-Item -Force crates/world-hydro/tests/calibration_data.rs
git checkout -- crates/world-hydro/Cargo.toml crates/world-hydro/CALIBRATION.md docs/09-open-decisions.md docs/13-world-engine-core-rewrite.md docs/14-execution-spec-v2.md AGENTS.md
Remove-Item -Recurse -Force jobs/r3-alptal-calibration-readback
```
