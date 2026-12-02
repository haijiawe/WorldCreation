# 剩余设计盘点与执行队列（2026-12-02）

本文件只回答“还有多少没做、下一批从哪起”。格状态以 `docs/15-144-grid-audit.csv` 为准，OPEN 以 `docs/09-open-decisions.md` 为准；本文件不是设计权威。

**每条批次的五段读法**：**状态**（本表）→ **代码**（`crates/...`）→ **证据**（`jobs/<id>/verification.md`）→ **门禁**（`cargo test` / `just ...`）→ **剩余风险**（`docs/15` 的 `gap`）。本表只保留状态、目标与格；后三段不在这里复制第二份，统一看 `docs/13-world-engine-core-rewrite.md` 的对应 R 节和 `jobs/<id>/verification.md`。R25–R84 的旧长表与逐批细节已归档到 `docs/archive/16-queue-history.md`。

## 1. 总数

144 格里：

| 项目等级 | 数量 | 含义 |
|---|---:|---|
| D1 | 63 | 只有设计，没有代码/参数/失败路径/测试 |
| D2 | 36 | 有代码与测试，有真实世界与回放证据，但没有真实数据校准 |
| D3 | 1 | `S6-E3`：分布级回放 + 机制级可解释（R41） |
| N/A | 44 | 本产品明确不做，或跨尺度通用项不落到本项目 |

R84 后仍是 **D1 63 / D2 36 / D3 1 / N/A 44**。D1+D2 共 **99 格**（63 D1 + 36 D2）；世界层 4 格（`S6-E14`/`S7-E14`、`S6-E17`/`S7-E17`）已判终局，实际可继续 **95 格**。世界层 **36 格**（D3 1 / D2 29 / D1 6）里可推进 **31 格**（29 D2 + 2 E15）；宇宙层 **108 格**中 44 N/A、64 非 N/A（57 D1 + 7 D2）。

宇宙层 64 个非 N/A 格绝大多数是“有设计、没有产品路径”的天体/星系细节，是 backlog，不阻塞世界层主线；逐格终局见 `jobs/r58-universe-grid-ledger/universe-ledger.md` 与 `universe-ledger.csv`。

## 2. 世界层主线

### 2.1 已收口批次索引

| 批次 | 状态 | 目标 | 主要格 / OPEN |
|---|---|---|---|
| R25 | passed | 分年龄生育形状：保持 9‰/年总锚点，按 UN WPP 2024 瑞士 ASFR 选母亲 | S6-E7、S7-E7；OPEN-44 |
| R26 | passed | `Household` 实体 v1：户号、成员表、成立日 | S6-E7；OPEN-45 |
| R27 | passed | 婚姻、监护与继承 v1：配偶、孤儿监护、无遗嘱遗产顺序 | S6-E7、S7-E7；OPEN-45 |
| R28 | passed | `Region → City → Location` 三级与城市实体 | S6-E1、S7-E1；OPEN-46 |
| R29 | passed | 疾病与医疗 v1：免疫、分年龄 CFR、治疗位、孕产妇/婴儿死亡 | S6-E7、S7-E7；OPEN-44 |
| R30 | passed | 多年回放与档案上限：分块 replay、默认年性能 | S6-E13、S7-E13、S6-E15；OPEN-42/44/47 |
| R31 | 已收口（D2） | 玩家命令闭环：制度/治理、生产/贸易、命令与 Studio 交互 | S6-E10/E12、S7-E8/E10/E12；OPEN-48 |
| R33–R39 | passed | 公历、太阳时、城市时区、节气月相、天空条、天体、水文分布级回放 | S6-E0、S7-E0、S6-E3 |
| R40 | passed | 欠账清账：R12/R13 收口复核、`docs/14` 基线、六臂重钉 | — |
| R45 | passed | 千人与桌面端到端：1000 人一年、分块、WebView、故障恢复 | S6-E15、S7-E15 等 |
| R46 | passed | 跨子流域调水 v1：只补生活缺口、不补贴农业灌溉 | S7-E3 |
| R47 | passed | 文明法：婚姻与继承七字段、越界拒绝、改动留事实 | S7-E7 |
| R48–R50 | passed | 土壤侵蚀 15 档 / 种群三龄级与演替 / 内容包格式与规则集编译 | S6-E4、S7-E4、S6-E5、S7-E5、S6-E16、S7-E16 |
| R51–R52 | passed | 政治 v1（合法性/遵从/危机）/ 舆论与信息失真 v1 | S6-E10、S7-E10、S6-E11、S7-E11 |
| R53–R54 | passed | 世界层 C 类 6 格终局 / 台账卫生与 16 项审计 | S6-E14/E15/E17、S7-E14/E15/E17 |
| R55–R58 | passed | 折叠窗口、二分扫描、`S6-E7` 子格结构、宇宙层终局台账 | S6-E7、S0–S5 宇宙层 |
| R59–R62 | passed | Studio 命令日志、跨进程幂等、只读诊断、日志分段与保存原子性 | S6-E13、S7-E13；OPEN-48 |
| R63–R68 | passed | 原裁决与角色门禁、出生性别、CFR、多 seed、认证审计、审计失败回滚 | OPEN-48 剩余项；E7a/E7e |
| R69–R71 | completed | 人口年龄带与死因、期间暴露人年、8 seed × 10 年矩阵 | S6-E7a、S6-E7e |
| R72–R75 | passed | 死因×年龄交叉、默认 22 段死亡表、22 段细带 D3、E7e 健康账本 D3 | S6-E7a、S6-E7e |
| R76–R81 | passed | 地形派生、坡度 USLE、表土存量、水土保持、E4 审计、等高耕作 v1 | S6-E1、S7-E1、S6-E4、S7-E4 |
| R82–R84 | passed | OAT 敏感度：土壤侵蚀链、水文链、生态生产者链 | S6-E15、S7-E15；OPEN-49 |

**代码 / 证据 / 门禁 / 剩余风险**：R25–R84 的逐批代码位置、真实世界读数、回放、六臂、门禁和剩余风险已在 `docs/13` 的对应 R 节与 `jobs/<id>/verification.md` 里；本表不再重复。需要某一批的完整证据时，从 `docs/13` 的 R 号或 `jobs/` 的批目录进入。

### 2.2 下一批候选

- `OPEN-49` 的敏感度/不确定性仍是 D1：R82–R84 只交付了三条链的单参数 OAT 局部弹性，没有跨尺度误差传播、参数先验、置信区间、全局方差分解或不确定度报表；不要因为“有 sensitivity 工具”把 `S6-E15`/`S7-E15` 说成 D2。
- 29 个 D2 里挑一格深化，优先能补真实参照/回放而不是只加字段的格；先写 `jobs/r85-.../contract.md`，明确代码、证据、门禁、回滚和 `owned_paths`，不直接改 `WorldState`。
- `S6-E7a`/`S6-E7e` 只是子格 D3：E7a 只覆盖有暴露的 0–89 岁（90+ 未观测），E7e 只覆盖合计发病率/总 CFR/NMR 与可判定 65+ 档（MMR 未观测）；整格 `S6-E7` 仍 D2。
- 宇宙层 64 个非 N/A 格是 backlog；除非用户明确要做宇宙层内容，不把它们塞进世界层主线。

## 3. 明确不做 / 暂不做

- 44 格 N/A：以 `docs/15` 的 `project_level=N/A` 为准，不因为“看起来能补”就开工。
- 64 格宇宙层非 N/A 格：**57 D1 + 7 D2**（6 个 `E13` 运行/存档/网络 + `S5-E9` 行星水账），保持设计、不阻塞世界层；逐格终局见 `jobs/r58-universe-grid-ledger/universe-ledger.md` 与 `universe-ledger.csv`。
- 任何“只加字段/只加卡片/只加单测”的升级：不算完成；D2 必须有真实入口，D3 必须有参照与回放。

## 4. 当前基线（R84）

- `SchemaVersion=40`、`GeneratorVersion=4`、53 个出货系统、25 个 workspace 成员、15 个产品 crate。
- 全量 Rust：**208 段 / 4,241 passed / 0 failed / 9 ignored / 4 filtered**（R84，低并发参数见 `AGENTS.md` §4.1）。
- `just test-population`：**414.4 秒 / 8 passed**；六条 hash 与 R83 逐位相同、未重钉。
- 144 格：**D1 63 / D2 36 / D3 1 / N/A 44**；世界层 36 格 **D3 1 / D2 29 / D1 6**，可推进 31 格；宇宙层 108 格中 44 N/A、64 非 N/A（57 D1 + 7 D2）。
- 整格 D3 只有 `S6-E3`；`S6-E7` 整格仍 D2，只有 `E7a`/`E7e` 子格 D3。E4（`S6-E4`/`S7-E4`）整格无 D3 路径，保持 D2；E15 仍 D1。
- CAP 总数 **105**；产品能力状态表见 `docs/06-feature-matrix.md`，证据附录见 `docs/06-cap-evidence.md`。

## 5. 历史

- R25–R84 的旧长表、逐批出口判据与 R41–R84 的千字 bullet：`docs/archive/16-queue-history.md`（只读，不再更新）。
- 逐批设计、代码、证据与门禁：`docs/13-world-engine-core-rewrite.md` + `jobs/<id>/verification.md`。
- OPEN 取舍：`docs/09-open-decisions.md`；待办清单：`docs/11-open-work.md`。
