# Agent 地图（自动生成，勿手改）

> 由 just repo-map 生成，just check-repo-map 校验。手改必红。
> 用法：按 §1 找到你的任务类型 → 按 §2/§3 定位文件 → 按 §6 跑门禁。

> 真源：ALL_META（53 个系统）、Stage（9 个阶段，5 个有系统）、根 Cargo.toml、justfile、AGENTS.md §3。

## 1. 按任务路由

[//]: # (repo-map:routing:begin)
| 我要做什么 | 先读这几个 | 门禁 |
|---|---|---|
| 改某个**系统**的行为，或新增一个系统 | 系统文件按 §3 查 `crates/world-sim/src/systems/<system>.rs`；纯规则看它调用的 `crate::...` 模块：`economy.rs`/`society.rs`/`law.rs`/`life.rs` 是单文件，`nature/`/`politics/` 是目录；新增系统用 `just new-system world-sim <name> <stage>`，再把 `META` 加进 `systems/mod.rs::ALL_META` | `cargo test -p world-sim`；`just repo-map`；`just check-repo-map` |
| 新增或改**系统 id/顺序/读写/cadence** | `crates/world-sim/src/systems/mod.rs`（`ALL_META` 唯一真源）、`crates/world-sim/src/registry.rs`、`crates/world-sim/tests/registry_validation.rs` | `cargo test -p world-sim`；`just repo-map`；`just check-repo-map` |
| 改**世界状态字段或快照格式**（不可逆边界） | `crates/world-sim/src/state.rs`、`crates/world-store/src/snapshot.rs`、`crates/world-store/src/codec.rs`、`docs/10-performance-budgets-and-transport.md` | `just kernel-vectors`；`just world-golden`；`cargo test -p world-store` |
| 改 **tick / RNG / 确定性裁决** | `crates/world-domain/src/time.rs`、`crates/world-domain/src/stage.rs`、`crates/world-rng/src/lib.rs`、`crates/world-sim/src/tick.rs`、`crates/world-sim/tests/determinism.rs` | `cargo test -p world-sim --test determinism`；`just kernel-vectors` |
| 改**玩家命令 / 提案 / 裁决** | `crates/world-domain/src/command.rs`、`crates/world-sim/src/command.rs`、`crates/app-api/src/command.rs`、`apps/studio/src-tauri/src/lib.rs`、`tools/dev/worldctl/src/`、`crates/world-sim/tests/command*.rs` | `cargo test -p world-sim`；`just test-replay`；`just check-generated` |
| 改 **app-api 用例 / 查询 / 投影**，或 **Tauri/IPC 契约** | `crates/app-api/src/state_view/`、`crates/app-api/src/views/`、`crates/app-api/src/projection.rs`、`crates/app-api/src/api.rs`、`apps/studio/src-tauri/src/lib.rs`、`packages/contracts/src/generated/bindings.ts`（生成物，勿手改） | `cargo test -p app-api`；`just check-generated`；`just check-boundaries` |
| 改 **UI** | `packages/contracts/src/generated/bindings.ts`（只读）、`apps/studio/src/`、`docs/07-studio-ui-and-projection.md` | `pnpm -r lint`；`just check-ui-classes`；`just test-e2e` |
| 查**产品能力 / CAP 状态** | `docs/06-feature-matrix.md`（107 行紧凑表）、`docs/06-cap-evidence.md`（证据附录）、`docs/15-144-grid-audit.csv`/`docs/19-universe-grid-ledger.md`（D 级） | 无（文档；改后跑 `just check-doc-status`） |
| 改**存档 / 会话 / 崩溃恢复** | `crates/world-store/src/`、`crates/world-sim/src/session.rs`、`crates/world-sim/src/persist/`、`crates/world-sim/tests/session_persistence.rs` | `just test-replay`；`just test-fault-injection` |
| 改**模型调用 / AI / Agent 运行时** | `crates/model-client/`、`crates/world-ai/`、`crates/agent-runtime/`、`docs/08-security-capabilities.md` | `cargo test -p world-ai`；`just test-model-e2e` |
| 改**人口 / 经济数值并按数值验收** | `crates/world-sim/src/population.rs`、`crates/world-sim/src/economy.rs`、`tests/population/baseline.json` | `just test-population`；`just test-seed-scan` |
| 改**依赖方向或目录归属** | `docs/dependency-rules.json`、`tools/dev/boundary-check/src/`、`docs/02-directory-rules.md` | `just check-boundaries` |

查概念：先看 `crates/world-domain/src/lib.rs` 的 `pub use`，再进 `crates/world-sim/src/` 的同名文件或目录。仍不确定：本表 §1 → §2（哪个 crate）→ §3（哪个系统）→ §6（改了会破什么）；开工前把 `owned_paths` 写进当前 job 的 `contract.md`。
[//]: # (repo-map:routing:end)

## 2. Workspace 成员（25 个）

| crate | 一句话 | 依赖方向 |
|---|---|---|
| world-hydro | 10 km² 水文物理核心（docs/13 §7 R3） | world-domain |
| world-domain | 确定性内核的纯词汇表 | (无) |
| fate-engine | 纯函数命理内核（八字 + 紫微） | world-domain |
| world-content | 对 assets/content 下内容数据包的类型化访问 | world-domain |
| world-gen | 确定性的分层世界生成 | world-domain, world-rng, world-math, world-content |
| world-rng | 本项目的计数器型随机数生成器 | (无) |
| world-math | 跨平台逐位一致数学的唯一合法归处 | (无) |
| world-store | 快照容器、载荷编解码器，以及持久化的存档协议 | world-domain |
| world-sim | WorldCreation 世界的确定性模拟内核 | world-domain, world-rng, world-math, world-store, world-hydro, fate-engine |
| model-client | 通往语言模型的唯一一道门 | process-guard |
| process-guard | 一棵活不过其创建者的子进程树 | (无) |
| world-ai | 把模型的回复变成一份世界「可以接受也可以拒绝」的 proposal | world-domain, world-rng, model-client |
| agent-runtime | 一个世界的 agent 边界 | world-domain, model-client, mcp-client |
| mcp-client | 基于 stdio 的 Model Context Protocol 客户端，以及隔离它所对话的那台服务器的启动器 | process-guard |
| app-api | WorldCreation Studio 的应用层 API | world-domain, world-content, world-sim, world-gen, world-store, world-ai, model-client, fate-engine, agent-runtime |
| boundary-check | Architecture boundary checker for the WorldCreation cargo workspace | (无) |
| contracts-gen | generate the TypeScript wire contract from the Rust DTOs | app-api |
| new-system | scaffold a deterministic simulation System skeleton | (无) |
| worldctl | drive a real world through the real kernel, without Tauri | world-domain, world-gen, world-sim, world-store, app-api |
| model-probe | how long does one proposal actually take on this machine? | model-client |
| repo-map | 生成给 AI agent 用的仓库地图（docs/agent-map.md） | world-domain, world-sim |
| kernel-vectors | Cross-crate determinism harness | world-domain, world-rng, world-math, world-store |
| world-golden | The committed golden for the bytes world-gen puts on disk | world-gen, world-domain, world-content, world-rng |
| perf-baseline | the C1 performance recorder for the simulation slice | world-domain, world-gen, world-sim, world-store |
| fault-harness | the crash-injection harness for the WorldCreation save path | world-domain, world-sim, world-store |

## 3. 出货系统（53 个）

| id | 系统 | 文件 | stage | cadence | 读 | 写 |
|---|---|---|---|---|---|---|
| 18 | nature_world_system | crates/world-sim/src/systems/nature_world_system.rs | DerivePhysical | 每tick | meta,physical,ecology,narrative | physical,ecology,narrative |
| 51 | hydrology_system | crates/world-sim/src/systems/hydrology_system.rs | DerivePhysical | 每tick | meta,physical | physical |
| 5 | contact_system | crates/world-sim/src/systems/contact_system.rs | Sense | 每tick | society | narrative |
| 3 | movement_system | crates/world-sim/src/systems/movement_system.rs | DecideLocal | 每tick | physical,society,narrative | society,narrative |
| 15 | cognition_system | crates/world-sim/src/systems/cognition_system.rs | DecideLocal | 每tick | physical,society,economy,narrative | society,narrative |
| 44 | occupation_system | crates/world-sim/src/systems/occupation_system.rs | DecideLocal | 每24tick | physical,society,material,economy,narrative | society |
| 46 | aging_system | crates/world-sim/src/systems/aging_system.rs | DecideLocal | 每24tick | society,economy,narrative | society,economy,polity,narrative |
| 2 | needs_system | crates/world-sim/src/systems/needs_system.rs | ResolveDomains | 每tick | society | society,narrative |
| 4 | resource_system | crates/world-sim/src/systems/resource_system.rs | ResolveDomains | 每6tick | physical,society | physical,society |
| 7 | agriculture_system | crates/world-sim/src/systems/agriculture_system.rs | ResolveDomains | 每12tick | physical,ecology,meta | economy |
| 8 | production_system | crates/world-sim/src/systems/production_system.rs | ResolveDomains | 每12tick | economy,society,narrative | economy |
| 9 | consumption_system | crates/world-sim/src/systems/consumption_system.rs | ResolveDomains | 每tick | economy,society,material | economy,society,polity,material |
| 10 | market_system | crates/world-sim/src/systems/market_system.rs | ResolveDomains | 每tick | physical,economy,society | economy |
| 11 | population_system | crates/world-sim/src/systems/population_system.rs | ResolveDomains | 每24tick | physical,economy,society,narrative | society,economy,narrative |
| 12 | faction_system | crates/world-sim/src/systems/faction_system.rs | ResolveDomains | 每12tick | society | society |
| 13 | technology_system | crates/world-sim/src/systems/technology_system.rs | ResolveDomains | 每24tick | physical,society,civilization | civilization |
| 14 | civilization_stage_system | crates/world-sim/src/systems/civilization_stage_system.rs | ResolveDomains | 每24tick | society,civilization | civilization |
| 17 | trade_system | crates/world-sim/src/systems/trade_system.rs | ResolveDomains | 每tick | physical,economy | economy,polity |
| 19 | nature_life_system | crates/world-sim/src/systems/nature_life_system.rs | ResolveDomains | 每12tick | meta,physical,ecology,society,narrative | physical,ecology,society,narrative |
| 20 | law_system | crates/world-sim/src/systems/law_system.rs | ResolveDomains | 每tick | society,economy,polity,narrative | society,polity,narrative |
| 21 | information_system | crates/world-sim/src/systems/information_system.rs | ResolveDomains | 每tick | narrative,society,economy | narrative |
| 22 | life_cycle_system | crates/world-sim/src/systems/life_cycle_system.rs | ResolveDomains | 每tick | society,physical,narrative | narrative |
| 23 | underworld_system | crates/world-sim/src/systems/underworld_system.rs | ResolveDomains | 每tick | society,narrative | narrative |
| 24 | culture_system | crates/world-sim/src/systems/culture_system.rs | ResolveDomains | 每tick | society,physical,narrative | narrative |
| 25 | religion_system | crates/world-sim/src/systems/religion_system.rs | ResolveDomains | 每tick | society,physical,narrative | narrative |
| 26 | customs_system | crates/world-sim/src/systems/customs_system.rs | ResolveDomains | 每tick | society,physical,narrative | narrative |
| 27 | sports_system | crates/world-sim/src/systems/sports_system.rs | ResolveDomains | 每tick | society,physical,narrative | narrative |
| 28 | bureaucracy_system | crates/world-sim/src/systems/bureaucracy_system.rs | ResolveDomains | 每tick | society,physical,polity,narrative | narrative,economy,polity |
| 29 | diplomacy_system | crates/world-sim/src/systems/diplomacy_system.rs | ResolveDomains | 每tick | society,physical,polity,narrative | narrative |
| 30 | dynasty_system | crates/world-sim/src/systems/dynasty_system.rs | ResolveDomains | 每tick | society,physical,polity,narrative | narrative |
| 31 | war_system | crates/world-sim/src/systems/war_system.rs | ResolveDomains | 每tick | society,physical,polity,narrative | society,narrative |
| 32 | military_system | crates/world-sim/src/systems/military_system.rs | ResolveDomains | 每tick | society,narrative | narrative |
| 33 | exploration_system | crates/world-sim/src/systems/exploration_system.rs | ResolveDomains | 每tick | society,physical,narrative | society,narrative |
| 34 | frontier_system | crates/world-sim/src/systems/frontier_system.rs | ResolveDomains | 每tick | society,physical,narrative | narrative |
| 35 | ambiance | crates/world-sim/src/stage/ambiance.rs | ResolveDomains | 每tick | society,physical,narrative | narrative |
| 36 | anchor | crates/world-sim/src/stage/anchor.rs | ResolveDomains | 每tick | society,physical,narrative | narrative |
| 37 | industry_system | crates/world-sim/src/systems/industry_system.rs | ResolveDomains | 每tick | physical,society,civilization,economy,narrative | narrative |
| 38 | land_system | crates/world-sim/src/systems/land_system.rs | ResolveDomains | 每24tick | physical,society,material | material |
| 39 | construction_system | crates/world-sim/src/systems/construction_system.rs | ResolveDomains | 每12tick | physical,society,material,economy | material,economy,narrative |
| 43 | extraction_system | crates/world-sim/src/systems/extraction_system.rs | ResolveDomains | 每12tick | physical,society,material,economy | economy,material |
| 45 | maintenance_system | crates/world-sim/src/systems/maintenance_system.rs | ResolveDomains | 每12tick | physical,society,material,economy | material,economy,narrative |
| 47 | farming_system | crates/world-sim/src/systems/farming_system.rs | ResolveDomains | 每24tick | physical,society,material,meta | material,economy,narrative |
| 48 | husbandry_system | crates/world-sim/src/systems/husbandry_system.rs | ResolveDomains | 每24tick | physical,society,material,economy,meta | material,economy,narrative |
| 49 | logistics_system | crates/world-sim/src/systems/logistics_system.rs | ResolveDomains | 每24tick | physical,society,material,economy,meta | material,economy,narrative |
| 50 | relief_system | crates/world-sim/src/systems/relief_system.rs | ResolveDomains | 每24tick | society,economy,polity | economy,polity |
| 52 | seir_system | crates/world-sim/src/systems/seir_system.rs | ResolveDomains | 每tick | meta,society,physical | narrative,society |
| 53 | family_system | crates/world-sim/src/systems/family_system.rs | ResolveDomains | 每24tick | society | society |
| 1 | calendar_system | crates/world-sim/src/systems/calendar_system.rs | CommitFacts | 每tick | meta,physical,society | narrative |
| 6 | narrative_system | crates/world-sim/src/systems/narrative_system.rs | CommitFacts | 每tick | physical,society,narrative | narrative |
| 16 | chronicle_system | crates/world-sim/src/systems/chronicle_system.rs | CommitFacts | 每tick | society,narrative | narrative |
| 54 | polity_system | crates/world-sim/src/systems/polity_system.rs | CommitFacts | 每24tick | polity,society,economy,narrative | polity,narrative |
| 55 | opinion_system | crates/world-sim/src/systems/opinion_system.rs | CommitFacts | 每24tick | society,polity,narrative | society,narrative |
| 56 | soil_system | crates/world-sim/src/systems/soil_system.rs | CommitFacts | 每24tick | physical,material | physical |

## 4. 阶段与系统分布（9 个阶段 / 5 个有系统）

| stage | 系统数 | 有系统? |
|---|---|---|
| ValidateInputs | 0 | — |
| DerivePhysical | 2 | 是（id 18,51） |
| Sense | 1 | 是（id 5） |
| DecideLocal | 4 | 是（id 3,15,44,46） |
| ApplyAcceptedProposals | 0 | — |
| ResolveDomains | 40 | 是（id 2,4,7,8,9,10,11,12,13,14,17,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,43,45,47,48,49,50,52,53） |
| CommitFacts | 6 | 是（id 1,6,16,54,55,56） |
| BuildProjections | 0 | — |
| SnapshotBoundary | 0 | — |

## 5. 门禁

| 命令 | 守什么 | 何时跑 |
|---|---|---|
| just setup-check | Toolchain and prerequisite sanity | 前置齐备后才谈别的 |
| just check-generated | Fail if the committed contracts differ from a fresh generation | 改了 app-api 的 DTO / Tauri 命令 |
| just check-repo-map | Fail if the committed agent map differs from a fresh generation | 改了系统表、成员、门禁或本表手写区段 |
| just check-boundaries | Machine-check docs/dependency-rules.json against the real workspace | 新增 crate、改依赖、改依赖方向 |
| just check-assets | Machine-check the content data pack: manifest shape, per-file sha256/bytes, files[] completeness and the templates/ | 改了 assets/ 下的数据包 |
| just kernel-vectors | Fail if the deterministic kernel no longer produces the committed golden vectors | 改了 tick / RNG / 快照编码 / 物理量换算 |
| just world-golden | Fail if the committed world-output golden no longer matches world-gen | 改了 world-gen 或内容数据 |
| just lint | Formatting and lints, Rust and TypeScript | 任何提交 |
| just test | Unit and integration tests that do not require a desktop session | 任何提交 |
| just test-replay | Determinism replay gate: save, reload | 改了会话、存档、回放路径 |
| just test-python | The training service's own suite (689 tests) | 改了 services/training |
| just test-population | JOB-0017 population gate: re-derive the population numbers JOB-0008 and JOB-0014 argued from | 改了人口 / 需求 / 消费 / 贸易系统 |
| just test-fault-injection | S1 crash-window gate: three real `Stop-Process -Force` kills around snapshot write and pointer commit | 改了快照写入或崩溃恢复 |
| just test-e2e | Real desktop smoke: launches the built Studio and asserts it reaches ready | 改了 UI 或 Tauri 宿主 |
| just test-model-e2e | Real-model end-to-end gate: spawns the real llama-server sidecar (or attaches to one you started), asserts | 改了 model-client 或 AI 系统 |
| just verify | Full gate used before a job is reported done | 关门之前（必须整条绿） |

完整 recipe 表：just --list（本表只收“跑不绿就别关门”的那些）。

## 6. 硬边界（改了会破契约）

- world-sim 是唯一世界状态写入方；其他模块只能提交 command/proposal。
- tick 用整数逻辑时间；墙钟只决定“该跑多少 tick”，绝不直接成为世界时间；禁止跳 tick 追墙钟。
- 同一构建 + 同一初始快照 + 同一输入日志 → 同一快照哈希；禁止全局顺序 RNG、裸随机数、HashMap 遍历顺序影响结果。
- 快照与投影的编码格式以 docs/10 为准，属于不可逆边界，单个 job 不得自行更换。
- 领域代码不得调用平台 libm 的超越函数（sin/cos/exp/ln/pow）；同一个量只能有一份换算函数。
- 所有模型调用只经 model-client 的 ModelPort；同步 tick 永不等待 LLM；回放不得重新请求模型。
- UI 只能依赖生成的 TypeScript 契约，不直接访问 SQLite、文件系统、模型进程或 Rust 内部类型。
- 新增数据必须带 Provenance（REAL / SEEDED / HYBRID）；只有 REAL 可以写“实测/校准”。

