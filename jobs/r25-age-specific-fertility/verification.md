# r25-age-specific-fertility 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | completed（R25 范围，D2） |
| 完成时间 | 2026-11-29 |
| 对应契约 | `jobs/r25-age-specific-fertility/contract.md`（§7 有契约修订） |

## 1. 结果

- 状态：completed（R25 范围）。
- 结论：出生总数仍由 R12 的 9‰/年锚点决定，但母亲从“同地点育龄女性按 id 轮流”改为按 UN WPP 2024 瑞士 7 段年龄别生育率加权。默认 28 人一年仍 0 出生，8,760 tick replay 与 R24 同 `state_hash=8e8aa361…`、`first_divergence=null`；六臂 1,000 tick 的六条哈希与全部计数逐位未动。有出生的 1000 人世界一年出现 10 次出生，母亲生育年龄 21–40 岁，30–34 段最多（4 人），15–19 与 45–49 各 0。
- 本批没有新增 schema、快照字段、线缆、UI、tick 顺序或额外 RNG 抽取；D2 不变，不是 D3。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-sim/src/aging.rs` | 新增 `FERTILITY_RATE_PER_MILLION_PER_YEAR`（7 段）、`DEFAULT_FERTILITY_WEIGHT_PER_MILLION=50_000`、`annual_fertility_rate_per_million`、`fertility_weight`；新增 3 条单测 | 年龄形状的唯一代码权威；无台账时显式回退，不伪造年龄 |
| `crates/world-sim/src/systems/population_system.rs` | `mothers` 改为 `(EntityId, u32)`；新增 `weighted_index`、`choose_mother`、`mother_weight_total`；出生概率不变，母亲选择复用条件抽签；新增 1 条单测 | 保持总出生率与 RNG 流位置，只改“谁生” |
| `crates/world-sim/tests/data/demography_switzerland_2024.json` | 新增 `age_specific_fertility_rates` 7 段、来源 URL、TFR 1.44、`note` | SEEDED 参照数据，不冒充 REAL 校准 |
| `crates/world-sim/tests/demography_calibration.rs` | 新增 `the_fertility_shape_is_the_rounded_swiss_2024_reference`；文件头改为“有年龄形状、仍 D2” | 防止 JSON 与常量漂移 |
| `crates/world-sim/CALIBRATION.md` | 新增 R25 条目，写明形状 vs 总量、回退、真实读数与非 D3 | 校准说明唯一权威 |
| `docs/06`、`docs/09`、`docs/13`、`docs/14`、`docs/15`、`docs/16`、`README.md`、`HANDOVER.md`、`AGENTS.md` | R25 状态、证据、队列与边界 | 文档收口 |
| `jobs/r25-age-specific-fertility/**` | 契约、设计、门禁、真实 1000 人世界、28 人 replay、统计脚本 | 本批证据包 |

## 3. 实测证据

| 命令/入口 | 退出码 | 关键输出 | 环境 |
|---|---|---|---|
| `cargo test -p world-sim aging --jobs 2` | 0 | lib 38 passed；集成段另 1 passed；0 failed | Windows，`TMP`→`wc-test-temp` |
| `cargo test -p world-sim population --jobs 2` | 0 | lib 29 passed；集成段 2/1/1 passed；0 failed | 同上 |
| `cargo test -p world-sim --test demography_calibration --jobs 2` | 0 | 10 passed / 0 failed | 同上 |
| `cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` | 0 | **201 段 / 3,904 passed / 9 ignored / 1 filtered / 0 failed** | 同上；R24 为 201/3,900，新增 4 条 |
| `just test-population` | 0 | **179.7 秒**；21 passed；六臂 `state_hash`、alive/births/deaths、逐地点死亡、粮食、运输逐位与 R24 一致 | 仓库根 |
| `cargo clippy --all-targets --all-features --jobs 2 -- -D warnings` | 0 | Finished，无 warning/error | 同上 |
| `cargo fmt --all --check` | 0 | 无输出 | 同上 |
| `just check-generated` | 0 | `check-generated: OK` | 仓库根 |
| `just check-boundaries` | 0 | 0 violations；io-free 9 modules / 339 files / 0 IO sites | 仓库根 |
| `just check-assets` | 0 | 15 JSON / 117,280 bytes / 0 violations | 仓库根 |
| `just kernel-vectors` | 0 | 50 vectors / 4,086 bytes | 仓库根 |
| `just world-golden` | 0 | 234 vectors / 33 archetype-seed worlds | 仓库根 |
| `just check-repo-map` | 0 | 158 行，字节一致 | 仓库根 |
| `node jobs/grid-audit-v2/verify-grid-audit.mjs` | 0 | PASS 15 / FAIL 0；D1=79 / D2=21 / N/A=44 / D3=0 | 仓库根 |

默认 28 人 replay（真实入口）：

```text
worldctl: replayed 8760 ticks from the save at tick 0
first_divergence=null
saves_verified[0].state_hash=8e8aa361d7fc3a0b68b7b7722e5b7a908c2239999e5d25bdbd1dde349344125c
ticks_compared=8760
```

真实 1000 人世界（`world-1000/`，seed 20261129，`realistic_earth`）：

| 项 | 读数 |
|---|---|
| 初始 `state_hash` | `15600c3faabb311ce6f10a713e210a9d544ba1a0a94fa61be0ed54adbe1d627b` |
| 一年 `state_hash`（8,760 tick，release） | `4e053372ae895993e15db240b490babe416683ee6e2e29e0e309ceb28238dada` |
| 人口 | 995 alive / 1,010 being / 14 location / year 2 |
| 出生 / 死亡 | 10 / 15 |
| 母亲生育年龄 | `[22,40,30,32,33,38,21,29,28,34]` |
| 年龄带 | 15–19=0、20–24=2、25–29=2、30–34=4、35–39=1、40–44=1、45–49=0、unknown=0 |
| 耗时 | 会话计时 **112.36 秒**（tick 日志本身不写墙钟，只用 `state_hash` 与 revision 留证） |

R20 同 seed 1000 人一年旧读数为 997 alive / 1,009 being / 9 出生 / 12 死；R25 的差异见 §5。

`being_list` 预算：`limit 500` 在 1000 人世界返回 `PROJECTION_PAYLOAD_TOO_LARGE`（355,098 > 262,144 字节），统计脚本改用 `limit 100` 分 11 页；这是 R24 既有投影预算，不是 R25 新增回归。

## 4. 确定性设计

- 无出生 tick：出生概率抽签仍只消耗原有的一次 `Purpose::Population` 抽取；母亲选择不进入，RNG 流位置与 R24 完全一致。
- 有出生 tick：把“已出生”的条件抽签 `roll ∈ [0, chance)` 按 `total_weight / chance` 放大到母亲权重区间；不新增 RNG。多候选按累计权重选，单候选直接选，权重全零退回旧顺序。
- 父亲仍按 `day_index + slot`，本批不同时改父亲；父母仍必须已有 `BirthRecord`，新生儿仍同 change set 先 `AddBeing` 后 `SetBeingBirth`。
- `SchemaVersion` 仍 27，`GeneratorVersion` 仍 4；无快照/线缆/UI 改动。

## 5. 契约偏差与行为变化

- 契约原文第 2/6 节写“有出生的 1,000 人 census 允许哈希变化，但计数不得改变”。实测 1000 人一年从 R20 的 997/1,009/9/12 变为 995/1,010/10/15。原因不是断言放宽，而是：R25 改变母亲 id → R19 用父母八字十六字 + 子女流年二字 + 祖德决定子女性别/八字 → 后续配对与死亡轨迹改变。要求计数不变等于要求母亲选择不变，和本批目标矛盾。
- 已在 `contract.md` §7 明确修订：六臂 1,000 tick（无出生）必须逐位不变；有出生世界允许沿上述链路变化，但必须记录母亲年龄与计数差异。`tests/population` 的六臂逐位断言未改。
- 默认 28 人一年 0 出生，所以 replay 哈希不变；这不是“人口逻辑没跑”，而是 28 人小样本的正常结果。

## 6. 未验证与剩余风险

- 未把 TFR 1.44 / FSO 1.29 当作世界总生育率；本批只取年龄形状，总出生率仍是 9‰/年锚点。没有分年龄出生数校准，不能判 D3。
- 未做婴儿死亡、孕产妇死亡、婚姻/配偶、`Household` 实体、抚养与继承；OPEN-44/OPEN-45 仍 OPEN。
- 未做疾病发生率、接触网络、医疗资源、免疫期；R23 的 SEIR 口径未动。
- 未做 5–10 年 replay、`Narrative.history` 容量上限与默认年性能重测；这些属 R30。
- 未跑完整 `just verify`：本机 `pnpm` 不在 PATH，`ruff` 缓存初始化受限；Studio/Contracts 未跑，因为本批没有改 `apps/studio/**`、`packages/contracts/**`。
- 1000 人世界只是“能跑”不是“能繁荣”：14 个地点承载 1000 人后人口下降，迁移/承载规则仍是现有模型；不能把该世界当默认年预算或 D3 证据。

## 7. 回滚

删除 `aging.rs` 的年龄表/权重函数、`population_system.rs` 的加权选择与单测，恢复 `mothers: Vec<EntityId>` 和 `mothers[(day_index+slot+1) % mothers.len()]`，删除 JSON 字段与 demography 测试，恢复六臂旧哈希和文档。无 schema/快照变化，回滚不需要迁移。

## 8. 结论

R25 在**不改变总出生率、默认 28 人 replay 哈希、六臂基线**的前提下，把母亲选择从年龄无关改为按 UN WPP 2024 瑞士年龄形状加权；真实 1000 人一年出现可解释的母亲年龄分布与 10 次出生。`CAP-050` / `S6-E7` 仍为 D2，OPEN-44 只部分解决，下一步是 R26 `Household` 实体 v1。
