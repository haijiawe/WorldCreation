# r17-lifespan-cap 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | passed（R17 范围） |
| 完成时间 | 2026-11-28 |
| 对应 contract | [contract.md](contract.md) |
| 结论 | 寿数从 70–98 均匀抽签改为 `MAX_LIFESPAN_YEARS=98` 的生理硬上限；`OldAge` 只在 98 岁触发，98 岁前死亡全部由 UN WPP 2024 瑞士年龄别表抽 `Natural`。默认年 28 alive / 0 死 / `state_hash=0e37f14e…`，第二年 27 alive / 1 条 `Natural`（tick 9,696），R16 的 tick 8640 集中 `OldAge` 已消失。`being.died` 仍 12B、`being.death_cause` 仍 1B、`SchemaVersion` 仍 25。六臂人口计数、逐地点死亡、粮食与运输逐位不变，只重钉六条哈希；D2 不变。 |

## 1. 结果

- 状态：passed（R17 范围）。
- 完成时间：2026-11-28。
- 对应 contract：[`jobs/r17-lifespan-cap/contract.md`](contract.md)。
- 结论：死亡时点现在只有一个来源——年龄别表。`Life.lifespan_days` 仍是状态字段，但值固定为 98 年，只作生理硬上限；`MIN_LIFESPAN_YEARS=70` 保留仅为消耗一次原随机流位置，保证 `BeingTraits` 后续抽签不移动。默认年没有死亡，哈希相对 R16 移动是因为所有初始 `lifespan_days` 从随机值变成 98；第二年只有 1 条年龄别死亡，不是同 tick 集中寿终。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-sim/src/aging.rs` | `draw_lifespan` 改为 `consume_lifespan_draw`（只消耗一次 `next_u32_below(MAX-MIN+1)`，结果丢弃）；新增 `hard_lifespan_days` 返回 `MAX_LIFESPAN_YEARS=98` 年；`initial_life` 不再夹年龄、寿数固定 98；`newborn_life` 寿数固定 98，仍消耗 age/lifespan 两次抽签；单测断言改为 98 年 | 去掉年龄别表之外的第二条“到期必死”过程，同时保持原随机流位置 |
| `crates/world-sim/tests/demography_calibration.rs` | 删除“70–98 均值=84”的常量断言；新增 `period_life_expectancy` 从 22 段年率逐日累加，断言 84.07 附近；断言 `MAX_LIFESPAN_YEARS=98` 是硬上限不是人均寿命 | 校准对象从“均匀寿数均值”改为“年龄别表推出的 period e0” |
| `tests/population/baseline.json` | 六条 `state_hash` 重钉；`extended_by` 追加 R17 说明 | `lifespan_days` 改变状态哈希；计数/粮食/运输未动，没有放宽 band |
| `docs/06`、`docs/09`、`docs/13`、`docs/15`、`AGENTS.md`、`HANDOVER.md`、`README.md`、`crates/world-sim/CALIBRATION.md` | R17 状态、OPEN-44、CAP-050、S6-E7 行、批次表与校准读数 | 与实测同步；同时修正 AGENTS 必读列表的 R0–R14 与 docs/09 的“四条生产死亡路径”小债 |
| `jobs/r17-lifespan-cap/` | contract、verification、gates、默认年/第二年/五年/六臂/回放/门禁原始证据 | 复现与审计 |

## 3. 实测证据

环境：Windows 10/11 本机，PowerShell 7.6.4，Rust 1.96.0，release `target\release\worldctl.exe`；`$env:TMP`/`$env:TEMP` 指向 `%LOCALAPPDATA%\wc-test-temp`。

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `cargo build --release -p worldctl --bin worldctl` | 0 | 编译 world-sim / app-api / worldctl | release |
| `cargo build --release -p worldctl --bin census` | 0 | 六臂测量二进制 | release |
| `worldctl new --world-dir %TMP%\r17-oneshot --seed 1 --archetype realistic_earth` | 0 | 28 人默认世界，初始 `state_hash=0877c991…` | release |
| `worldctl tick --world-dir r17-oneshot --ticks 8640` | 0，26.88 秒 | 28 alive / 28 being / 0 出生 / 0 死亡 / 4,069 实时事件 / 128 species / `state_hash=0e37f14e…` / payload 472,291 B | release |
| 12×720 分块 | 0，合计 15.11 秒 | 同一 `0e37f14e…`、28 alive、4,069 实时事件、8,536 档案 | release |
| `compare_archives.mjs` one-shot vs chunk | 0 | `through=43746`、`records=8536`、`mismatches=0` | Node v22 |
| `worldctl replay --world-dir r17-oneshot --to 8640` | 0，46.42 秒 | `ticks_compared=8640`、`first_divergence=null`、`state_hash=0e37f14e…` | release |
| 默认年 archive 解析 `being.died` / `being.death_cause` | 0 条 / 0 条 | 无死亡世界没有 death / cause 事件 | Node v22 |
| 续跑第二年 `worldctl tick --world-dir r17-2y --ticks 8640` | 0 | 27 alive / 28 being / 1 死 / 4,072 实时事件 / 档案 18,360 条 / `state_hash=458d15fd…` / payload 477,633 B | release |
| 第二年 archive 解析 `being.died` | 1 条 | `parsed=1`；tick 9,696；actor 46；subject `1700…0004`；payload `e02500000000000096000000`（24 hex = 12B） | Node v22 |
| 第二年 archive 解析 `being.death_cause` | 1 条 | `parsed=1`；tick 9,696；actor 46；sequence 60,670 紧跟 death 60,669；payload `03`（Natural） | Node v22 |
| 五年探针（契约外）`r17-2y` 再推 3×8640 到 43,200 tick | 0，合计 223.01 秒 | 26 alive / 28 being / 2 死 / 档案 47,646 条 / `state_hash=265287d0…` / payload 479,774 B；两死均在 actor 46、payload `03`（tick 9,696 与 24,936），无 `OldAge` | release |
| `worldctl query --view being_list --limit 100`，R16 与 R17 同 seed 对比 | 0 | 两份 100 条 JSON 逐字节相同，说明保留一次寿数抽签后 `BeingTraits` 的姓名/年龄等抽签没有移动 | release |
| `cargo test -p world-sim --lib aging` | 0 | 30 passed | debug |
| `cargo test -p world-sim --test demography_calibration` | 0 | 9 passed | debug |
| `cargo test -p world-sim --lib` | 0 | 863 passed | debug |
| `cargo test --manifest-path tests/population/Cargo.toml` | 0 | 8 + 3 + 4 + 2 + 1 + 1 + 2 = 21 passed，0 failed；179.17 秒 | debug |
| `cargo test --all-targets` | 0 | 201 段 / **3,859 passed / 9 ignored / 0 filtered**；274.5 秒 | debug |
| `cargo test -p mcp-client --test permission` | 0 | 7 passed，0 failed；本轮宿主没有 `SBOX_SHARED_DATA_NAME` | debug |
| `cargo clippy --workspace --all-targets -- -D warnings` | 0 | 无 warning | debug |
| `cargo fmt --all -- --check` | 0 | 无 diff | — |
| `cargo run -p boundary-check -- --rules docs/dependency-rules.json` | 0 | 848 files / 0 violations；world-sim 153 files io-free 0 hit | debug |
| `cargo run -p world-golden -- --check` | 0 | 234 vectors / 33 archetype/seed worlds | debug |
| `node jobs/grid-audit-v2/verify-grid-audit.mjs` | 0 | 15 PASS / 0 FAIL；D1 79 / D2 21 / N/A 44 / D3 0 | Node v22 |

## 4. 六臂对照

命令：`census.exe --seed 1 --beings 1000 --ticks 1000 --spawn even --archetype realistic_earth`，五个非 nature 臂显式 `--nature off`，`nature_live` 显式 `--nature on`。

| 臂 | alive | births | deaths | `being.died` | `being.death_cause` | state_hash |
|---|---:|---:|---:|---:|---:|---|
| `trade_off` | 752 | 0 | 248 | 248 | 248 | `72e0884ca78f1dd3c602a0795d6fa8cdc8b065b08d9009f8ca679788aa92bfc7` |
| `trade_on` | 1000 | 0 | 0 | 0 | 0 | `fd90dcab6ce804570d12006dd212b20b9c83e81792009bf50644c8cf7f09ffe7` |
| `movement_on` | 1000 | 0 | 0 | 0 | 0 | `64e341fb384bb8d1190a21f8f0becfea4511218e48834de2fe215b5184e6e8a2` |
| `world_live` | 1000 | 0 | 0 | 0 | 0 | `6769d917a6b8d2591e7061a620d4a6eb9e063731ff4c8ccde0249fac8a7381e5` |
| `forage_only` | 1000 | 0 | 0 | 0 | 0 | `aa9b8dfaefd67587969dfe2e15c91a60bdf9e48d20b268d2f9a39187d38d469a` |
| `nature_live` | 1000 | 0 | 0 | 0 | 0 | `18039dd926cfe0e673837e9cb8a6a2384841538665446193294c3b76b584ac5b` |

逐字段核对 `alive / births / deaths / locations / tick / deaths_by_location / grain_by_location / transport`，六臂全部与基线逐位一致；只有六条 `state_hash` 因 `lifespan_days` 改变而移动。计数不动的原因是 census 的 1,000 人从 0 岁起跑、1,000 tick 只有 2.7 年，无人走到 98 岁。

## 5. 校准口径

- 参照：BFS 瑞士 2024 年出生时预期寿命 **84.2 岁**（女 86.0 / 男 82.5）。
- 代码：`demography_calibration.rs::period_life_expectancy` 用 UN WPP 2024 的 22 段男女合计年率逐日累加，得 **84.07 岁**，差 **0.13 岁**。
- `MAX_LIFESPAN_YEARS=98` 只是生理硬上限，**不是人均寿命**；旧测试“70–98 的均值 84”已删除，不再用均匀分布冒充生命表。
- 这是 D2：有真实参照、代码、参数、失败路径与测试，但没有分年龄生育率、婴儿/孕产妇死亡、疾病/意外概率通道，也没有多年回放，不能升 D3。

## 6. 解释与边界

### 6.1 已实测

- 默认年 one-shot 与 12×720 同 `state_hash=0e37f14e…`，28 alive / 0 出生 / 0 死亡 / 4,069 实时事件 / 8,536 档案，档案 `mismatches=0`。
- 第二年 27 alive / 1 死 / 1 条 `Natural`（tick 9,696），没有 tick 8640 的 `OldAge` 群。
- 五年探针 26 alive / 2 死，两条都是 `Natural`（tick 9,696 / 24,936），没有 `OldAge`；这不是契约要求的多年回放，只是补充读数。
- 六臂计数、逐地点死亡、粮食、运输逐位不变，只换六条哈希。
- `being.died` 仍 12B，`being.death_cause` 仍 1B，`SchemaVersion` 仍 25。

### 6.2 推断

- 默认年哈希移动来自 `lifespan_days` 状态变化；同一 `state_hash` 与 `mismatches=0` 说明分块路径没有引入额外差异。
- 98 岁硬上限在 28 人小样本里几乎不触发，所以“多年 0 死 / 1 死”不能用来判断寿数上限是否生效；判断依据是代码路径与 98 岁单测，不是人口计数。
- `MIN_LIFESPAN_YEARS=70` 现在只承担 RNG 流位置，不参与寿数；这是实现细节，不是新的死亡参数。

### 6.3 未验证

- 第二年没有单独重放；只重放了默认年。
- 43,200 tick 没有 one-shot 跑过，只用 8,640 tick 分三段推进；长调用仍有 backpressure/OOM 风险，不能声称“五年 one-shot 已通过”。
- 98 岁 `OldAge` 在生产世界的实际触发没有样本；只有单测覆盖显式 `Life`。
- 疾病/意外概率、`seir.died` 合并、分年龄生育、婴儿/孕产妇死亡、`Narrative.history` 容量均未验证，因为不在 R17 范围。

### 6.4 偏差

- R17 预期默认年/第二年/六臂哈希全部移动，实际六臂只有哈希移动、计数逐位未变；默认年与第二年人口计数也按预期变化（28/0 → 27/1）。
- R16 的 `mcp-client` 宿主注入例外在本轮没有复现：单测 7/7、完整 `cargo test --all-targets` 0 失败。R16 记录保留为历史环境事实，不据此修改断言。
- `just verify` 仍未跑：本机 `python -m ruff` 报 `No module named ruff`；R17 无 Python 改动，单独 Rust 门禁全部执行。

### 6.5 剩余风险

- 年龄别表仍是全因年率，`Natural` 不能细分疾病/意外；`DeathCause::Disease` 只是预留。
- 98 岁硬上限是人为生理边界，不是从生命表推出的最大寿命；若未来要“条件剩余寿命分布”，需要重新设计，不能直接把 98 改成别的数。
- 默认 28 人多年 0 死仍可能被误读为“死亡逻辑没跑”；验收必须看 actor、年龄、cause 与代码路径，不能为了可见死亡抬高死亡率。
- 长跑一次 `tick 25920` 曾在 R16 release 上 backpressure 后 OOM；R17 五年探针改用 8,640 分段，未解决长调用内存问题。

## 7. 验收清单

| 契约项 | 证据 | 判定 |
|---|---|---|
| 寿数固定 98 硬上限 | `aging.rs` `MAX_LIFESPAN_YEARS=98`、`hard_lifespan_days`；aging 单测 30 passed | 通过 |
| `OldAge` 只在 98 岁触发 | `aging_system` 逻辑未改；显式 `Life` 单测；第二年/五年无 `OldAge` cause | 通过 |
| 年龄别表仍驱动死亡 | `AGE_DEATH_RATE_PER_MILLION_PER_YEAR` 未改；第二年 `Natural` tick 9,696；period e0=84.07 | 通过 |
| RNG 流位置不移动 | `consume_lifespan_draw` 仍消耗一次抽签；R16/R17 同一 seed 的 `being_list` 100 条逐字节相同（`being-list-r16.json` / `being-list-r17.json`） | 通过 |
| `being.died` / cause / SchemaVersion 不变 | 12B payload、1B cause、`SchemaVersion=25`；默认年/第二年解析 | 通过 |
| 默认年 + 12×720 | 同 `0e37f14e…`、28 alive / 0 死 / 4,069 实时事件 / 8,536 档案；`mismatches=0` | 通过 |
| 第二年 | 27 alive / 1 死 / 1 条 `Natural`（tick 9,696） | 通过 |
| 回放 | `replay --to 8640` 46.42 秒、`first_divergence=null` | 通过 |
| 六臂基线 | 21 passed；计数/粮食/运输逐位不变，只重钉六条哈希 | 通过 |
| 全量门禁 | `cargo test --all-targets` 201 段 / 3,859 passed / 9 ignored / 0 filtered；clippy/fmt/boundary/golden/grid 全过 | 通过 |
| D 级 | CAP-050 / S6-E7 仍 D2，不升 D3 | 通过 |

## 8. 回滚

- 回滚 `crates/world-sim/src/aging.rs` 的 `consume_lifespan_draw` / `hard_lifespan_days` / `initial_life` / `newborn_life` 与相关单测，恢复 `draw_lifespan` 的 70–98 随机寿数，即回到 R16 的死亡时点模型。
- 回滚 `crates/world-sim/tests/demography_calibration.rs` 的 period e0 测试；不要把“70–98 均值 84”当成生命表。
- 回滚 `tests/population/baseline.json` 的六条 `state_hash` 与 `extended_by` 追加。
- `being.died` / `being.death_cause` / `SchemaVersion` 未动，回滚不涉及事件格式或存档迁移。

## 9. 结论

R17 用 98 岁硬上限删掉了“随机寿数到期”这条并行死亡过程，默认年和第二年的死亡时点改为年龄别表驱动；R16 的 tick 8640 集中 `OldAge` 边界效应已消失。证据覆盖默认年、分块、第二年、五年探针、回放、六臂、全量测试、clippy、fmt、boundary、golden 与 grid。仍缺疾病/意外概率、分年龄生育、婴儿/孕产妇死亡与多年回放，`CAP-050` / `S6-E7` 维持 D2，不升 D3。
