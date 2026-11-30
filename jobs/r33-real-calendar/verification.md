# r33-real-calendar 验证记录

## 1. 已实测

### 1.1 模块单测（7 条）

`cargo test -p world-domain civil`：

- `epoch_is_1978_01_01_sunday`：`days_from_civil(1978,1,1)=0`、`civil_from_days(0)=1978-01-01`、ISO 星期 7、年内第 1 天。
- `known_anchors_match_python_datetime`：7 个锚点（1978-12-31 / 1979-01-01 / 1980-02-29 / 2000-02-29 / 2026-11-29 / 2100-02-28 / 2100-03-01）的日号与星期与 Python `datetime` 一致。
- `leap_years_follow_gregorian_rule`：1980/2000 闰，1900/2100 不闰；2 月天数 28/29 正确。
- `invalid_dates_are_rejected`：平年 2 月 29、13 月、0 月、4 月 31、0 日、32 日全部 `None`。
- `every_day_of_48_years_round_trips`：1978-01-01 至 2026-12-31 共 **17,897 天**逐日 `civil_from_days(days_from_civil(d)) == d`；2026 年 12 个月天数求和 365。
- `clock_projection_matches_epoch_and_year_boundaries`：默认 24 tick/日时钟下 tick 0 → 1978-01-01、8,760 → 1979-01-01、17,864×24 → 2026-11-29。
- `tick_before_epoch_is_rejected`：`epoch_start_tick=24` 时 tick 0 返回 `TickOutOfRange`。

退出码 0，7 passed / 0 failed。

### 1.2 Python 参照锚点（112 条）

`python jobs/r33-real-calendar/compare_with_python.py` 生成 `crates/world-domain/tests/data/civil_anchors.json`：1978–2026 每年 1 月 1 日/12 月 31 日 + 每个闰年的 2 月 29 日 + 2100-02-28/2100-03-01，共 112 条。

`cargo test -p world-domain --test civil_anchors`：逐条比对 `days`、`weekday`、`day_of_year`、`leap`、`iso_string`，1 passed / 0 failed，退出码 0。

### 1.3 真实入口（worldctl）

`cargo build -p worldctl` 退出码 0。28 人 seed 1、`realistic_earth`：

| tick | civil_date | 星期 | 年内日 | state_hash |
|---:|---|---:|---:|---|
| 0 | 1978-01-01 | 7（周日） | 1 | `e94e0d14…` |
| 8,760 | 1979-01-01 | 1（周一） | 1 | `e15625d4…` |

两条 `state_hash` 与 R29 记录的初始/一年哈希逐位一致，证明公历投影是只读的、没有改状态。

### 1.4 边界与生成物

- `cargo run -p boundary-check -- --rules docs/dependency-rules.json`：退出码 0，io-free 9 模块 / 347 文件 / 0 命中，UI 254 文件 / 0 命中。
- `just check-generated`：`check-generated: OK`，退出码 0。
- `cargo fmt --check`：退出码 0。
- `cargo clippy -p world-domain -p worldctl --all-targets -- -D warnings`：退出码 0。

## 2. 推断（未直接测量）

- 公历算法在 `i64` 极值处不 panic：内部用 `i128`，`civil_from_days` 对超 `i32` 年份返回 `OutOfRange`；但没有为 `i64::MAX` 写专门测试。
- 多平台逐位一致：纯整数、无浮点、无平台依赖，按代码结构推断；只在 Windows x86_64 实测。

## 3. 未验证

- Studio 日期列：本批明确不做。
- 天文时间（日出日落/节气/星历）：未做，OPEN-07。
- 多世界各自配纪元：未做，要改 `WorldMeta` 并升 schema。

## 3.1 全量门禁（补记）

- `cargo test --workspace --all-targets --jobs 2 -- --test-threads=2`：退出码 0，**202 段 / 3,962 passed / 0 failed / 9 ignored**（R31 为 201 段 / 3,953 passed；本批 +1 段 +9 passed）。原始输出 `.tmp/r33-test-all.txt`。
- `just kernel-vectors`：OK，50 vectors，4,086 字节。
- `just world-golden`：OK，234 vectors / 33 archetype-seed worlds。

## 4. 偏差

- 契约 §6 写的 `target\debug\worldctl.exe new --dir ...` 实际参数是 `--world-dir`；`--dir` 也接受，不影响结论。
- 全量门禁段数 202 比 R31 的 201 多 1：新增 `civil_anchors.rs` 集成测试段；passed +9 = civil 7 条 + civil_anchors 1 条 + 1 条 doc test。

## 5. 剩余风险

- **两个“年”并存**：`WorldClock.year`（365 天）与 `CivilDate.year`（公历）在闰年会差 1 天。UI/叙事若混用会看到“世界第 3 年 = 1980 年”这类不一致；本批只在 `worldctl info` 暴露，未接 UI，风险受控。接 UI 前要先定“对外只显示 `CivilDate`”。
- **纪元写死 1978**：常量适合第一世界（Alptal），不适合所有世界；多世界要改 `WorldMeta`，属 schema 变更。
- **公历不是观测**：本批不声称 D3；`S6-E0` 仍 D2，D3 需要“真实数据 + 校准 + 回放”，而公历是规范。
- **`days_per_year=365` 的消费者未改**：年窗口、生育率、死亡率仍按 365 天年，与公历闰年有 1 天/4 年的漂移；这是既有设计，本批不动。
