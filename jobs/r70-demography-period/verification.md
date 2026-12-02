# R70 验证：人口期间账本与暴露人年

## 1. 批次与范围

- 批次：R70（2026-12-01），状态 **passed**。
- 契约：[`contract.md`](contract.md)。
- 允许改动：`crates/app-api/src/state_view/demography.rs`、`crates/app-api/src/state_view/mod.rs`、本批次目录、`docs/06`、`docs/13`、`docs/14`、`docs/15`、`docs/16`、`docs/18`、`README.md`、`HANDOVER.md`、`AGENTS.md`。
- 明确不改：schema 38、快照格式、RNG、tick 语义、系统调度、`HealthView` 与 DTO 合同；没有新增 `worldctl` 子命令或 Studio 面板。
- 本批只补只读投影，不改变任何世界状态或模拟裁决。

## 2. 口径

R66 的 CBR/CDR 分母是“初始人口 × 年数”。千人一年臂的 86 个死者与 67 个新生儿在窗口内只暴露了部分时间，R69 又只有终点横截面。R70 因此按人累计：

- 出生 tick：优先 `being.born` 事件的 payload `tick(8) ‖ newborn_id(16)`，用第二段的 id 关联新生儿；开局既有居民用 `BirthRecord.birth_day` 乘日长回推；两者都没有时用“死亡/末 tick − 年龄”回推，并计入 `birth_tick_inferred`。
- 死亡 tick：`being.died` 事件的 `subject` 是死者，事件 tick 即死亡 tick。
- 暴露窗口：`[max(birth_tick, 0), min(death_tick, to_tick)]`。出生日早于纪元时保留负 tick 参与年龄带切分，只在窗口起点截到 0。
- 年龄带：按 `birth_tick + 0/5/…/85 岁 × day_length_ticks × days_per_year` 切 18 段，与暴露窗口逐段相交。跨 5 岁边界的人不会被整段算到死亡年龄带。
- 比率：`person_years_x100 = exposure_ticks × 100 / (day_length_ticks × days_per_year)`，`rate_per_1000_x100 = events × 10_000_000 / person_years_x100`，全整数，无浮点。
- 已死但没有 `being.died` 事件的人计入 `death_tick_missing`，不伪造暴露终点。
- 窗口固定为 `0..state.meta.tick`，不是任意区间查询。

## 3. 实现

- `crates/app-api/src/state_view/demography.rs`
  - `PeriodView`：`:71`。
  - `period_view`：`:253`。
  - `rate_per_1000_x100`：`:409`。
  - 期间测试：`:621`、`:652`、`:667`、`:688`。
- `crates/app-api/src/state_view/mod.rs`：模块文档补 R70 期间账本仍不写状态、不升 D3。
- `DemographyView.period` 自动进入 `worldctl info.demography.period`，没有新增 CLI parser。
- `being.born` 从 payload 第二段取新生儿 id，而不是拿 `subject`（出生地点）当人；这是本批最容易写错的一处。
- 死因与年龄横截面逻辑保持 R69 行为不变。

## 4. 测试与门禁

### 4.1 定向测试

命令：

```powershell
cargo test -p app-api demography
```

结果：`EXIT_CODE=0`，lib 测试 **8 passed / 0 failed / 357 filtered out**；后续测试二进制均为 0 命中。日志：[`targeted-demography.txt`](targeted-demography.txt)。

八条测试：

- `age_bands_split_living_and_dead_at_the_same_boundaries`
- `death_causes_are_read_from_the_one_byte_events`
- `missing_ages_are_counted_instead_of_becoming_zero`
- `period_exposure_uses_death_ticks_and_reports_crude_rates`
- `period_births_come_from_the_newborn_id_in_the_event_payload`
- `period_splits_exposure_when_a_person_crosses_a_band_boundary`
- `period_uses_negative_founder_birth_record_instead_of_inferring`
- `dead_without_a_died_event_is_not_given_a_fake_exposure`

覆盖点：1.5 人年与 CDR 66,666；从 payload 读新生儿 id；跨 5 岁边界拆成 500 + 100；负出生日的台账优先于年龄回推；无死亡事件时 `death_tick_missing=1` 且不给假暴露。

### 4.2 全量测试

命令：

```powershell
cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1
```

结果：**`EXIT_CODE=0`，207 段 / 4,158 passed / 0 failed / 9 ignored / 1 filtered**。日志：[`test-all.txt`](test-all.txt)。

R69 为 4,153 passed，R70 新增 5 条：期间暴露 4 条 + 负出生日台账回归 1 条，数目对上。第一次全量在负台账修复前跑出 4,157；修复后重跑得到 4,158，最终基线以第二次为准。

### 4.3 六臂人口基线

命令：

```powershell
just test-population
```

结果：**`EXIT_CODE=0`，227.1 秒**。日志：[`test-population.txt`](test-population.txt)。

六条 `state_hash` 与 R68/R69 逐位相同：

- `trade_off`：`e5729176af81fdaa8a15fee9abb2b7114fd9fd7537d7b9b980dce52aabc0bcbc`
- `trade_on`：`ec4eaf579be457df9eb76256dd0832b6b006287d6499fa1410ee1808593c5c24`
- `movement_on`：`014663d3c740e509e8f789916a12bfca67b7fbdbc793731bb25fcff2e962cff2`
- `world_live`：`eb9f7123ffc89d06ae2e891eaba20d4107dcc05005b700ab2bcdda87c8016910`
- `forage_only`：`a606e5c062aeba9906a93ddde9ee09c2b2a4e42af4fca5e79e085f47bde2b035`
- `nature_live`：`9abc1b6d8c36166655f4178b21a34a3200e23a07bd747fc44113e030b4c569f3`

alive/births/deaths、逐地点死亡与运输读数未变；只读投影没有进入 `state_hash`。

### 4.4 静态检查

| 检查 | 结果 | 日志 |
|---|---|---|
| `cargo clippy --workspace --all-targets -- -D warnings` | `EXIT_CODE=0` | [`clippy.txt`](clippy.txt) |
| `cargo fmt --all -- --check` | `EXIT_CODE=0` | [`fmt-check.txt`](fmt-check.txt) |
| `git diff --check` | `EXIT_CODE=0` | [`diff-check.txt`](diff-check.txt) |
| `just check-generated` | `EXIT_CODE=0` | [`check-generated.txt`](check-generated.txt) |
| `just check-boundaries` | `EXIT_CODE=0` | [`check-boundaries.txt`](check-boundaries.txt) |
| `just check-repo-map` | `EXIT_CODE=0` | [`check-repo-map.txt`](check-repo-map.txt) |
| `just check-assets` | `EXIT_CODE=0` | [`check-assets.txt`](check-assets.txt) |

只改了 `app-api` 的只读视图与文档，没有重生成契约。

### 4.5 144 格审计

命令：

```powershell
node jobs/grid-audit-v2/verify-grid-audit.mjs
```

结果：**`EXIT_CODE=0`，PASS 16 / FAIL 0**；分布仍 `D1 63 / D2 36 / D3 1 / N/A 44`。日志：[`grid-audit.txt`](grid-audit.txt)。

CSV 改完用 `Import-Csv` 复核：144 行可解析，`S6-E7.subcells` 仍是五个 D2，`next_batch` 写明“R70 期间暴露已补”。

## 5. 真实世界证据

采集脚本：[`collect.mjs`](collect.mjs)。对 `.tmp/r66` 的 16 个世界跑 `worldctl info`，抽取 `demography.period`，并与 `jobs/r66-e7a-multiseed/summary.json` 的逐世界 births/deaths 并列。最终 release 二进制在 clippy 修复后重建（`cargo build -p worldctl --release`，39.14 秒，`EXIT_CODE=0`，[`build-worldctl.txt`](build-worldctl.txt)），重采 `EXIT_CODE=0`，读数与修复前一致。

输出：[`summary.json`](summary.json)、[`summary.md`](summary.md)、[`collect.txt`](collect.txt)。

### 5.1 合计

- 16 个世界：**859,993 人年×100 = 8,599.93 人年 / 68 出生 / 96 死亡**。
- CBR **790 = 7.90‰**，CDR **1,116 = 11.16‰**。
- `birth_tick_inferred=0`，`death_tick_missing=0`：16 个世界的出生 tick 全部来自 `being.born` 或 `BirthRecord.birth_day`，没有只能靠年龄回推的人。
- 逐世界期间 births/deaths 与 R66 完全一致；R66 的粗略 8,672 人年与 R70 的 8,599.93 只差约 0.8%。
- 这说明 R66 的 CDR 不是分母算少了，而是死亡集中在老年段。

### 5.2 两档

| 档 | 世界 | 人年 | 出生 | 死亡 | CBR | CDR |
|---|---:|---:|---:|---:|---:|---:|
| 28 人 × 3 年 × 8 seed | 8 | 654.16 | 1 | 10 | 1.52‰ | 15.28‰ |
| 1000 人 × 1 年 × 8 seed | 8 | 7,945.77 | 67 | 86 | 8.43‰ | 10.82‰ |

小样本档只有 1 个出生、10 个死亡，CBR/CDR 的抽样波动很大，不能当稳定率；千人档更接近 R66 的合并读数。

### 5.3 年龄带

| 年龄带 | 暴露人年 | 死亡 | 死亡率 |
|---|---:|---:|---:|
| 0–59 各带 | 7,020.54 | 0 | 0 |
| 60–64 | 266.67 | 1 | 3.74‰ |
| 65–69 | 338.00 | 0 | 0 |
| 70–74 | 356.00 | 0 | 0 |
| 75–79 | 351.00 | 16 | 45.58‰ |
| 80–84 | 261.63 | 76 | 290.48‰ |
| 85+ | 6.00 | 3 | 500.00‰ |

96 死全部在 60+；0–59 各带死亡为 0。80–84 与 85+ 的死亡率很高，与 R69 的“95/96 死在 75+”一致，也与 1000 人档第 2 年首日批量寿终的观察方向一致。

## 6. 已实测、推断、未验证

### 已实测

- 8 条人口定向测试通过。
- 207 段 / 4,158 passed 全量测试 exit 0。
- 六臂 227.1 秒 exit 0，六条 hash 与 R68/R69 逐位相同。
- clippy / fmt / diff / 四项 check / 144 格审计全 0。
- 16 个真实世界期间读数，逐世界 births/deaths 与 R66 对上。
- 期间暴露合计 8,599.93 人年；年龄带死亡分布与 R69 横截面一致。

### 推断

- R66 的 CDR 11.070‰ 与 R70 的 11.16‰ 接近，说明“初始人口 × 年数”分母的偏差对合并 CDR 只有约 0.8% 量级；这不是解析证明，只是这 16 个世界的实测。
- 80–84 的高死亡率主要由命理寿元收口造成（R69 的 Fate 94 / Disease 2），R70 只提供人年分母，不重新归因。

### 未验证

- 任意区间查询（例如只看第 2–3 年）没有做；当前窗口固定 `0..tick`。
- 分年龄生育率（ASFR）没有做；本批只有出生总数，没有母亲年龄分母。
- 婴儿/孕产妇死亡的专门分母没有接；它们仍混在总死亡里。
- 家庭户迁移、真实生命表、8 seed × 10 年矩阵没有做。
- 没有与 UN WPP 或瑞士生命表逐年龄带做统计检验；本批只给出读数。
- R70 不改变 D 级，`S6-E7a`/`E7e` 仍 D2。

## 7. 偏差与风险

### 7.1 clippy 返工

第一次 `cargo clippy -p app-api --all-targets -- -D warnings` 在 `demography.rs:292` 报 `unnecessary_fallible_conversions`：`i64::try_from(life.age_days)` 对 `u32→i64` 不可能失败。改成 `i64::from(life.age_days)` 后重跑 exit 0。该修复是等价转换，但第一次 release 二进制是在修复前构建的；本文件 §5 的最终证据已用修复后重建的 release 重采，读数一致。

### 7.2 全量测试两次

第一次全量（负台账修复前）是 207 段 / 4,157 passed；`docs/14`/`docs/16` 当时按 4,153 + 4 预写 4,157，实测与预写一致。随后发现负出生日台账分支问题，修代码并新增 1 条回归测试，第二次全量是 207 段 / 4,158 passed，文档已回改。最终基线以第二次为准；第一次读数只保留在日志历史里，不作为最终证据。

### 7.3 负出生日台账的返工

第一次采集得到 `birth_tick_inferred=8,132`：实现里用了 `Some(record) if record.birth_day >= 0`，把开局既有居民的负 `birth_day` 全部赶到“末 tick − 年龄”回推分支。推算出的暴露总量恰好没变（8,599.93 人年），但口径错了：台账已经是权威出生日，不该再回推，也不该把 8,132 人记成“推断”。

修法是所有 `BirthRecord` 一律优先，负 tick 保留到窗口起点再截 0；新增 `period_uses_negative_founder_birth_record_instead_of_inferring` 回归测试，用“台账出生日比年龄回推更早”的夹具证明台账优先。重采后 `birth_tick_inferred=0`，其他合计读数不变。这次返工说明“总数对”不等于“口径对”，旧读数已作废。

### 7.4 口径风险

- `BirthRecord.birth_day` 是“世界日”，不是 tick；乘日长换算在 365 天历下是整数，但如果未来世界历改变、有闰日或 `day_length_ticks` 不是整天，需要重新核对。`being.born` 的 tick 是直接值，优先于台账。
- 年龄带切分用 `birth_tick + 岁数 × day_length_ticks × days_per_year`，默认 365 天历；非 365 天历的世界会按自己的 `days_per_year` 算，但没有跨历法回放证据。
- 死亡 tick 只认 `being.died`；如果未来有新的死亡通道不写该事件，会进 `death_tick_missing`，不会静默算错。
- 28 人档样本太小，1 个出生 / 10 个死亡不能支撑率结论；只有千人档的 67/86 稍有分量。
- 当前年龄带死亡率是“期间死亡 / 期间暴露”，不是生命表 `q(x)`；不能直接与 UN WPP 的年龄别死亡率逐项比较。

## 8. 回滚

本批只新增只读字段与测试，不改 schema/快照/RNG/tick/系统调度。回滚只需还原 `demography.rs`、`state_view/mod.rs` 与文档；已生成的世界快照不受影响。若要保留 R69 的横截面而撤掉期间账本，删 `DemographyView.period` 字段及其测试即可，`worldctl info.demography` 的其余字段不受影响。
