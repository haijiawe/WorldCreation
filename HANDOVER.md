# 交接说明（HANDOVER）

> 写给下一个接手这个仓库的人或开发 Agent。读完这一篇知道：这是什么、怎么跑、规矩在哪、做到哪、下一步做什么。

> **当前基线（2026-12-02，R84 后）**：`SchemaVersion` 40 / `GeneratorVersion` 4 / 53 个出货系统；**208 段 / 4,241 passed / 0 failed / 9 ignored / 4 filtered**；`just test-population` **414.4 秒 / 8 passed**；144 格 **D1 63 / D2 36 / D3 1 / N/A 44**。接续先看 §4.1 与 §5；R0–R84 的逐批摘要见 `docs/13`，本文件只保留当前状态与 §4.1 盘点。

> **Git 历史（2026-12-03）**：`main` 已压缩为 5 个里程碑，最早提交 `febd17c` 保留；`jobs/`、`docs/archive/` 里的旧提交号是压缩前快照，新 clone 不保证可解析。当前里程碑与约定见 `docs/22-history-rewrite.md`。

## 0. 一句话

**WorldCreation（创造世界）** 是一个用 Rust 写的确定性世界模拟引擎：固定 tick、单一状态写者、可回放快照，配 Tauri 桌面宿主与 React Studio、独立 Agent 运行时、Python 训练侧。当前处于**核心重写期**，按 R0–R84 分批补齐物理层、数据溯源、语义回放与逐格证据；逐批范围、哈希和旧读数见 `docs/13`，本文件不再复制。

当前基线（2026-12-02，R84 后）：`crates/` **15 个 crate**、**53 个出货系统**、`SchemaVersion` **40**、`GeneratorVersion` **4**；全量 **208 段 / 4,241 passed / 0 failed / 9 ignored / 4 filtered**；`just test-population` **414.4 秒 / 8 passed**；144 格 **D1 63 / D2 36 / D3 1 / N/A 44**；注册表 **1007 条**预期冲突；Tauri IPC **46 条**；CAP **105 条**。

当前默认：R73 把自然死亡切回 UN WPP 2024 瑞士 22 段年龄别表，命理 `Fate` 只保留在显式 `with_fate_lifespan()`；R74 把 `demography` 拆成 22 段（0、1-4、5-9、…、100+），E7a 的 D3 只覆盖有暴露的 0–89 岁，90+ 未观测；R75 的 E7e 健康账本 D3 只覆盖合计发病率、总 CFR、NMR 与可判定 65+ 档，MMR 未观测；R81 的 `parcel_practices` 进 schema 40，但默认世界没有“有耕地且坡度 1–25%”的组合；R82–R84 的 OAT 只给单参数 ±10% 局部弹性，E15 仍 D1。

整格 D3 仍只有 `S6-E3`；`S6-E7` 因 E7b–E7e 仍 D2 而保持 D2。世界层 36 格 D3 1 / D2 29 / D1 6，可推进 31 格（29 D2 + 2 E15）；宇宙层 108 格中 44 N/A，非 N/A 64（57 D1 + 7 D2）是 backlog。下一批未定，接续看 §4.1/§5。

## 1. 位置与身份

| 项 | 值 |
| --- | --- |
| 仓库根 | `<repo>` |
| 版本库 | 本批（`jobs/repo-onboarding`）才 `git init -b main`，**首次提交即起点**；此前不存在 `.git` |
| 远端 | 暂无 |
| 语言栈 | Rust（15 个 crate）+ TypeScript（`apps/studio`、`packages/contracts`）+ Python（`services/training`） |
| 工具链 | `rust-toolchain.toml` 钉 `1.100.1`（rustfmt、clippy）；Node `>=26 <27`；Python `>=3.15`；`pnpm@12.25.1` |
| 任务入口 | `justfile` |

## 2. 怎么跑

```powershell
$env:TMP  = Join-Path $env:LOCALAPPDATA "wc-test-temp"   # 必做，见 §6 第一条
$env:TEMP = $env:TMP
New-Item -ItemType Directory -Path $env:TMP -Force | Out-Null

pnpm install          # 前端与 contracts 的测试需要
just verify           # 全量门禁
```

`just verify` 依次执行：`setup-check` → `check-generated` → `check-repo-map` → `check-doc-status` → `check-boundaries` → `check-assets` → `kernel-vectors` → `world-golden` → `lint` → `test`。recipe 定义在 `justfile`，那是唯一权威。

编辑循环想快时用 `just verify-fast`（文档/边界/生成物检查 + `cargo check --workspace --all-targets`）；它不跑全量测试与 clippy，不能替代收口的 `just verify`。

**最近一次全量门禁（R84，2026-12-02）**：**208 段 / 4,241 passed / 0 failed / 9 ignored / 4 filtered**；4 filtered = `mcp-client` 白名单 1 条 + `model-client --test sidecar_spawn` 的 3 条 Windows 子进程写盘环境阻塞（`ERROR_ACCESS_DENIED`，证据 `jobs/r81-contour/sidecar-spawn-env-block.txt`，不是 R84 回归）。clippy 0、`cargo fmt --all --check` 0、`just test-population` **414.4 秒 exit 0 / 8 passed**、`world-golden` 234 向量 / 33 世界、`kernel-vectors` 50 向量 / 4,086 B、`check-generated`/`check-repo-map`/`check-doc-status`/`check-boundaries`/`check-assets` 均 0、144 格审计 **16 PASS / 0 FAIL**。完整低并发命令、4 条跳过与 `TMP`/`TEMP` 规避见 `AGENTS.md` §4.1。

## 3. 规矩在哪

- `AGENTS.md` 是**唯一开发入口**：批次固定顺序、架构红线、目录纪律、完成定义。
- `docs/agent-map.md` 是任务 → 文件 → 门禁索引，改哪查这里。
- `docs/13-world-engine-core-rewrite.md` 定义为什么改、改哪些、R 批次顺序；`docs/14-execution-spec-v2.md` 定义每批怎么验收。
- `docs/03-implementation-plan.md` 只保留 JOB-0000–0122 的历史，不再追加。
- 开工用 `jobs/_templates/contract.md`，收口用 `jobs/_templates/verification.md`。

## 4. 现在做到哪

**代码事实**（都能从源码核实）：

| 项 | 当前值 | 依据 |
| --- | --- | --- |
| crate 数 | 15 | `crates/` 目录 |
| 出货系统 | 53 | `crates/world-sim/src/systems/mod.rs` 的 `ALL_META` |
| 快照版本 | `SchemaVersion` 40 | `crates/world-domain/src/version.rs` 的 `CURRENT` |
| 生成器版本 | `GeneratorVersion` 4 | `crates/world-gen/src/version.rs` 的 `CURRENT` |
| 批次目录 | 242 | `jobs/` 目录数（含模板与审计目录） |

**批次索引**：R0–R84 的范围、顺序与逐批判定见 `docs/13` §7 和 `docs/16`；状态只抄各 `jobs/<id>/verification.md` 的字面判定。这里不再复制 40 行表；当前盘点只保留 §4.1。

**D 级如实说**：144 格 **D1 63 / D2 36 / D3 1 / N/A 44**；整格 D3 只有 `S6-E3`（R41 分布级回放 + 机制可解释），`S6-E7a`/`S6-E7e` 是子格 D3，整格 `S6-E7` 仍 D2。`crates/world-hydro` 的 Alptal 0.735 与 `world-sim` 默认日雨是实测，但还没有逐日回放；不要把设计包 Python P0.4 的 10 km²、0.735、5 个居民当成本仓结果。

### 4.1 R84 后剩余盘点（2026-12-02）

- R84 里程碑 `82a7419`；本盘点与 README/docs/01 的接续入口已同步到同一基线。
- 当前基线：**208 段 / 4,241 passed / 0 failed / 9 ignored / 4 filtered**；`just test-population` **414.4 秒 / baseline 8 passed**；144 格 **D1 63 / D2 36 / D3 1 / N/A 44**。
- 世界层 `S6`+`S7` 36 格：**D3 1 + D2 29 + D1 6**。D1 的 4 格（`E14`/`E17`）已判不做，2 格（`E15`）是敏感度横切；所以世界层主线还开着 **31 格**（29 D2 + 2 E15）。
- 宇宙层 `S0`–`S5` 108 格：N/A 44，非 N/A 64（**57 D1 + 7 D2**），保持设计、不阻塞世界层主线。
- 下一批未定。可选线：按 `OPEN-49` 继续做人口/政治链敏感度；或从 29 个 D2 里挑一格做深化/收口。两种都先写 `jobs/r85-.../contract.md`，不直接改 `WorldState`。
- 新会话接续顺序：`AGENTS.md` → `docs/13` 的 R84 段 → `docs/14` 基线 → `docs/16` 队列 → `docs/15` 台账 → `jobs/r84-ecology-sensitivity/verification.md`。

### 4.2 发布边界（2026-12-03）

云端 run `47000599481` 七个 job 全绿：`rust`、`node`、`contracts`、`boundaries`、Windows `desktop`、`desktop-linux`、`desktop-macos`。Windows `desktop` 真实跑完 `E2E SMOKE: PASS` 与 `UI PAGES: PASS 17/17`；Linux 产出 `desktop-linux-deb`，macOS 产出 `desktop-macos-app`。本机 0.2.0 曾完成签名版安装/升级验证；2026-12-03 按用户要求移除代码签名与测试证书，当前发布件为未签名 MSI（0.1.0 未签名构建通过）。完整证据与限制见 `jobs/release-hardening/verification.md`；可信签名是否引入未定，macOS notarization 仍未做。

## 5. 下一步

- 主线队列在 `docs/16-remaining-work-queue.md`：R0–R84 已收口；下一批未定，可从 `OPEN-49` 的人口/政治链敏感度或 29 个 D2 里挑一格深化，先写 `jobs/r85-.../contract.md`，不直接改 `WorldState`。
- 待办清单在 `docs/11-open-work.md`；OPEN 取舍在 `docs/09-open-decisions.md`；144 格台账在 `docs/15-144-grid-audit.csv`，宇宙层在 `docs/19-universe-grid-ledger.md`。
- 能力账在 `docs/06-feature-matrix.md` §1.1（105 条 CAP；R19–R52 新增 `CAP-120`…`CAP-129`）。

## 6. 已经踩过的坑

- **`%TEMP%` 下编译出的 exe 跑不起来**（退出码 101，不写文件）。不设 `TMP`/`TEMP` 会看到 `model-client` 的 `sidecar_spawn` 4 条失败加全部 doctest 失败，**都不是代码问题**。根因未定位，规避手段确定，详见 `AGENTS.md` §4.1。
- **并发 `cargo` 会写坏 rlib**：两个进程同时编同一个 target 会报 `LNK1120` 一堆 `anon.*` 未解析符号。压低 `CARGO_BUILD_JOBS`，或先 `cargo clean -p <crate>` 再重跑。
- **`apps/studio/src-tauri` 是独立 workspace**，主 workspace 的 `cargo fmt --all` 管不到它。
- 改行为要重钉金样：`tests/kernel-vectors`、`tests/world-golden`、`crates/app-api` 的物化哈希、`tests/population/baseline.json` 六臂基线。
- `git add` 前先 `git status` 看清楚：`target/`、`.tmp/`、`tests/population/target/`、`node_modules/`、`.ruff_cache/` 必须被忽略。
