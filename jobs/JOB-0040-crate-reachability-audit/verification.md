# JOB-0040 组件可达性审计

| 项 | 值 |
|---|---|
| 施工单元 | 主理人（无子单元） |
| 仓库 | `D:\WorldCreation` |
| 审计提交 | `520a0be` |
| 判定 | **audit only**（不改代码，只把「写了但没人用」的位置钉死） |
| 关联 | `docs/09` OPEN-22、`docs/04` §9.1 |

## 1. 为什么要做这个审计

`docs/06` 的 §1.1 有 79 条能力、71 条标「部分」。判「部分」的时候，我一直在写「这个库还没有调用者」。
但这句话此前靠印象，没有一个可复算的口径。2026-11-17 我一连落了四个只含库、不含接线的 job
（`mystic`、`life`/`underworld`/`culture`、`chronicle`/`group_chat`/`copilot`/`satisfaction`、`scene`），
如果再靠印象记账，下一步就会把「测试通过」当成「产品可用」。

所以这份审计只回答一个问题：**对于一个 crate 或模块，产品路径（`app-api`、Tauri 宿主、`worldctl`、Studio 前端）
到底有没有真的构造或读取它。**

## 2. 方法（两条独立证据，口径写死）

脚本：`.tmp/crate-reachability.py`、`.tmp/surface-audit.py`（不进仓库，可复跑；被 `.gitignore` 的 `/.tmp` 覆盖）。

1. **声明边**：扫所有 `Cargo.toml` 里 `x = { path = "..." }` 形式的依赖，得到「谁声明依赖谁」。
2. **使用边**：扫 `crates/*/src`、`crates/*/tests`、`tools/*/src`、`apps/*/src-tauri/src`、`tests/*/src`、`tests/*/tests`
   的 `.rs`，在**不属于该 crate 自己目录**的文件里找 `crate_name::` 字面量。
3. **能力面**：对 23 条新近交付的能力，用它们**真正的类型/函数名**（例如 `Cultivation`、`TradeSystem`、
   `create_character_card`）在 111 个产品面文件里找调用点，并排除 `mod x;` / `use x::...;`
   这类只声明不使用的行——否则 `pub mod mystic;` 这一行本身就会被算成「有人用」。

口径的局限我写在前面：这是**文本近似**，看不到运行期拼名、宏展开、重新导出后再用的间接路径。
所以「零引用」是**强证据**（没有任何一行源码提过它），而「有引用」只是必要条件，不等于真的被调用。
这与 `docs/04` §9.1 对 `boundary-check` 的定性一致。

## 3. 结果：26 个 crate

```
crate                 kind   dependents                                              users  verdict
agent-runtime         lib    -                                                           0  UNREACHABLE LIBRARY
app-api               lib    contracts-gen, packaging-harness, studio-host, worldctl    1  reachable
boundary-check        bin    -                                                           0  entry point
contracts-gen         bin    -                                                           0  entry point
fate-engine           lib    app-api                                                     2  reachable
fault-harness         bin    -                                                           0  entry point
kernel-vectors        bin    -                                                           0  entry point
mcp-client            bin    agent-runtime                                               2  reachable
model-client          lib    agent-runtime, app-api, model-probe, packaging-harness,
                              world-ai                                                   15  reachable
model-probe           bin    -                                                           0  entry point
new-system            bin    -                                                           0  entry point
packaging-harness     bin    -                                                           0  entry point
perf-baseline         bin    -                                                           0  entry point
population-baseline   lib    -                                                           0  UNREACHABLE LIBRARY
process-guard         bin    mcp-client, model-client                                    3  reachable
studio-host           bin    -                                                           0  entry point
world-ai              lib    app-api                                                     6  reachable
world-content         lib    world-gen, world-golden                                    14  reachable
world-domain          lib    agent-runtime, app-api, fate-engine, fault-harness,
                              kernel-vectors, perf-baseline, world-ai, world-content,
                              world-gen, world-golden, world-sim, world-store, worldctl 162  reachable
world-gen             lib    app-api, perf-baseline, world-golden, worldctl              9  reachable
world-golden          bin    -                                                           0  entry point
world-math            lib    kernel-vectors, world-ai, world-gen, world-sim              7  reachable
world-rng             lib    kernel-vectors, world-ai, world-gen, world-golden,
                              world-sim                                                 23  reachable
world-sim             lib    app-api, fault-harness, perf-baseline, worldctl            30  reachable
world-store           lib    app-api, fault-harness, kernel-vectors, packaging-harness,
                              perf-baseline, world-sim, worldctl                        27  reachable
worldctl              bin    population-baseline                                        3  reachable
```

两条 `UNREACHABLE LIBRARY`：

- **`agent-runtime`**：29 个源文件、23 个测试文件、`cargo test -p agent-runtime --all-targets` **468 passed**，
  却没有任何 `Cargo.toml` 依赖它，也没有任何 `crates/`/`apps/`/`tools/` 的源码引用它。
  唯一出现 `agent_runtime` 字面的外部文件是 `tools/dev/boundary-check/src/{checks,rules,selftest}.rs`
  与 `tools/dev/boundary-check/tests/cli.rs`——那是文本扫描器在提这个模块名，不是调用。
  `docs/dependency-rules.json` 里 `app-api` 的 `allowed_dependencies` **已经包含 `agent-runtime`**，
  所以接线不需要改规则；缺的是那一行依赖与一个真入口。
- **`population-baseline`**（`tests/population/`）：它是人口门禁的库，被同目录的集成测试与
  `just test-population` 使用，天生不需要其他 crate 依赖。这条**不是缺陷**，列出来是为了不让
  「零依赖者」这条判据被误读成一概有问题。

`mcp-client` 被判成 `bin`（它有 `src/bin/fake_mcp_server.rs` 这个测试 fixture），所以走的是
「被 `agent-runtime` 依赖 → reachable」这条路。它的**产品可达性仍为零**，因为整条链的根
（`agent-runtime`）是断的——这是本审计最要紧的一条：**依赖图上的 reachable 不等于产品可达**。

## 4. 结果：23 条能力对 111 个产品面文件

| 能力 | 产品面引用 | 结论 |
|---|---|---|
| 角色卡 `create_character_card`/`export_world_card`/`export_character_card` | 7 | 有界面（`CardsPanel.tsx`）与宿命令 |
| 诊断 `export_diagnostics`/`diagnostics_report` | 8 | 有界面（诊断面板）与宿命令 |
| 叙事旁路 `narrative_query`/`NarrativeBatch` | 9 | 有界面（`NarrativePanel.tsx`）与宿命令 |
| model 下载 `fetch_model`/`FetchOutcome`/`decide_update` | 0 | 库+测试齐备，**零调用点** |
| MCP `McpClient`/`ServerSpec`/`McpPolicy` | 0 | 经 `agent-runtime` 一层，而根是断的 |
| 剧本 `SceneScript`/`SceneGate` | 0 | 同上 |
| 编年 `ChronicleBook`/`ChronicleEntry` | 0 | 同上 |
| 群聊 `GroupChat`/`GroupMessage` | 0 | 同上 |
| Copilot `CopilotPlan`/`CopilotSource` | 0 | 同上 |
| 满意度 `SatisfactionSurvey`/`mean_milli_rating` | 0 | 同上 |
| 导入 `ImportPlan`/`ImportOutcome` | 0 | 同上 |
| 会话流式 `ChatStream`/`ChatTurn` | 0 | 同上 |
| 玄幻层 `Cultivation`/`KarmaLedger`/`BacklashRule` | 0 | 只有单元测试 |
| 生老病死 `LifeCycle`/`EducationLadder` | 0 | 事实进了 `Narrative`，但没有专门的读模型 |
| 地下社会 `FreedomState`/`UnderworldSystem` | 0 | 同上 |
| 文化建筑 `CultureSystem`/`CultureWork` | 0 | 同上 |
| 法律 `LawSystem`/`Verdict` | 0 | 判决事实进了事件流，没有专门用例 |
| 信息传播 `InformationSystem` | 0 | 同上 |
| 心智 `CognitionSystem`/`decide_intent` | 0 | 经 `world-sim::default_registry` 间接生效 |
| 自然层 `NatureWorldSystem`/`NatureLifeSystem` | 0 | 同上 |
| 跨区贸易 `TradeSystem` | 0 | 同上 |
| `process-guard` `ProcessGuard` | 0 | 只在 `model-client` 内部用，而 `model-client` 的 spawn 无调用者 |
| 审批 `Approval` | 0 | 库有，界面无 |

**12 条 `world-sim` 系统显示「零产品面引用」，但这不等于它们没生效**：它们由
`world_sim::default_registry()` 装入，而 `app-api/src/catalog.rs:219`、`app-api/src/export/import.rs:288`
都调了它，所以它们**在每个被推进的 tick 里都在跑**。这类要单独判：审计脚本按名字找不到它们，
是因为调用点写的是 `world_sim::default_registry()` 而不是逐个系统名。
这正是本审计第 2 条局限的实例——我把它写在这里，而不是让读者以为那 12 条是死的。

真正「写了但世界上没有任何一行代码用它」的是：`fetch`、整条 `agent-runtime` 链（MCP/剧本/编年/群聊/Copilot/满意度/导入/会话流式），
以及 `process-guard` 的产品侧（`model-client` 的 `spawn` 依然零调用者，JOB-0015 就记过）。

## 5. 我因此改的两处记账

1. `docs/09` 新增 **OPEN-22**：Agent Runtime 怎么接进产品路径没定，默认方向是 `app-api` 依赖它并建窄接口，
   不由 UI 直接驱动；这决定 `agent.sqlite` 的 `database-ownership` 归属。
2. 已把这条事实发给正在做 JOB-0037 的单元 `u-agent-ui`，并明确：要接就必须先在
   `crates/app-api/Cargo.toml` 加依赖并建真入口；若 `agent-runtime` 公开 API 不足以驱动一次真实 run，
   写成阻塞项而不是在 app-api 里重造一套。

## 6. 未验证

- 文本扫描看不到宏展开、`Box<dyn Trait>` 的动态分派、运行期拼名。
- 没有做 `cargo tree` 层面的验证（`path` 依赖已足够，但 workspace 默认成员可能引入隐式边）。
- 「产品面 111 个文件」这个分母是我自己划的（`app-api` src+tests、宿主 src、Studio src、`tools/*/src`），
  不含 `packages/contracts`（生成物）与 `services/training`（Python，另一种契约）。
- 没有检查 `agent-runtime` 是否在打包产物里被 tree-shake 掉——它是 workspace 成员，`cargo build --workspace`
  会编译它，但宿主二进制不会链接它。

## 7. 结论

`agent-runtime` 的 468 条测试证明的是**它自己成立**，不证明**世界用得上它**。在这条链接上之前，
CAP-096/102/103/104/105/107/119 的产品可达性都是 0，`docs/06` 里它们只能维持「部分」或「未交付」。
