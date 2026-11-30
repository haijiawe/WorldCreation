# r66-e7a-multiseed 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | completed |

## 1. 结果

- 状态：completed
- 完成时间：2026-11-30
- 对应 contract：`jobs/r66-e7a-multiseed/contract.md`
- 结论：16/16 世界完成（28 人 × 3 年 × 8 seed、1000 人 × 1 年 × 8 seed）；两条 `replay --to` 均 `first_divergence=null`。`S6-E7a` 仍是 D2：这批只补多 seed 描述统计与跨进程回放，不改生育/死亡机制。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-sim/src/session.rs` | `advance` 只在日边界裁剪，错误路径与调用末尾不再兜底；`replay_to` 去掉 target 边界裁剪 | 修 R66 暴露的“一次 `advance(26_280)` 撞 tick 10,000 预算后多裁一次、replay 不在同处裁”的同进程分叉 |
| `crates/world-sim/src/session.rs` | 新增 `a_call_boundary_is_not_a_retention_boundary` | 把调用边界与保留边界钉开 |
| `tools/dev/worldctl/src/commands.rs` | `info` 新增只读 `birth_records`、`newborns_by_sex`；新生儿按“有父母记录”统计，包含出生当天 | 原 `birth_day > 0` 会漏掉出生当天的新生儿 |
| `jobs/r66-e7a-multiseed/run-matrix.mjs` | 16 世界矩阵脚本（release `worldctl`，并发 8） | 可复跑入口 |
| `jobs/r66-e7a-multiseed/summarize.mjs` | `years = ticks / 8_760` | 引擎是 8,760 tick/年，原 `/365` 把人年放大约 24 倍 |
| `jobs/r66-e7a-multiseed/summary.json` | v3 的 16 行世界结果与 2 条 replay | 本批主证据 |
| `jobs/r66-e7a-multiseed/aggregate.json` | v3 合并统计 | 本批主证据 |

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `node jobs/r66-e7a-multiseed/run-matrix.mjs` | 16/16 ok，两条 replay exit 0 | `summary.json` `generated_at=2026-11-30T14:23:54Z` | 本机 Windows，release `worldctl`，并发 8 |
| `node jobs/r66-e7a-multiseed/summarize.mjs` | exit 0 | `aggregate.json` `generated_at=2026-11-30T14:26:36Z` | 同上 |
| `cargo test -p world-sim --lib birth::tests` | 11 passed | `test-birth-v3.txt` | 本机，`TMP=%LOCALAPPDATA%\wc-test-temp` |
| `cargo test -p world-sim --lib session` | 27 passed | `test-session-v2.txt` | 同上 |
| `cargo test -p world-store --lib decision_log` | 3 passed | R63 证据 | 同上 |

### 3.1 矩阵读数（v3）

| 臂 | 世界 | 初始人口 | tick/世界 | 总人年 | 出生 | 死亡 | CBR‰ | CDR‰ |
|---|---|---|---|---|---|---|---|---|
| small-3y | 8 | 28 | 26,280 | 672 | 1 | 10 | 1.488 | 14.881 |
| thousand-1y | 8 | 1000 | 8,760 | 8,000 | 67 | 86 | 8.375 | 10.750 |
| 合并 | 16 | — | — | 8,672 | 68 | 96 | **7.841** | **11.070** |

对照瑞士 2024 参照（CBR 8.7‰、CDR 7.93‰）：合并 CBR 低 9.9%，合并 CDR 高 39.6%；千人大臂 CBR 低 3.7%、CDR 高 35.6%。28 人臂只有 1 个出生、10 个死亡，只作死亡/寿命描述，不能当出生率证据。

出生性别（只有世界内出生、有父母记录的才计）：千人大臂 33 男 / 34 女 = 97.06:100；小臂 1 男 / 0 女；合并 34 男 / 34 女 = 100:100。这是 68 个出生的描述统计，不是出生登记校准。

末态 `state_hash`：

| seed | small-3y | thousand-1y |
|---|---|---|
| 1 | `945475d2…` | `924edac0…` |
| 2 | `c37c5b7e…` | `ec60f6de…` |
| 3 | `ca80cb37…` | `7340c8fe…` |
| 4 | `b560500e…` | `481ee081…` |
| 5 | `a006f5a5…` | `9cc2575e…` |
| 6 | `b70064e8…` | `e8b6a292…` |
| 7 | `40028f10…` | `4e5bb119…` |
| 8 | `bbff0240…` | `3300c691…` |

耗时：16 个世界合计 5,721.5 秒（小臂 4,084.9 秒、千人大臂 1,636.6 秒），最长单世界 808.6 秒（small seed 5）。

### 3.2 回放

| 臂 | seed | tick | 结果 | final hash | 耗时 |
|---|---|---|---|---|---|
| small-3y | 1 | 26,280 | `first_divergence=null`、`ticks_compared=26280` | `cfe55cbc…` | 297.66 秒 |
| thousand-1y | 1 | 8,760 | `first_divergence=null`、`ticks_compared=8760` | `1164b9fa…` | 166.68 秒 |

### 3.3 v2 的两处错误与 v3 修正

- `summarize.mjs` 原 `years = ticks / 365`，把 8,672 个真实人年写成 208,128，CBR/CDR 相应缩小 24 倍；v3 改为 `/8_760`。
- 千人大臂 v2 的出生性别是 40 女 / 27 男；v3 的 R64 混合桶与 R65 CFR 改变出生/死亡路径后是 34 女 / 33 男。v3 的 67 个出生与 v2 同量，但个体不同，末态 hash 全部重钉。
- small seed 6 在 v2 是 `25675381…`，v3 是 `b70064e8…`——该世界只有 1 个出生，性别变化会改整条下游状态。

### 3.4 全量门禁与六臂

- 全量：`cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1`，207 段 / **4,138 passed / 0 failed / 9 ignored / 1 filtered**，exit 0（最终复跑 `test-all-v5.txt`；首跑分叉失败 `test-all-v3.txt` exit 101 保留）。
- 定向：`retention` 14 passed（`the_session_prunes_and_a_driven_session_stays_bounded` 改为把世界推到日边界再断言上界）；`boundary-check` 38 passed（`decision_log` 测试不再用 `SystemTime::now()` 建临时目录）。
- 六臂：`just test-population` **183.7 秒 exit 0**（`test-population-v4.txt`），alive/births/deaths 与逐地点、粮食、运输与 R56 逐位相同；六条哈希仍是 `e5729176…` / `ec4eaf57…` / `014663d3…` / `eb9f7123…` / `a606e5c0…` / `9abc1b6d…`。R64 的性别规则与 R65 的 CFR 没有移动 1,000 tick 基线（五个生产臂 births=0，疾病死亡未触发 65+ 档）。
- 静态门禁：`cargo clippy --workspace --all-targets -- -D warnings` exit 0（18.92 秒，`clippy-v4.txt`）；`cargo fmt --all --check` exit 0（`fmt-check-final.txt`）；`git diff --check` exit 0（只有 `docs/16` 的 CRLF 提示）；`just check-generated` / `check-boundaries` / `check-repo-map` / `check-assets` 均 0（`*-final.txt`）；`check-repo-map` 首跑曾红（生成物仍记 51 个系统），重跑 `just repo-map` 后 52 个系统、160→161 行，复验 0。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| `S6-E7a` 多 seed 描述统计 | 16/16 | `summary.json`、`aggregate.json` |
| 跨进程 replay | 2/2 `first_divergence=null` | `summary.json.replays` |
| 调用边界不裁剪 | 通过 | `a_call_boundary_is_not_a_retention_boundary` |
| 新生儿统计含出生当天 | 通过 | `newborns_by_sex` 口径 + 千人大臂 67 出生与 `being_count - 1000` 一致 |
| `S6-E7c` 性别比描述 | 34 男 / 34 女（n=68） | 只作描述，不升 D3 |
| `S6-E7e` CFR 变化的下游影响 | 全量重钉 | 六臂与全量门禁 |

## 5. 确定性和恢复

- Golden/hash：16 个世界各自独立 seed，无跨 seed 相同要求；同一 seed 重跑必须同 hash，由 replay 证明。
- 回放：两条 `replay --to` 从 tick 0 快照与输入日志重算到末 tick，`first_divergence=null`。
- 存档 round-trip：`worldctl info` 读回 `birth_records`/`newborns_by_sex`，不改快照。
- 故障注入：R66 第一轮 tick 10,000 分叉已复现并修复；见 §3.2。
- 未覆盖的边界：没有做跨进程分块（每世界一次 `tick`、只保存一代）；没有 8 seed × 10 年。

## 6. 偏差

- 与 contract 的范围偏差：无。矩阵规模按 contract 的 28×3 年 + 1000×1 年执行，未扩到 10 年。
- 为什么：10 年两档成本过高，28 人 10 年也只有约 2–3 个出生，统计上仍不足。
- 对架构/依赖/数据格式的影响：`session` 的裁剪边界变化是确定性语义修正，不改 schema/快照/RNG/tick 规则；`worldctl info` 只读。
- 谁批准：用户“把他们都做了”授权处理全部剩余项；contract 已把 8 seed 定为成本与覆盖的折中。

## 7. 未验证与风险

- 未运行项及原因：8 seed × 10 年两档；分年龄生育率与真实生命表；家庭户迁移。
- 推断项：千人大臂 CBR 8.375‰ 与瑞士 8.7‰ 接近，但 67 个出生、8,000 人年的 95% 抽样波动约 ±2.4‰，不能据此声称校准通过；CDR 11.07‰ 高于参照 7.93‰，主要来自 79–84 岁批量寿终与疾病死亡，未做死因分层校准。
- 已知风险：68 个出生的性别比 100:100 是描述值，不能证明下一年仍 105:100；`S6-E7c` 仍是作者规则。
- 下一 job 必须处理的问题：若要 E7a 升 D3，需要分年龄生育率、真实生命表与家庭户迁移；若要 E7c 升 D3，需要真实出生登记样本，而不是继续调阈值。

## 8. 安全与性能

- 权限/工具/路径：只写 `.tmp/r66/` 与 `jobs/r66-e7a-multiseed/`；不碰快照格式/权限模型。
- 敏感数据：无。
- 性能是否达到 contract 目标：是。16 世界总耗时 5,721.5 秒，单世界最长 808.6 秒；两条 replay 464.3 秒。
- 若未达到：不阻塞。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes。
- 标记 completed 的依据：16/16 世界 ok、两条 replay 无分叉、`summary.json`/`aggregate.json` 已按 v3 重算。
- 回滚点：删除 `.tmp/r66/` 与 `summary.json`/`aggregate.json`；代码只回滚 `info` 字段与 `session` 裁剪修正。
- 需要重新评估的 ADR/未决事项：`S6-E7a` 仍 D2；`S6-E7c`/`S6-E7e` 仍 D2；是否要把 10 年两档纳入下一批，待用户裁定。
