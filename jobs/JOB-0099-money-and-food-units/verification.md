# JOB-0099 验收记录：食物按公斤计价（货币分币已放弃）

> 本 job 分两步交付：第 0 步（目录披露质量与每吨价、设计审计）与第 1 步（食物按公斤、价格真实化、五类指纹重钉）。
> 两步都已落地，本文件是最终验收记录。

## 1. 交付了什么

| 步 | 项 | 内容 |
| --- | --- | --- |
| 第 0 步 | 代码 | `crates/app-api/src/state_view/economy.rs`：`GoodDefRow` 新增 `mass_kg_per_unit: u32` 与 `base_price_per_tonne: i64`；新增 `fn base_price_per_tonne(spec)`，按 `base × 1000 ÷ 每件公斤` 折算，质量未知返回 0 |
| 第 0 步 | 文档 | `docs/12` 新增 §13 真实性审计与 §14 四层分工；`docs/11` 新增 §13；`docs/03` 两行；README 一节 |
| 第 1 步 | 代码 | `crates/world-sim/src/economy.rs` 的 13 种食物把「一件」正名为「一公斤」（`mass_kg_per_unit = 1`）且基准价整体下调；`crates/world-content/src/model.rs` 与 `assets/content/templates/goods.json` 同步 |
| 第 1 步 | 测试 | `crates/world-sim` 六条硬编码价的断言改成从 `economy::spec()` 派生；`crates/app-api/tests/state_view.rs` 的目录测试加断言 |
| 第 1 步 | 重钉 | 物化哈希、`world-golden` 内容哈希、六对照组 `baseline.json`（hash 与 transport）、`money.rs` 增长天花板 |

## 2. 食物新价表（一件 = 一公斤，全部从 `economy::GOODS` 实测）

| 货 | 中文 | 基准价（钱/公斤） | 营养（基点/公斤） | 旧基准价 |
| --- | --- | --- | --- | --- |
| grain | 谷物 | 6 | 600 | 20 |
| meal | 口粮 | 12 | 1000 | 50 |
| bread | 馒头 | 18 | 1200 | 90 |
| noodles | 面条 | 16 | 1150 | 85 |
| pork | 猪肉 | 60 | 2500 | 260 |
| beef | 牛肉 | 90 | 2400 | 300 |
| mutton | 羊肉 | 70 | 2300 | 240 |
| poultry | 禽肉 | 40 | 2000 | 200 |
| milk | 奶 | 12 | 800 | 60 |
| egg | 蛋 | 24 | 2000 | 120 |
| vegetables | 蔬菜 | 8 | 700 | 40 |
| fruit | 水果 | 9 | 600 | 45 |
| fish | 鱼 | 20 | 900 | 70 |

营养值一个都没有改：饥饿每 tick 涨 50 基点、一天 12 tick = 600 基点/天，谷物 600 基点/公斤正好一人一天一公斤。
所以这一 job 改的只是「一份 = 一克」这个错误命名，以及由命名带错的价格量级。

## 3. 单测修红（六条，全部是「把硬编码价改成规格表派生」）

| 文件 | 改动 |
| --- | --- |
| `crates/world-sim/src/systems/market_system.rs` | meal 账本价 `Money::new(50)` → `economy::spec(GoodId::MEAL).expect("meal").base`；新增 helper `fn base_price()`；工资测试 50/−50 → **15/−15**（100 单位 × 6 钱 = 600 成交、税 5% = 30、工资池 15） |
| `crates/world-sim/src/systems/market_system.rs` | `a_quote_never_moves_more_than_ten_percent_in_one_tick` 从 `spec.max × 2` 起，期望落到 `spec.max` |
| `crates/world-sim/src/economy.rs` | `a_fresh_ledger_takes_the_target_price_outright` 与 `the_rate_limit_composes_with_the_band` 改用 `spec.base` / `spec.min` / `spec.target_stock` |
| `crates/world-sim/tests/economy.rs` | `price_responds_to_stock`、`a_quote_never_jumps_more_than_ten_percent`、`the_tax_is_computed_from_the_settled_flows_and_paid_out_of_the_treasury`（100 × 6 = 600、工资池 15、8 人各取整 1 文 → 国库 992、`purse_total == 8`） |
| `crates/world-sim/src/systems/market_system.rs` | `tax_is_not_a_second_credit_to_the_treasury` 失败文本改成「100 units at the base price is 600 in sales; the tax of 30…」 |

## 4. 五类指纹重钉（逐条解释）

### 4.1 `kernel-vectors`：零变化

`cargo run --quiet -p kernel-vectors -- --check` → `kernel-vectors: OK (3642 bytes, 46 vectors)`。
本 job 没有改 entity kind、没有改 schema 号、没有改事件负载，所以 46 条向量一条都不动。

### 4.2 `world-golden`：只换 `world.dataset.content_hash`

`--check` 报 line 2 不一致（golden `b9c420dd…` vs actual `b09414e8…`）；`--write` 后 17,496 B / 234 向量，
`git diff --stat` = **1 file changed, 1 insertion(+), 1 deletion(-)**。理由：`assets/content/templates/goods.json` 的基准价与质量字段变了，内容包哈希自然变，而生成与物化的形状没变。

### 4.3 物化哈希

`crates/app-api/src/materialise.rs` 的 `REALISTIC_EARTH_SEED_ONE_STATE_HASH`：
`4ff6f84ca0e2ca16e7a3f72b8857ce5636851d2b8499010c1f6f7bd5e8f275ce` → **`6e00bb5702efcb74bedfae6b801160c96c0cbe1f6e56dcd80d5e498bf3b16e05`**。
理由：`WorldState.economy` 里的市场报价与目录都带基准价，基准价变了哈希必然变。

### 4.4 六对照组（`tests/population/baseline.json`）

**存活 / 出生 / 死亡逐位与 JOB-0098 相同**，只有 `state_hash` 全换、运输 `levy` 大跌：

| 对照组 | alive/births/deaths | levy 旧 → 新 | 新 state_hash |
| --- | --- | --- | --- |
| trade_off | 691 / 20 / 329 | 0 → 0 | `b41bd12233fd4841c9f16596669ef42424e31275d9fa651560a459430d07e3e2` |
| trade_on | 933 / 65 / 132 | 32,914 → **8,807** | `510e367ae12660b504ec7ec7b024f2f987dd6703ae0a11e59dd9c08173fefa75` |
| movement_on | 937 / 65 / 128 | 33,452 → **8,805** | `882eaad7199f64b7c94e68b380346dae83ec2a497b065b012bfc8b419e98a2d3` |
| world_live | 984 / 12 / 28 | 34,023 → **9,088** | `3224cd7dd032efed9d97b663e706c022aa432ab0e0c9ac0d0e03301123e3cdc1` |
| forage_only | 980 / 36 / 56 | 33,554 → **8,970** | `f5e49ef89a9ead908e8ef3674812d11f1fb5834dc514ea7cbc84d3e3a8a282a7` |
| nature_live | 867 / 75 / 208 | 33,777 → **9,021** | `a82a5f627f0bf6921d73f15aadac550b1dc336856afc352526ddd3bb5ed8047a` |

`burned` / `delivered` / `shipped` 与 `deaths_by_location` / `grain_by_location` **逐位未变**。
为什么计数器完全不动：贸易的 `levy` 是从国库抽的过路费，不是从居民口袋里抽的，所以它不影响任何人的饥饿与存活；
而市场税只按成交额的百分比算，食物便宜了成交额变小、税也变小，于是「税 → 工资」这条链上金额变小，但**工资池本来就常常不够发满，实际发放量由国库余额而非税率决定**，因此没有人因此饿死。
这条推理写在这里，是为了说明「计数器不动」不是没生效，而是这条链在这个世界里还没绷紧。

### 4.5 `money.rs` 增长天花板

| 项 | 值 |
| --- | --- |
| 本 job 实测（600 tick，类地 seed 3） | **4,011** |
| JOB-0091 后实测 | 18,807 |
| 故障态（同一笔交易记两次） | **112,767** |
| 新天花板 `GROWTH_CEILING_PER_600_TICKS` | **15,000**（比实测高约 3.7 倍、比故障态低约 7.5 倍） |
| 旧天花板 | 35,000 |

天花板跟着实测一起降，不是放宽：食物便宜了四分之三，抽税基按成交额算，于是同一批交易印出来的钱少到原来的五分之一。
天花板与故障态的倍数关系（1 : 7.5）比 JOB-0080 定的（1 : 7）还宽一点，仍然能在缺陷回来时立刻报警。

## 5. 门禁（全部实测 exit 0）

| 命令 | 读数 |
| --- | --- |
| `just verify` | **exit 0**：189 段 / **3,486 passed** / 0 failed / 9 ignored；`check-generated: OK`；`kernel-vectors: OK (3642 bytes, 46 vectors)`；`world-golden` 234 向量零 diff；contracts `Test Files 1 / Tests 27`；studio `79 文件 / 1,166`；python `689 passed in 19.55s`；`ui-class-check: OK (865 css classes, 743 jsx tokens, 0 orphans, 0 dead blocks)` |
| `cargo test -p world-sim` | lib **704 passed**；40 个集成段全 ok |
| `cargo test -p world-content` | **18 passed** |
| `cargo test -p app-api` | lib **243 passed** + 全部集成段（`state_view` **19 passed**） |
| `cd tests/population; cargo test --test baseline` | **8 passed**（六组 provenance 全 BIT-IDENTICAL） |
| `cd tests/population; cargo test --test money` | **1 passed** |
| `just test-population` | **exit 0**，`158.0 s wall`（baseline 8 / budget 3 / coverage 4 / money 1 / stages 2 / migration 2 / movement 1） |
| `just test-replay` | **exit 0**（`session_persistence` 16 + `worldctl golden` 4） |
| `just test-e2e-rebuild` | **exit 0**：`E2E SMOKE: PASS exe=studio-host.exe ready_in=0.66s … freshness=ok exit=0` |

## 6. 推断（没实测的部分）

- **推断**：食物再便宜一半也不会让人饿死。依据是 §4.4 的机制推理——市场税只作用于成交额，而工资池在当前国库水平下常常发不满，所以「税变小」不会减少实际发放。这条只在类地 seed 3 一个世界上验过。
- **推断**：`levy` 降到约四分之一是「成交额随单价下降」的直接结果，没有独立验证过「贸易量本身没变」——`shipped` 逐位未变已经支持这一点。

## 7. 未验证 / 剩余风险

- **未验证**：界面还没有任何一页显示每公斤价或每吨价（物资页排在 JOB-0107）。字段已在契约里，界面未接。
- **风险 1**：食物仍比现实贵 2–3 倍（谷 6 钱/公斤 vs 现实 2–3 元/公斤），但这已经与建材同量级（木 0.6 / 石 0.7 / 铁 14 钱每公斤），粮木石铁第一次能比。
- **风险 2**：货币最小单位仍是一钱，小地点一天工资池可能被取整成 0（8 人分 15 文，每人 1 文、余 7 文留国库）。这个尾巴记在 `docs/11` §13.1，等需要时单独做分币。
- **风险 3**：历史读数不可比——`state_hash` 全换、`levy` 从 32,914 降到 8,807、`money.rs` 天花板从 35,000 降到 15,000。JOB-0099 之前的所有读数都不能与本 job 之后直接相比。

## 8. 偏差

1. **货币分币（契约子目标 A）放弃**：内部金额 ×100 会把全仓金额字面量、上百条断言、快照与界面格式一起翻一遍，而它只让「最小单位更细」，不解决「价签不可比」；后者由「食物一件改一公斤」解决。代价（工资可能取整成 0）已记为风险 2。
2. **营养重排（契约子目标 C）不必做**：核对发现 `nutrition_bp` 本来就自洽（饥饿 600 基点/天、谷物 600 基点/公斤 = 一天一公斤），契约里「除以 1000」是基于「一份 = 一克」的命名误读。
3. **诊断修正**：动手前我先把「价值 = 克 × 每件价」改成按质量折算，编译通过后核对发现材料库存的单位本来就是「件」，乘法没有错——错的是食物那一边的「件 = 1 克」。于是回退了那次改动（三个文件 `git checkout`），改成先披露每吨价、把重标定做成独立 job。这次回退没有留下任何代码痕迹。
4. **阶段表重排**：原计划 0099 是田块与作物，现在 0099 是货币与食物、田块顺延到 0102。理由写在 `docs/12` §13：食物不修，「一公斤粮」与「一吨石」始终不在同一把尺子上，田块与畜群产出的价值也算不清。

## 9. 复核命令

```
cargo test -p world-sim
cargo test -p world-content
cargo test -p app-api
cargo run --quiet -p kernel-vectors -- --check
cargo run --quiet -p world-golden -- --check
cd tests/population; cargo test --test baseline
cd tests/population; cargo test --test money
just verify
just test-population
just test-replay
just test-e2e-rebuild
```

## 10. 绑定

`3e1d0cf`（19 个文件，+429 / −259（19 files changed, 429 insertions(+), 259 deletions(-)））
