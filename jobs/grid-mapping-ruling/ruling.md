# 144 格归账口径裁决：跨尺度复用的判定规则

status: ready

只读裁决。未修改 `docs/15-144-grid-audit.csv`，未运行 cargo / just / 测试。
唯一写入文件：本文件。

> **先更正任务前提。** 派单说"14 个缺里有 12 格是 S5 行星的 E6–E11"，实读不成立：S5 只有 **6** 个缺格（E6–E11）。12 是 `设计包 status=P × 缺` 这个交叉格的总数，另一半在 S2–S4。这个数字必须改，否则裁决会漏掉 6 格。详见 §1.4。

---

## 1. 口径

### 1.1 结论：判 D1，但理由不是"借用上层"

12 格全部落 `D1`。但**"该尺度借用上层实现 → D1"这个说法必须否决**，理由是它建立在一个被代码证伪的模型上。本裁决采用的是：

> **一个格判定的对象是"设计包在该 (尺度, 系统) 上要求的物理量"，D 级是本仓对该批物理量提供的最强证据。跨尺度复用合法，当且仅当设计卡要求的那批物理量在本仓真实存在；否则该格是"已设计、未实现"，仍记 D1，但 gap 必须写明缺的是该尺度特有理量。**

判据三步，可机械执行：

1. 读 `docs/design/world-engine-20261124/设计卡片.csv` 该格的 `state_fields` / `params`；
2. 在本仓找同一批量（不是找"相邻尺度有没有类似的东西"，是找**同一批量名**）；
3. 找到 → 该格被实现覆盖，按证据强度判 D1 或 D2；找不到 → 判 D1，gap 写"缺该尺度特有理量"。

`缺` 在任何情况下都不进 `project_level` 列（`docs/14` §5.1）。

### 1.2 为什么"借用上层"这个模型是错的

代码事实三条，任一条都足以否决：

| 事实 | 证据 |
|---|---|
| `WorldState` 没有尺度维度 | `crates/world-sim/src/state.rs:149` 12 个字段，`physical.primary_planet: Option<EntityId>`（`state.rs:282`）是**单行星**；`regions` / `locations`（`state.rs:284-286`）是平面集合，`Region` 只有 `x, y`（`state.rs:307,309`），无 `scale` 字段 |
| 系统描述符没有尺度开关 | `crates/world-domain/src/stage.rs:129` `SystemMetaDescriptor` 七个字段：`id, stage, reads, writes, cadence, version, parallel_safe` —— 没有 scale/LOD |
| 47 个系统全部固定在 9 个 stage 上 | `docs/agent-map.md` §3/§4：38 个挤在 `ResolveDomains`，无一携带尺度参数 |

S6/S7 不是 S5 的"上层"，S5 也不调用 S6/S7。二者是**同一份状态、同一批系统的两种粒度读法**。把它写成"借用"，会把一个"表内自相矛盾"的问题误诊成"层间依赖"问题，从而给出错误的修法（去补一条 S5→S6 的调用），而真正该补的是**行星级聚合口径**。

### 1.3 为什么"判缺"不行（三条硬理由）

1. **值域违规**：`docs/14-execution-spec-v2.md:149` 把 `project_level` 锁死为 `N/A / D1 / D2 / D3`，并明文写"不能把 `缺` 塞进等级列"。原表 14 行 `缺` 本身就不合规程，与语义判断无关。
2. **"缺设计"不成立**：`设计卡片.csv` 恰好 100 行，与 `设计矩阵.csv` 的 100 个非 N/A 格**一一双射**（实测：非 N/A 无卡片 0 格，N/A 有卡片 0 格）。S5/E6–E11 六张卡片 `params` 列齐全（智能体 100–10,000；人口 10^3–10^7；企业 10–10^5；水 50–500 L/人/天；税率 5–50%；信任 0–1），`boundary`/`acceptance`/`failure` 三列也齐全 → 设计侧已到 D2。
3. **与代码事实冲突**：现表在 S6/E6、S6/E8、S7/E6、S7/E8 判 D2，用的是 `cognition.rs:225` / `market_system.rs:80`；同一批文件在 S5 被判"行星尺度没有社会/经济实现"。同一份代码不能既是 D2 又是"没有实现"。

### 1.4 两种缺格必须分开写 gap

12 格虽然都落 D1，成因完全不同，**gap 混写就是这张表失去诊断力的真正原因**：

| 类型 | 判别 | 格 | 正确 gap 措辞 |
|---|---|---|---|
| **A 类：实现已在，缺的是该尺度的聚合口径** | 设计卡要求的量在 world-sim 存在，只是没有按行星/世界层聚合 | S5/E6–E11（6 格） | "无行星级聚合口径" + 该系统的具体缺口 |
| **B 类：该尺度特有理量零实现** | 设计卡要求的量名全仓零命中，相邻尺度的量不能顶替 | S2/E5、S3/E3、S3/E5、S4/E3、S4/E4、S4/E5（6 格） | "缺该尺度特有理量，不可由相邻尺度顶替" |

B 类的实测零命中（`crates` 全仓 grep）：`power_spectrum` 0、`primordial` 0、`density_field` 0、`solar_wind` 0、`radiation_belt` 0、`space_weather` 0、`core_mass` 0。`accretion` 2 处全在 `geology.rs:52,54` 的注释里，不是实现。

A 类的实测存在（world-sim 侧）：`society::population_total`（`society.rs:419`）、`market_system`、`production_system`、`logistics_system`、`law_system`、`information_system` 等，全部写在 `WorldState` 那颗唯一行星上。

**这条区分是本裁决的核心产出**：没有它，"12 格都判 D1"就退化成"把麻烦统一改成 D1"，反而掩盖了 B 类真的什么都没有。

### 1.5 反方向的边界：有代码 ≠ 该格成立

`docs/15-144-grid-audit.csv` 里 S0/S1/S2/S3/S4 的 E17 都是 `N/A`，但 `crates/agent-runtime/src/lib.rs:70` 的 capability ACL 是全尺度通用的代码。按"借用"口径这 5 格都该判 D1。

裁决：**不判**。设计包在该格写 N/A（该尺度不需要这个系统），`docs/14` §5.2 允许"设计包该格是 N/A"直接作为 `project_level = N/A`。这说明"有代码"是 D 级的必要不充分条件，"借用"作为通用规则会把 N/A 格误升。

---

## 2. 12 格逐格建议值

### 2.1 A 类：S5 行星 × E6–E11（6 格）

| 格 | 原判 | 建议 | 依据（实现位置） |
|---|---|---|---|
| S5/E6 生命/感知/认知 | 缺 | **D1** | `cognition_system`(id 15, DecideLocal)、`contact_system`(5, Sense)、`needs_system`(2)、`life_cycle_system`(22)；gap 写"无行星级聚合口径；认知链只有个体级 Memory" |
| S5/E7 社会/人口/健康 | 缺 | **D1** | `population_system`(11)、`aging_system`(46)、`occupation_system`(44)、`relief_system`(50)；`society.rs:419 population_total` 已是世界口径入口；gap 写"有 population_total，无行星层年龄/健康/迁移统计" |
| S5/E8 经济/技术 | 缺 | **D1** | `market_system`(10)、`production_system`(8)、`consumption_system`(9)、`trade_system`(17)、`technology_system`(13)；gap 写"无行星层产出/贸易总额" |
| S5/E9 基础设施/能源/物流 | 缺 | **D1** | `logistics_system`(49)、`maintenance_system`(45)、`construction_system`(39)、`industry_system`(37)；gap 与 S6/E9 同源："无供水/排水/电力网容量与压力" |
| S5/E10 制度/治理/冲突 | 缺 | **D1** | `law_system`(20)、`bureaucracy_system`(28)、`faction_system`(12)、`war_system`(31)、`diplomacy_system`(29) |
| S5/E11 信息/文化/叙事 | 缺 | **D1** | `information_system`(21)、`culture_system`(24)、`religion_system`(25)、`customs_system`(26)、`narrative_system`(6)、`chronicle_system`(16) |

`design_status`（设计包状态列）保持 `P` 不动，它描述设计包，本来就是对的。

### 2.2 B 类：S2–S4 相邻尺度 × E3/E4/E5（6 格）

| 格 | 原判 | 建议 | 设计卡要求的量 | 本仓现状 |
|---|---|---|---|---|
| S2/E5 星系·生态/演化 | 缺 | **D1** | `habitability_index, metallicity, radiation, planet_prob` | 全无。行星级 `habitable_zone`（`celestial.rs:97`）是行星系统的量，设计卡明写"不声称有生命；只给概率"，不能顶替星系级宜居性分布 |
| S3/E3 恒星·气候/水文 | 缺 | **D1** | `stellar_flux, wind, flare_rate, uv` | 只有 `Star.flares: bool`（`celestial.rs:122`）与 `luminosity`（`celestial.rs:116`）；`climate.rs` 的 `insolation`（`climate.rs:69,704`）是**纬度几何**公式，不与恒星光度耦合 |
| S3/E5 恒星·生态/演化 | 缺 | **D1** | `habitable_zone, uv, planet_flux, volatile` | 部分命中：`habitable_zone` 有实现与金样测试（`tests/celestial.rs:30 realistic_earth_system_is_pinned`），`uv/planet_flux/volatile` 无。**该格证据强于其余 11 格，是否够 D2 应单独复核，不得随本批批量升** |
| S4/E3 行星系统·气候/水文 | 缺 | **D1** | `space_weather, radiation_belt, solar_wind` | 三者全仓零命中 |
| S4/E4 行星系统·地质/地貌 | 缺 | **D1** | `accretion_rate, impact_rate, core_mass` | 零实现；`geology.rs:52,54` 的 `accretion` 是注释 |
| S4/E5 行星系统·生态/演化 | 缺 | **D1** | `volatile_inventory, magnetic_field` | `celestial.rs` 有大气成分与气压校验（`celestial.rs:271` 一带），无挥发分清单与磁场量 |

### 2.3 第 13、14 格

S1/E1、S1/E2（大尺度结构 × 空间 / 物质能量）也写着 `缺`，但设计包标的是 `D`（最小设计）——`status_code` 与 `d_level` 在同一行自相矛盾，性质比 12 格更严重。同判 **D1**：设计卡有状态/过程/输出/边界/失败（`S1/E1` 盒子 100–1,000 Mpc + 晕表；`S1/E2` 初始功率谱→引力演化→质量函数），代码侧零实现。

---

## 3. 对整张表的影响

### 3.1 归账前后

| 分布 | D1 | D2 | D3 | 缺 | N/A | 合计 |
|---|---:|---:|---:|---:|---:|---:|
| 归账前（任务描述的基线） | 62 | 24 | 0 | 14 | 44 | 144 |
| 归账后（14 格全落 D1） | **76** | 24 | 0 | **0** | 44 | 144 |

交叉表随之从 `P×D1 = 24` 变为 `P×D1 = 36`，其余不变：

```
D×D1 40   D×D2 20   P×D1 36   P×D2 4   N/A×N/A 44   = 144
```

设计包侧的 60 D / 40 P 与表侧自洽（40+20=60，36+4=40），不再有"设计包标了 D/P、CSV 判缺"的行。

每尺度（归账后）：S5 从 `D1 10 / D2 2 / 缺 6` 变成 `D1 16 / D2 2`，18 格全部有合法等级。

> **实测现状（本次核对的磁盘状态）**：`docs/15-144-grid-audit.csv` 已于 2026-11-25T18:14 被重做为 v2 列结构（`cell_id` 等 15 列，对齐 `docs/14` §5.1），当前分布实测为 `D1 76 / D2 24 / N/A 44`，`缺` 已归零，14 格的具体取值与本裁决一致。本裁决因此不是"待执行的改法"，而是**给已经发生的归账补一条可复核的理由**，并补上 §1.4 那条 v2 尚未区分的 A/B 类 gap。

### 3.2 表会不会因此失去诊断力

不会，但**前提是 §1.4 的 A/B 分类必须落实到 gap 列**。诊断力来自 `gap` 与 `next_batch` 两列，不来自等级列：

- `缺` 归零后，等级列统一表示"已设计，实现到哪一档"，读者不再需要在两种语义间猜；
- B 类 6 格的真实状况（该尺度特有理量零实现）由"缺该尺度特有理量，不可由相邻尺度顶替"这句话承担；
- A 类 6 格由"无行星级聚合口径"承担。

反过来，如果只把 14 个 `缺` 改成 `D1` 而不改 gap，**那才真的失去诊断力**——表会变成 76 个同质的 D1。这条是本裁决最重要的执行约束。

### 3.3 对下游数字的影响

凡引用"14 个缺格"的地方（派单说明、`HANDOVER.md`、`docs/13` R 表）需同步改；"62 D1"同样要改成 76。只改一处会留下第二处口径冲突。

---

## 4. 边界情况

1. **S3/E5 是唯一的"部分命中"格**（`habitable_zone` 有实现+金样），证据强于其余 11 格，但不足以单独升 D2（D2 要参数+失败路径+单测，不只是几何）。建议单列进下一个复核批次，不要混在本批。
2. **S0/S1/S2/S3/S4 × E17 的 N/A 必须保留**，尽管 `agent-runtime` 的 ACL 代码在。这是本裁决的证伪用例：若按"借用"通用规则，这 5 格会被误升 D1。
3. **E13/E14/E15/E16 在 8 个尺度共享完全相同的 code_evidence**（实测：`E13` 全 8 行都是 `tick.rs:60;snapshot.rs:101;determinism.rs:12`，`E16` 全 8 行都是 `config.rs:40`），现表已按 D2/D1 判。这是"同一实现覆盖多尺度"在表里的**既有先例**：本裁决不是新发明，而是把已有做法推广到 E6–E11。这也说明"跨尺度复用"本身不是问题，**只有在该尺度另有特有理量时才不能复用**。
4. **第 13、14 格**：S1/E1、S1/E2 的 `status_code=D` 而 `d_level=缺`，是同一行内部矛盾，需要比 12 格更早修。
5. **不在本次范围但同源的口径问题**：`设计矩阵.csv` 的 `note` 列对 S5 没有任何逐格信息（全表只有 6 个唯一 note 值：1 个图例 + S0/S1/S2/S3/S4 各一条整体理由；S5 的 18 行全是图例文本）。因此"读 note 列判断 P 的含义"这条路走不通——P 的定义要去 `世界引擎-设计交接.md:40-45`（P = 有参数范围、校准或验收参照、敏感度、失败案例），逐格意图要去 `设计卡片.csv`。

---

## 5. 一句话口径

> **判 D1，不是因为从上层借到了东西，而是因为同一份 `WorldState` 实现本来就覆盖该行星；gap 列负责区分"缺聚合口径"与"缺该尺度特有理量"这两种完全不同的处境。**
