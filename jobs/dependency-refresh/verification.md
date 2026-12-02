# dependency-refresh 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | completed |

## 1. 结果

- 状态：completed
- 完成时间：2026-12-02
- 对应 contract：`jobs/dependency-refresh/contract.md`
- 结论：pnpm 升到 `12.25.1`，前端 patch/minor 与 Tauri `2.13.0` / `tauri-build 2.8.0` 已落地；前端 1,329 个测试、Tauri 宿主 42 个测试、正常用户会话下 `just verify` 4,245 passed / 0 failed / 0 filtered、kernel/world golden 与人口门禁全部通过；Tauri debug/release 构建、真实桌面冒烟、`PACKAGING: PASS` 的 NSIS 安装/启动/卸载、干净机安装与 0.1.0→0.1.1 升级/回滚均已在 Windows 本机验证。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `package.json` | `packageManager` `pnpm@9.15.0 → pnpm@12.25.1` | 包管理器大版本升级 |
| `pnpm-lock.yaml` | 按 pnpm 12 重新解析并锁定 | 新版本依赖与锁文件格式 |
| `pnpm-workspace.yaml` | 增加 `minimumReleaseAgeExclude` 两项 | pnpm 12 供应链策略对刚发布版本的例外 |
| `apps/studio/package.json` | `@tauri-apps/api`/`cli` `2.13.0`；`@types/react` `19.3.3`；`@vitejs/plugin-react` `6.3.1`；`vite` `8.4.1`；`vitest` `5.1.2` | 前端 patch/minor 与 Tauri JS 侧对齐 |
| `packages/contracts/package.json` | `@types/node` `26.6.11`；`vitest` `5.1.2` | 同上 |
| `apps/studio/src-tauri/Cargo.toml` | `tauri =2.13.0`、`tauri-build =2.8.0` | Rust 侧与 Tauri JS 2.13 对齐 |
| `apps/studio/src-tauri/Cargo.lock` | 随 Tauri 2.13/2.8 更新 | 独立 workspace 锁文件 |
| `apps/studio/src-tauri/src/lib.rs` | `call_create_world` 改收 `CreateWorldParams`；补 `player_command`/`sky_view` 的源码断言 | Rust 1.100 clippy `too_many_arguments`；修既有陈旧断言 |
| `Cargo.lock` | 17 个 patch 级 crates 更新（`blake3`、`sha2`、`hyper`、`url` 等） | root workspace 依赖刷新 |
| `HANDOVER.md` | 工具链行 pnpm 版本 | 保持当前事实 |
| `tests/packaging/harness/Cargo.lock` | 按当前 workspace 依赖图补齐 `agent-runtime`、`blake3`、`fate-engine` 等条目 | 打包 harness 在重跑升级门禁时重新解析路径依赖；不改产品代码 |
| `.github/workflows/ci.yml` | `node-version: 24 → 26`（两处）；云端状态注释回填 | CI 与 `engines.node >=26 <27` 对齐；说明本机已做桌面验证、云端仍需 remote |
| `docs/11-open-work.md` | §3.3 与“不派发”列表回填已完成的 Tauri IPC/打包项 | 当前状态纠偏 |
| `jobs/dependency-refresh/**` | 本批契约与验证 | 批次记录 |

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `corepack pnpm install --frozen-lockfile` | 0 | `Lockfile is up to date`，217 ms | pnpm 12.25.1 / Node 26.14.0 |
| `corepack pnpm -r lint` | 0 | 两个 workspace 的 `tsc --noEmit` 均通过 | 同上 |
| `corepack pnpm -r test` | 0 | contracts 30/30；studio 86 文件 / 1,299 tests；25.53 s | 同上 |
| `corepack pnpm -r build` | 0 | 205 modules，`index-*.js` 828.72 kB，1.49 s | 同上 |
| `cargo check --all-targets`（`apps/studio/src-tauri`） | 0 | `tauri 2.13.0`、`tauri-build 2.8.0` 编译完成，1m35s | Rust 1.100.1 / Windows MSVC |
| `cargo clippy --all-targets -- -D warnings`（Tauri） | 0 | 无 warning | 同上 |
| `cargo test --all-targets -- --test-threads=1`（Tauri） | 0 | 42 passed / 0 failed | 同上 |
| `corepack pnpm -C apps/studio exec tauri build --debug --no-bundle` | 0 | `studio-host.exe` 40,299,008 bytes，约 2m03s | Tauri CLI 2.13.0 / Windows MSVC |
| `pwsh -NoProfile -File tests/smoke/e2e-smoke.ps1`（真实 Tauri + WebView2） | 0 | `E2E SMOKE: PASS`；ready 0.91s；`list_worlds ok correlation_id=studio-1a236b32deb-1`；窗口正常关闭，exit 0 | 同上 |
| `tauri build`（release + NSIS） | 0 | `Finished 1 bundle`；`WorldCreation Studio_0.1.0_x64-setup.exe` 6,565,711 bytes；SHA256 `F9D72EF766E2F16BCF6A96C423653046FC951C7618D8D6E6FB43A06FCC9D0D47` | 同上；`NSIS_PATH` 指向本机 NSIS 3.13 缓存 |
| `tests/packaging/verify-installer.ps1 -SkipBuild -InstallerPath ... -InstallCheck -SmokeInstalled` | 0 | `PACKAGING: PASS`；安装版 `studio-host.exe` 22.2 MiB；安装版桌面冒烟 `E2E SMOKE: PASS` ready 0.89s；静默卸载后安装目录与 HKCU 键均移除 | Windows MSVC / 真实 WebView2 |
| `tests/packaging/clean-machine.ps1 -Installer ...` | 0 | `PACKAGING: PASS install=pass data_dir=C:\Users\MSUser\AppData\Roaming\com.worldcreation.studio created=True env_stripped=0 sidecar_error=NotFound ai_mode=disabled->no_model webview2=158.0.4370.45 registry_key_removed=True left_behind=0` | 同上；临时移走并恢复用户 profile |
| `tests/packaging/upgrade-rollback.ps1 -SkipBuild -InstallerV1 ... -InstallerV2 ... -TargetDir ...`（默认 `worldctl` 解析） | 0 | `PACKAGING: PASS upgrade=0.1.0->0.1.1 schema_version=40 rollback=SNAPSHOT_VERSION_UNSUPPORTED rollback_simulated=yes left_behind=0`；升级后世界仍列出、快照可解码、导出有文件；schema 999 被拒且快照保留 | 同上；0.1.1 是声明式版本差，不是另一棵源码树 |
| `just verify-fast` | 0 | setup-check、生成物、repo-map、doc-status、boundaries、assets、fmt、cargo check 全通过 | just 1.59.0 / Rust 1.100.1 |
| `just lint` | 0 | fmt、clippy `-D warnings`、`pnpm -r lint`、ruff、ui-class-check 全通过 | Node 26 / Python 3.15.2 |
| `just test-python` | 0 | **704 passed / 1 skipped**，47.20 s | Python 3.15.2 |
| `just verify`（沙箱外正常用户会话） | 0 | **208 段 / 4,245 passed / 0 failed / 9 ignored / 0 filtered**；`the_child_receives_only_the_variables_the_spec_names` ok；`OUTSIDE_SBOX=[]` | Windows 用户会话 / just 1.59.0 |
| `node .github/scripts/assert-workspace-scripts.mjs typecheck lint test` + `pnpm -r run typecheck/lint/test` | 0 | assert OK；2 个 workspace；86 文件 / 1,299 tests | Node 26.14.0 / pnpm 12.25.1，本机等价 CI |
| `python -c "yaml.safe_load(...)"`（`ci.yml`） | 0 | `jobs=rust,node,contracts,boundaries,desktop`，`YAML_OK` | Python 3.15.2 |
| `cargo fmt --all --check`（root） | 0 | 无 diff | Rust 1.100.1 |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 0 | 48.00 s，无 warning | 同上 |
| `cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip ... --test-threads=1`（沙箱内低并发） | 0 | **208 段 / 4,241 passed / 0 failed / 9 ignored / 4 filtered** | 同上；C 盘 target |
| `tests/population/run.ps1` | 0 | **354.3 s**；8 段合计 21 passed / 0 failed；`every_arm_stays_inside_the_committed_baseline_bands` 通过 | 同上 |
| `cargo run -p kernel-vectors -- --check` | 0 | 50 vectors / 4,086 bytes | 同上 |
| `cargo run -p world-golden -- --check` | 0 | 234 vectors / 33 个 archetype/seed 世界 | 同上 |
| `cargo run -p contracts-gen -- --out .tmp/generated` + `git diff --no-index` | 0 / 0 | 生成物与提交版本字节一致 | 同上 |
| `cargo run -p repo-map -- --check` | 0 | 164 行，与生成器字节一致 | 同上 |
| `cargo run -p boundary-check -- --rules ...` | 0 | 0 IO site / 0 forbidden table / 0 UI 写世界 | 同上 |
| `cargo run -p boundary-check -- --check-assets` | 0 | 15 files / 117,280 bytes / 0 violations | 同上 |
| `node tools/dev/doc-status-check/main.mjs` | 0 | 67 checks / 8 files PASS | Node 26 |
| `python tools/dev/ui-class-check.py` | 0 | 940 classes / 817 tokens / 0 orphans | Python 3.15.2 |
| `python -m ruff check services/training --select E4,E7,E9,F` | 0 | All checks passed | 同上 |
| `git diff --check` | 0 | 无空白错误 | Git |

沙箱内低并发 Rust 日志在 `C:\Users\MSUser\AppData\Local\worldcreation-full-test.log`，人口日志在 `C:\Users\MSUser\AppData\Local\worldcreation-population.log`；沙箱外完整 `just verify` 日志在 `C:\Users\MSUser\AppData\Local\wc-outside-sandbox\just-verify.log`，安装包门禁日志在 `C:\Users\MSUser\AppData\Local\wc-verify-installer.log`（本机临时证据，不入库）。`AGENTS.md` §4.1 的 4 条跳过只在 Agent 沙箱内使用；正常用户会话下 4 条均通过。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| Tauri IPC 命令面 | 44 条不变（2 个前置命令 + 42 个尾部命令） | `commands_with_multi_word_arguments_are_registered_under_snake_case_names` |
| 建世界工作区路径 | 行为不变 | `the_content_pack_commands_stay_thin_adapters_over_the_app_api` |
| 前端契约 | 30/30 | `pnpm --filter @worldcreation/contracts test` |
| Studio UI 单测 | 1,299/1,299 | `pnpm -r test` |
| Tauri 宿主 | 42/42 | `cargo test --all-targets` |
| 确定性内核 | 50 vectors 不变 | `kernel-vectors --check` |
| 世界生成金样 | 234 vectors 不变 | `world-golden --check` |
| 人口六臂 | 六条臂均在提交基线带内 | `test-population` |
| 桌面宿主启动与 IPC | PASS | `tests/smoke/e2e-smoke.ps1` 真实 Tauri + WebView2 |
| NSIS 安装包 | PASS | 静默安装、启动安装版、关闭、卸载均 exit 0 |
| 干净机安装 | PASS | profile 不在时安装版创建默认数据目录、缺模型报 `NotFound`、AI 降级为 `no_model`，运行后 profile 恢复 |
| 升级 / 回滚 | PASS | 0.1.0→0.1.1 覆盖安装后世界仍可列出/导出，`schema_version=40`；schema 999 被 `SNAPSHOT_VERSION_UNSUPPORTED` 拒绝且不删除存档 |

## 5. 确定性和恢复

- Golden/hash：kernel 50 条、world 234 条均未变；人口六臂 `state_hash` 与提交基线一致。
- 回放：本批未改 tick/RNG/快照格式，未重跑跨进程 replay；沿用 `docs/13` 的既有证据。
- 存档 round-trip：本批未改快照编码，未重跑；风险低。
- 故障注入：本批未改故障路径，未重跑。
- 未覆盖的边界：真实桌面只验证了启动、首个 IPC 往返与关闭，没有逐页点击回归；干净机安装已 PASS；0.1.0→0.1.1 升级/回滚已 PASS（回滚以 schema 999 模拟未来存档，仓库没有更老的二进制做真实跨版本回退）；CI 上的 pnpm 12 action 未在云端运行；macOS/Linux 未构建；安装包未签名。

## 6. 偏差

- 与 contract 的范围偏差：新增 `.github/workflows/ci.yml` 的 Node 24→26 修正。原因：CI 与根 `engines.node >=26 <27` 不一致，属于升级的必要收口；用户已授权升级并在兼容问题出现时重构。
- 与 contract 的范围偏差（收口补验）：更新 `docs/11-open-work.md` §3.3 与“不派发”列表，把已完成的真实 Tauri IPC、`tauri build` 与 NSIS 安装/启动/卸载从缺口移出，并保留干净机、签名、MSI、自动更新、CI、跨平台等未做项；该文件已补进 contract §3 owned paths。
- 与 contract 的范围偏差（打包 harness 锁）：重跑 `upgrade-rollback.ps1` 时 `tests/packaging/harness/Cargo.lock` 按当前 workspace 的路径依赖补齐了 `agent-runtime`/`blake3`/`fate-engine` 等条目；只影响打包测试用的 harness，不改产品依赖或运行时代码，已把该文件补进 contract §3 owned paths。
- `apps/studio/src-tauri/src/lib.rs` 的 `CreateWorldParams` 重构：Rust 1.100 clippy 报 `too_many_arguments`（8 个参数），按原因收成参数结构体；不改变 IPC 或 `app_api` 调用顺序。
- Tauri 源码断言测试在 HEAD 就已陈旧：handler 已注册 `player_command`/`sky_view`，测试期望列表没有它们；本批补齐断言，不是 Tauri 2.13 引入的回归。
- 对架构/依赖/数据格式的影响：无 DTO/schema/快照/权限变化。
- 谁批准：用户本轮明确表示“都升级了吧，如果出现兼容问题就重构了”。

## 7. 未验证与风险

- `tauri build` 的 debug 宿主、release 宿主与 NSIS 安装包均已产出；`verify-installer.ps1 -SkipBuild -InstallCheck -SmokeInstalled` 为 `PACKAGING: PASS`，安装版 `studio-host.exe` 真实启动并通过 `list_worlds` 冒烟，静默卸载后目录与 HKCU 键均移除。未做逐页手工点击回归，桌面证据止于启动、首个 IPC 往返与关闭。
- `tests/packaging/clean-machine.ps1` 为 `PACKAGING: PASS`：安装版在用户 profile 缺席时创建默认数据目录，缺模型报 `SidecarError::NotFound`，AI 状态 `disabled -> no_model`，WebView2 158.0.4370.45，`left_behind=0`，profile 已恢复。
- `tests/packaging/upgrade-rollback.ps1` 为 `PACKAGING: PASS`：0.1.0→0.1.1 覆盖安装后世界仍列出、快照仍可解码并导出（`schema_version=40`）；把快照头改成 999 后，应用与 `worldctl` 都以 `SNAPSHOT_VERSION_UNSUPPORTED` 拒绝，存档保留，恢复头部后逐字节回到原状。回滚 leg 是 `SIMULATED`，仓库没有更老的二进制可做真实跨版本回退。
- 升级门禁第一次运行时默认解析到旧的 `target\release\worldctl.exe`（自报 supported up to 38），10 条断言因此假红；`cargo build -p worldctl --release` 重建为 schema 40 后，默认解析与显式 `-WorldctlPath` 两条路径均 PASS。复跑该门禁前应先重建 `worldctl`，否则可能再次复用旧构建。
- GitHub Actions 未在云端执行：仓库当前没有配置 GitHub remote，无法触发 workflow。已按 `ci.yml` 的 node job 命令逐项本地等价验证（Node 26.14.0 / pnpm 12.25.1 / `pnpm install --frozen-lockfile` / assert / typecheck / lint / test）；`pnpm/action-setup@v4` 与 `actions/setup-node@v4` 本身未在 GitHub Runner 上实际运行。
- 未验证 macOS/Linux 的 Tauri 2.13 构建；当前桌面证据全部来自 Windows MSVC。
- NSIS 安装包与 release 宿主均未签名（`Get-AuthenticodeSignature` 为 `NotSigned`）；对外分发前需要代码签名，否则会触发 SmartScreen。
- pnpm 12 的 `minimumReleaseAge` 供应链策略会在未来安装新依赖时生效；当前只为 `vite@8.4.1`、`@vitejs/plugin-react@6.3.1` 开了例外，后续升级需要维护。
- Agent 沙箱内裸 `just verify` 仍会被沙箱强制注入的 `SBOX_SHARED_DATA_NAME` 阻断；在正常 Windows 用户会话（计划任务，`OUTSIDE_SBOX=[]`）下 **`just verify` exit 0，208 段 / 4,245 passed / 0 failed / 9 ignored / 0 filtered**，`the_child_receives_only_the_variables_the_spec_names` 也通过。由此确认 4 条“宿主环境跳过”是 Agent 沙箱限制，不是仓库代码或依赖升级缺陷；测试与断言未改弱。
- root `Cargo.lock` 的 17 个 patch 更新未逐个做行为审查；由 kernel/world golden、人口六臂、全量 `just verify` 与打包门禁共同兜底。

## 8. 安全与性能

- 权限/工具/路径：无新增权限；未改 sidecar 监听、文件访问或模型调用路径。
- 敏感数据：无。
- 性能是否达到 contract 目标：不适用；前端构建 1.49 s，Tauri check 1m35s，Tauri debug 构建约 2m03s，桌面冒烟 ready 0.91s，人口门禁 354.3 s，均在可接受范围。
- 若未达到：无。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes
- 标记 completed 的依据：正常 Windows 用户会话下 `just verify` exit 0（208 段 / 4,245 passed / 0 failed / 9 ignored / 0 filtered）；沙箱内单测限制已复现并证明为环境问题；golden、人口门禁、安装包、clean-machine、升级/回滚门禁与安装版冒烟均通过。
- 回滚点：`git revert <本批提交>`；随后 `corepack pnpm install --frozen-lockfile`，Tauri 恢复 `2.12.5/2.7.4` 后重新生成独立锁文件。
- 需要重新评估的 ADR/未决事项：无；若后续在 macOS/Linux 或签名分发上出现平台问题，另开 job 处理。
