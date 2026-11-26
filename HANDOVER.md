# 交接说明（HANDOVER）

> 写给下一个接手这个仓库的人或开发 Agent。读完这一篇知道：这是什么、怎么跑、规矩在哪、做到哪、下一步做什么。

## 0. 一句话

**WorldCreation（创造世界）** 是一个用 Rust 写的确定性世界模拟引擎：固定 tick、单一状态写者、可回放快照，配 Tauri 桌面宿主与 React Studio、独立 Agent 运行时、Python 训练侧。当前处于**核心重写期**，按 R0–R9 分批补齐物理层、数据溯源、语义回放与逐格证据。

## 1. 位置与身份

| 项 | 值 |
| --- | --- |
| 仓库根 | `E:\GitHub\我的项目\WorldCreation-main` |
| 版本库 | 本批（`jobs/repo-onboarding`）才 `git init -b main`，**首次提交即起点**；此前不存在 `.git` |
| 远端 | 暂无 |
| 语言栈 | Rust（15 个 crate）+ TypeScript（`apps/studio`、`packages/contracts`）+ Python（`services/training`） |
| 工具链 | `rust-toolchain.toml` 钉 `1.96.0`（rustfmt、clippy）；Node `>=22 <25`；`pnpm@9.15.0` |
| 任务入口 | `justfile` |

## 2. 怎么跑

```powershell
$env:TMP  = Join-Path $env:LOCALAPPDATA "wc-test-temp"   # 必做，见 §6 第一条
$env:TEMP = $env:TMP
New-Item -ItemType Directory -Path $env:TMP -Force | Out-Null

pnpm install          # 前端与 contracts 的测试需要
just verify           # 全量门禁
```

`just verify` 依次执行：`setup-check` → `check-generated` → `check-repo-map` → `check-boundaries` → `check-assets` → `kernel-vectors` → `world-golden` → `lint` → `test`。recipe 定义在 `justfile`，那是唯一权威。

**本批没有跑过 `just verify`**（会与并行的 R9 批次抢 Rust 编译锁），因此本文件不声称当前门禁是绿的。R9 改了食物与水两条链的常数后 `world-golden` 尚未重钉，其自述见 `jobs/r9-food-economy-1to1/verification.md`。

## 3. 规矩在哪

- `AGENTS.md`（165 行）是**唯一开发入口**：批次固定顺序、架构红线、目录纪律、完成定义。
- `docs/agent-map.md` 是任务 → 文件 → 门禁索引，改哪查这里。
- `docs/13-world-engine-core-rewrite.md` 定义为什么改、改哪些、R 批次顺序；`docs/14-execution-spec-v2.md` 定义每批怎么验收。
- `docs/03-implementation-plan.md` 只保留 JOB-0000–0122 的历史，不再追加。
- 开工用 `jobs/_templates/contract.md`，收口用 `jobs/_templates/verification.md`。

## 4. 现在做到哪

**代码事实**（都能从源码核实）：

| 项 | 当前值 | 依据 |
| --- | --- | --- |
| crate 数 | 15 | `crates/` 目录 |
| 出货系统 | 49 | `crates/world-sim/src/systems/mod.rs` 的 `ALL_META` |
| 快照版本 | `SchemaVersion` 25 | `crates/world-domain/src/version.rs` 的 `CURRENT` |
| 生成器版本 | `GeneratorVersion` 4 | `crates/world-gen/src/version.rs` 的 `CURRENT` |
| 批次目录 | 152 | `jobs/` 目录数 |

**R 批次**（范围与顺序见 `docs/13` §7；状态一列只抄各批 `verification.md` 的字面判定，没有 verification 的写「无记录」）：

| 批次 | 内容 | 各自记录的自述判定 |
| --- | --- | --- |
| R0 | 设计基线入库（`docs/design/world-engine-20261124/`） | 已收口（`docs/13` §7 记） |
| R1 | 数据溯源 REAL/SEEDED/HYBRID 与显式水量单位 | `jobs/JOB-0124-provenance-units` |
| R2 | S0–S7 种子链、`WorldOutput` 溯源段、144 格审计 CSV | `jobs/r2-seed-chain` |
| R3/R4 | 10 km² 水文物理核心与接入 `world-sim` | `jobs/r4-hydro-in-world-sim` |
| R5 | 语义回放 | `jobs/r5a-parameter-pack-and-causality`：partial |
| R6 | 供水网账本与市场订单 | `jobs/r6-water-grid-market`：partial |
| R7 | SEIR/生境与 S0–S2 宇宙目录 | `jobs/r7a-seir-habitat`：partial；`jobs/r7b-cosmos-catalog`：completed |
| R8 | 水账跨日蓄水（`SchemaVersion` 25） | `jobs/r8-water-storage`：hand_back |
| R9 | 食物与水经济 1:1 重标 | `jobs/r9-food-economy-1to1`：partial |

判定的**唯一权威是各自的 `verification.md`**，本表只是索引。`jobs/r5-semantic-replay` 与 `jobs/r7a2-habitat-patch` 只有 `analysis.md` / `design.md`，没有 `verification.md`。

**D 级如实说**：按设计包口径（代码 + 真实数据 + 校准 + 回放四件齐全才算 D3），144 格中 **D3 = 0 格**，分布是 D1 84 / D2 16 / D3 0 / N/A 44，见 `docs/15-144-grid-audit.csv`。`crates/world-hydro` 的 Alptal 0.735 是唯一实测常数，且是年尺度值。不要把设计包里 Python P0.4 的 10 km²、0.735、5 个居民当成这个仓跑出来的结果。

## 5. 下一步

- 待办清单在 `docs/11-open-work.md`，按 `jobs/*/verification.md` 的自述缺口汇总，不改变任何 CAP 判定。
- 能力账在 `docs/06-feature-matrix.md` §1.1（95 条 CAP / 97 行）。
- 未决取舍在 `docs/09-open-decisions.md`：有默认按默认，会改不可逆边界时先取得决策。

## 6. 已经踩过的坑

- **`%TEMP%` 下编译出的 exe 跑不起来**（退出码 101，不写文件）。不设 `TMP`/`TEMP` 会看到 `model-client` 的 `sidecar_spawn` 4 条失败加全部 doctest 失败，**都不是代码问题**。根因未定位，规避手段确定，详见 `AGENTS.md` §4.1。
- **并发 `cargo` 会写坏 rlib**：两个进程同时编同一个 target 会报 `LNK1120` 一堆 `anon.*` 未解析符号。压低 `CARGO_BUILD_JOBS`，或先 `cargo clean -p <crate>` 再重跑。
- **`apps/studio/src-tauri` 是独立 workspace**，主 workspace 的 `cargo fmt --all` 管不到它。
- 改行为要重钉金样：`tests/kernel-vectors`、`tests/world-golden`、`crates/app-api` 的物化哈希、`tests/population/baseline.json` 六臂基线。
- `git add` 前先 `git status` 看清楚：`target/`、`.tmp/`、`tests/population/target/`、`node_modules/`、`.ruff_cache/` 必须被忽略。
