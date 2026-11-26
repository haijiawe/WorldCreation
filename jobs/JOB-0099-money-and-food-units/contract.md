# JOB-0099 契约：食物按公斤（原计划的货币分币已放弃）

## 1. 身份与状态

| 字段 | 值 |
| --- | --- |
| job_id | JOB-0099 |
| 状态 | 已交付：第 0 步（目录披露质量与每吨价）与第 1 步（食物按公斤、价格真实化）都已落地 |
| owner | mobai |
| 开始日期 | 2026-11-22 |
| 依赖 job | JOB-0094（26 种货）、JOB-0095（目录进状态）、JOB-0098（质量量纲） |
| 可并行 | 否：改的是商品表、价格表与全部人口门禁 |
| 回滚点 | de6dac5（JOB-0098 绑定提交） |

## 2. 目标

用户的要求是「把他们往真实的做，我们按照真实世界的模样来」。做完 `docs/12-material-world-design.md` §13 的逐条审计之后，材料和建筑已经站得住（木 0.6 / 石 0.7 / 铁 14 钱每公斤；茅屋 2.5 t 木料），**只剩食物这一处是断的，而且断得比想象严重**：

- 一件食物 = 1 克，一个人一天只吃 2 克（`EAT_THRESHOLD = 2000` 基点、口粮 1000 基点/克）；
- 于是粮价 20 钱/克 = 20,000 钱/公斤，而石料 0.7 钱/公斤，**食物比石料贵 14,000 倍**（现实约 40 倍）；
- 两者互相自洽，所以只改一头都会崩：只改食量，一天吃饭要 20,000 钱；只改价格，抽税归零，六对照组的死亡曲线全变。

本 job 做一次重标定。**实施时修订了范围：子目标 A（货币分币）被放弃，理由见 §7 的偏差记录**。修订后的四个子目标：

- **子目标 A（原计划：货币分币）— 已放弃**。内部金额 ×100 会把全仓金额字面量、上百条断言、快照与界面格式一起翻一遍，而它只让「最小单位更细」，不解决「价签不可比」；后者由 B 解决。
- **子目标 B（食物按公斤）**：13 种食物的 `mass_kg_per_unit` 填 1，「一件」正名为「一公斤」。**库存、目标库存、产能、再生量的数值不变**——它们本来就按「一份」记，改的只是「一份 = 一克」这个错误命名。
- **子目标 C（营养）— 无需改**：核对发现 `nutrition_bp` 本来就自洽（饥饿 600 基点/天、谷物 600 基点/公斤 = 一天一公斤），原计划里「除以 1000」是基于命名误读。
- **子目标 D（比价落回现实）**：食物基准价按现实每公斤价重写（谷 6、口粮 12、馒头 18、猪肉 60、牛肉 90 等），价格带 min=base/2、max=base×10 与目标库存全部派生。
- **子目标 E（重钉）**：kernel-vectors、world-golden 234、物化哈希、六对照组与 `baseline.json` 每条 band、`money.rs` 增长天花板。

对应能力：CAP-042（市场与价格）、CAP-044（贸易）、CAP-040（资源流）。

**非目标**：不做建筑维护（JOB-0100）、不做年龄与寿命（JOB-0101）、不改交换与生产的人数规则、不改地块份额、不引入浮点（全程整数，最小单位是分）。

## 3. 范围与所有权

**Owned paths**

```
crates/world-sim/src/economy.rs
crates/world-sim/src/state.rs
crates/world-sim/src/systems/{market,consumption,trade,production,agriculture}_system.rs
crates/world-sim/src/material.rs
crates/world-content/src/model.rs
crates/world-content/src/pack.rs
crates/world-content/tests/embedded.rs
crates/app-api/src/materialise.rs
crates/app-api/src/state_view/economy.rs
assets/content/templates/goods.json
assets/content/templates/works.json
assets/content/templates/crops.json
assets/content/manifest.json
crates/world-domain/src/version.rs
crates/world-store/src/snapshot.rs
tests/kernel-vectors/golden/kernel-vectors.txt
tests/world-golden/golden/world-golden.txt
tests/population/baseline.json
tests/population/tests/money.rs
```

**Forbidden paths**

```
crates/world-store/src/archive.rs
crates/world-gen/src/pipeline.rs
packages/contracts/src/contract.test.ts
```

## 4. 输入与约束

- 必读：`docs/12-material-world-design.md` §13（审计表与重标定五步）、§14.3（什么该进模板）。
- 快照版本：`SchemaVersion::CURRENT = 13`；本 job 只改定义与计算，不改状态布局，**schema 不变**。
- 不变量：
  1. 金钱守恒：除了抽税与商行抽成，任何系统不得凭空造钱（OPEN-26 仍是唯一例外）。
  2. 食物守恒：吃掉的必须从账本扣，产出的必须有人有料。
  3. 确定性：同 seed 逐位相同；全程整数运算，不得出现浮点。
  4. 每 tick 成本有界：不得引入逐货逐市场的全扫。
  5. 可降级：没有市场的世界仍能靠采集活下去。

## 5. 行为提取（验收要看得到的具体行为）

| 行为 | 现在 | 本 job 之后 |
| --- | --- | --- |
| 一公斤谷物值多少钱 | 20,000 钱 | 2–3 钱，与石料同一量级 |
| 一个人一天吃多少 | 2 克 | 约 1 公斤 |
| 一天吃饭花多少 | 40 钱 | 约 2–5 钱 |
| 一件货的质量 | 食物无质量 | 食物 1 公斤/件 |
| 物资页的每吨价 | 食物显示 0（未知） | 食物显示真实每吨价 |
| 抽税基 | 克 × 每件价（食物恰好等价） | 公斤 × 每公斤价 |

## 6. 验收命令

```
cargo test -p world-sim
cargo test -p world-content
cargo test -p app-api
cargo run --quiet -p kernel-vectors -- --check
cargo run --quiet -p world-golden -- --check
just verify
just test-population
just test-replay
just test-e2e-rebuild
```

## 7. 交付物

- 代码与内容包改动（见 §3）。
- `jobs/JOB-0099-money-and-food-units/verification.md`：重钉前后逐条对照，含「旧读数不再可比」的说明。
- `docs/12` 的 §13 状态更新、`docs/09` 若产生新取舍则加 OPEN 条目、`docs/06` 的 CAP-042/CAP-044 行、`docs/11` 剩余工作、`docs/03` 两行、README 一节。

## 8. 风险与回滚

- **最大风险**：一次重标定同时改金样、六对照组与全部人口读数，任何一处漏改都会表现为「世界突然死一半人」。缓解：先只改定义与量纲（子目标 A–B）跑一次六对照组，确认存活曲线形状不变，再改价格与营养（C–D）。
- **视觉风险**：金额 ×100 后所有界面数字变长，`ui-class-check` 与快照测试要跟着改。
- 回滚点：`de6dac5`。回滚时必须同时回滚 `manifest.json` 的 `content_hash`，否则 `check-assets` 红。

## 9. 实施修订（2026-11-22，第 1 步落地时补记）

契约写定之后，实施时改了两处，理由都记在 verification.md §5：

1. **货币分币（子目标 A）放弃**：×100 的改动面远大于收益，而「价签不可比」由「一件是多少公斤」解决。代价是货币最小单位仍是一钱，小地点一天的工资池可能被取整成 0——这条作为剩余风险留在 docs/11 §13.1，等以后需要时再单独做。
2. **营养重排（子目标 C）不必做**：`nutrition_bp` 本来就自洽，原计划这一条是基于「一份 = 一克」的命名误读。

其余子目标按契约完成，包括四类金样与六对照组的整批重钉。
