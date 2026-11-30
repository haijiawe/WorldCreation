# R55 窗口事实改用折叠历史：R51/R52 的长跑失忆修复（r55-folded-window-facts）

## 1. 身份与状态

- job_id：`r55-folded-window-facts`
- 状态：passed
- owner：dev-agent
- 开始日期：2026-11-30
- 依赖 job / 外部决策：R51（`PolitySystem` 年窗）、R52（`OpinionSystem` 日死亡窗与年传言窗）、R44/R30（`Narrative.history` 归档镜像）；无外部决策
- 是否可与其他 job 并行：no；本批改 `world-sim` 的两个日频系统，与任何碰 `PolitySystem` / `OpinionSystem` 的批次冲突
- 并行时不会触碰的其他 owned paths：—

## 2. 目标

`PolitySystem` 的“最近一个世界年有没有危机”与 `OpinionSystem` 的“最近一个世界日死了几个人 / 最近一个世界年有没有传言四起”，不再只看 `Narrative.events` 的活日志，而是读 `Narrative.folded_events_since`：分块保存把旧事实折进 `narrative-archive.bin` 之后，两个系统仍然记得它们，不会在同一窗口里重复写危机或传言四起，也不会把归档里的死亡当成零。

### 对应 capability

- `CAP-128`：政治合法性、税收遵从与动荡 v1（既有）
- `CAP-129`：舆论、审查与信息失真 v1（既有）

### 非目标

- 不新增状态字段、不改 schema、不改快照格式、不加命令、不改 DTO/UI
- 不改 `average_trust` 的“按区域算术平均”口径；加权问题另记
- 不改 `Narrative.folded_events_since` 的线性过滤实现；性能另测
- 不改 R51/R52 的系数、阈值与事件载荷
- 不把“窗口事实可跨归档”说成新的 D 级；两格仍是 D2

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-sim/src/systems/polity_system.rs   （年窗改 folded_events_since + 失败测试）
crates/world-sim/src/systems/opinion_system.rs  （日死亡窗/年传言窗改 folded_events_since + 失败测试）
docs/13-world-engine-core-rewrite.md            （R55 小节）
docs/14-execution-spec-v2.md                    （基线补一句窗口事实口径）
docs/15-144-grid-audit.csv                      （只改 S6-E10/S6-E11 两行 gap 的“实时窗口”旧话）
docs/16-remaining-work-queue.md                 （R55 队列条）
AGENTS.md、README.md                            （追记 R55）
jobs/r55-folded-window-facts/**
```

### Forbidden paths（即使相关也不改）

```text
crates/world-sim/src/state.rs        （folded_events_since 已有，不改）
crates/world-sim/src/opinion.rs      （纯函数与系数）
crates/world-sim/src/politics/legitimacy.rs
crates/app-api/**、apps/studio/**    （无 UI/DTO 变更）
tests/population/baseline.json       （只有哈希变化才允许重钉）
docs/design/**                       （设计原件只读）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**no**
- 只改两个系统读取的事实范围；`Narrative.history` 已在 R44 进入内存镜像，且不参与快照/状态哈希。预期默认世界的 `state_hash` 不变；若变，必须先用证据解释，再决定是否重钉基线。

## 4. 输入与约束

- 必读文档：`docs/13` §R51/§R52、`docs/14` §5、`docs/16` §2、`jobs/r51-polity-v1/verification.md`、`jobs/r52-opinion-v1/verification.md`
- 相关 ADR：ADR-0004（核心重写）；无新 ADR
- 当前数据/快照版本：schema 38、`GeneratorVersion` 4、52 系统
- 不可违反的不变量：
  - `world-sim` 仍是唯一写者；只读事实，不写新状态
  - 窗口按 tick 闭区间下界：`event.tick >= cutoff` 算“窗口内”
  - 同一区域一个世界年至多一条 `polity.legitimacy_crisis` / `information.rumor_surge`
  - 全整数、无随机数、无 `HashMap` 遍历；`folded_events_since` 按序号升序
- 未决事项及采用的默认：无 OPEN；R52 曾把“实时窗口”列为未验证，本批直接修掉
- 安全能力：无模型、无网络、无文件；纯内核
- 禁止引入的依赖/技术：不新增 crate；不改 `Narrative` 结构

## 5. 设计摘要

- 模块与依赖边：`polity_system` / `opinion_system` → `Narrative::folded_events_since(Tick)`；不新增模块。
- 状态写者：不变。
- 新命令/事件/proposal：无。
- 失败与降级：空世界仍早退；没有 `history` 时 `folded_events_since` 退化为活日志，行为与旧路径一致。
- 性能规模与最坏输入：每日 O(历史窗口内事件数)；28 人一年约 8.7k 事件、1000 人 1,000 tick 约 5.8 万事件，日频扫描可接受；十年长跑另记未测量。
- 回滚方案：回滚本批提交即可，无迁移。

### 行为提取表

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `polity_system.rs::a_crisis_is_recent` 旧读 `narrative.events` | 分块保存后旧危机折进归档，年窗看不见，次日会重复写危机 | 改读 `folded_events_since(cutoff)`，归档里的危机仍压制新年窗内重复 | `a_crisis_in_the_archive_still_suppresses_the_next_one` |
| `opinion_system.rs::recent_deaths_by_region` 旧读 `narrative.events` | 归档里的昨日死亡被当成零，传言少算 | 改读 `folded_events_since(cutoff)`，按死亡者当前地点归区 | `a_death_in_the_archive_still_raises_rumor` |
| `opinion_system.rs::a_surge_is_recent` 旧读 `narrative.events` | 归档里的传言四起看不见，年窗内重复写事实 | 改读 `folded_events_since(cutoff)`，同区同种类仍压制 | `a_surge_in_the_archive_still_suppresses_the_next_one` |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：归档镜像里的危机/死亡/传言四起仍被年窗/日窗看见
- 边界/失败：窗口外的旧事实仍不算；别区/别种类仍不算
- 确定性/golden：默认 28 人一年与 1000 人 1,000 tick 的 `state_hash` 对照（预期不变）
- 回放/存档：至少一次分块保存后继续推进，确认窗口事实不丢
- 权限/安全：无
- UI/E2E：无
- 性能（如有）：记录 `just test-population` 秒数

### 验收命令（从仓库根运行）

```text
cargo test -p world-sim --lib polity_system
cargo test -p world-sim --lib opinion_system
cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
just test-population
cargo fmt --check
cargo clippy --workspace --all-targets --jobs 2 -- -D warnings
node jobs/grid-audit-v2/verify-grid-audit.mjs
```

每项必须记录真实退出码；不能只写“全绿”。

### 完成定义

- 三条失败测试在改实现前确实红过，改后绿。
- 默认世界哈希与 R52 基线逐位一致；若不一致，必须解释并重钉全部受影响基线。
- `verification.md` 已写实测/推断/未验证/偏差。
- 未完成项明确保留，不隐藏在注释/TODO。

## 7. 风险与恢复

- 主要风险：`folded_events_since` 每日线性扫描长历史，十年档可能变慢；本批只测 1,000 tick，十年性能未测
- 失败检测：定向测试、全量测试、六臂/一年哈希对照
- 回滚步骤：回滚本批提交；无状态迁移
- 备份/数据恢复：不涉及用户数据
- 需要人工确认的门：无

## 8. 交接

- 完成后：`PolitySystem` / `OpinionSystem` 的窗口读取口径统一为折叠历史；`jobs/r55-folded-window-facts/verification.md` 给出证据与未测项。
