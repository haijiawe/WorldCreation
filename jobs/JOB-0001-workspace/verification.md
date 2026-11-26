# JOB-0001-workspace 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **completed** |

## 1. 结果

- 状态：completed
- 完成时间：2026-11-16
- 对应 contract：`jobs/JOB-0001-workspace/contract.md`
- 结论：Rust workspace、`world-domain`/`app-api` 骨架、Tauri 2 桌面宿主、React AppShell、Rust→TS 生成契约、边界检查器、CI 与真实桌面 smoke 均已落地并跑通。`just verify` 在干净 clone 上退出码 0（不是只在开发机上），`just test-e2e` 真实启动窗口并完成一次 `get_app_info` 往返。生成器按 contract §7 的允许路径从 `tauri-specta` v2 切换到 `ts-rs`，原因见 §6。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `Cargo.toml`、`rust-toolchain.toml` | 新增 workspace 根，4 个成员，工具链钉 1.96.0 | contract §6.1、§9 版本锁定 |
| `crates/world-domain/**` | 新增 `Tick`、`EntityKind` 占位与 3 单测 | contract §6.1（只放版本/ID 占位） |
| `crates/app-api/**` | 新增 `ErrorCode`、`ApiError`、`AppInfoDto`、`AppInfoRequest`、`get_app_info`，6 单测 | contract §6.3、§6.7 |
| `tools/dev/contracts-gen/**` | 新增生成器（625 行 + 6 单测），`exit 2` 用于参数/路径错误 | contract §6.4 |
| `packages/contracts/**` | 新增生成的 `bindings.ts` + `index.ts` barrel + tsconfig + `contract.test.ts`（12 测试） | contract §6.4 |
| `apps/studio/src/**` | 新增 React AppShell，五态 UI，13 测试 | contract §6.2 |
| `apps/studio/src-tauri/**` | 新增 Tauri 2 宿主（单命令、correlation id、panic hook、退出码约定） | contract §6.3、§6.9 |
| `tools/dev/boundary-check/**` | 新增规则检查器（48 测试），读 `docs/dependency-rules.json` | contract §6.6 |
| `.github/workflows/ci.yml`、`.github/scripts/assert-workspace-scripts.mjs` | 新增 5 job CI + 防空绿断言 | contract §6.8 |
| `tests/smoke/e2e-smoke.ps1`、`tests/smoke/README.md` | 新增真实桌面 smoke | contract §6.9、§8 |
| `justfile`、`package.json`、`pnpm-workspace.yaml`、`pnpm-lock.yaml` | 新增 8 条命令与 workspace 定义 | contract §6.5 |
| `docs/dependency-rules.json` | dev-tools 的 `allowed_dependencies` 加 `app-api`，并附 `allowed_dependencies_rationale`；`world-domain`/`world-ai`/`fate-engine` 的 `forbidden_technologies` 加 `rayon` | 见 §6 偏差 2、3 |
| `docs/02-directory-rules.md` | §8.2 由"rayon 尚未机器约束"改为"自 JOB-0001 起已机器强制" | 与上一条同步 |
| `.gitattributes` | 新增，`* text=auto eol=lf`，脚本用 CRLF，二进制标记 | 修 `core.autocrlf=true` 下干净 clone 的假红 |
| `.gitignore`、`.editorconfig` | 新增 | 卫生 |

## 3. 实测证据

机器：Windows 11 专业版 10.0.26300；WebView2 157.0.4341.46；cargo/rustc 1.96.0（host `x86_64-pc-windows-msvc`，VS 在 `D:\Visual Studio`）；rustup 1.29.0；node v24.21.0；pnpm 9.15.0；just 1.59.0（由 `cargo install just --locked` 装到用户 bin）；git 2.56.1。cargo 走 rsproxy 稀疏镜像（`crates-io` 被替换，故 `cargo search` 必须带 `--registry crates-io`）。

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `just setup-check` | 0 | `setup-check: OK` | 仓库根 |
| `cargo metadata --no-deps` | 0 | 4 members（world-domain、app-api、boundary-check、contracts-gen） | 仓库根 |
| `just generate` | 0 | 写出 `packages/contracts/src/generated/bindings.ts` | 仓库根 |
| `just check-generated` | 0 | `check-generated: OK`（无 diff） | 仓库根 |
| `just check-boundaries` | 0 | `boundary-check: OK modules=15 modules_present=6 packages=4 dependency_edges=2 npm_edges=0 files_scanned=20 violations=0` | 仓库根 |
| `just lint` | 0 | `cargo fmt --all --check` 无差异；`clippy --all-targets --all-features -- -D warnings` 无告警；`pnpm -r lint` 通过 | 仓库根 |
| `just test` | 0 | Rust 63 通过 / 0 失败（app-api 6、boundary-check 39 + cli 9、contracts-gen 6、world-domain 3）；TS 25 通过（contracts 12、studio 13） | 仓库根 |
| `just test-e2e` | 0 | `E2E SMOKE: PASS exe=studio-host.exe ready_in=2.71s startup_correlation=studio-1a1e0678933-0 command_correlation=studio-1a1e06789fe-1 exit=0` | 仓库根，真实桌面会话 |
| `just verify` | 0 | 六个阶段依次通过 | 开发树 |
| **干净 clone + `pnpm install --frozen-lockfile` + `just verify`** | **0** | clone 后 95 个文件、CR 字节数 0、`Done in 1.8s`、`just verify` 全绿 | `%TEMP%\wc-clean-021128` |
| `cargo test --all-targets`（`apps/studio/src-tauri` 内） | 0 | 6 单测（含 `adapter_passes_invalid_view_mode_through_untouched`） | 宿主 crate 独立 workspace |
| `cargo build --features custom-protocol` | 0 | `studio-host.exe` 14,128,640 B | `apps/studio/src-tauri` |
| 真实窗口（内嵌模式） | exit 0 | `studio: ready correlation_id=studio-1a1e0647b54-0 …`；`get_app_info ok correlation_id=studio-1a1e0647b8c-1 view_mode=studio`；hwnd 10684012 "WorldCreation Studio" 1296x839；`WM_CLOSE` → 0 | 真实 WebView2 窗口 |
| 真实窗口（dev 模式，Vite 127.0.0.1:1420） | exit 0 | 两次 `get_app_info ok`，UI 渲染，`WM_CLOSE` → 0 | 真实 WebView2 窗口 |
| 日志文件落盘 | 通过 | `%LOCALAPPDATA%\com.worldcreation.studio\logs\studio.log` 收到每条 ready/命令行（依赖显式 `log::logger().flush()`） | 真实窗口 |
| Windows 缺失 WebView2 守卫 | 10（预期不再 101） | 设错 `WEBVIEW2_BROWSER_EXECUTABLE_FOLDER` 后打印 `studio: fatal: panicked while creating the main window …`；未加 hook 前为 `panic at tauri-2.12.5/src/app.rs:1444:11` + exit 101 且无 stdout | 真实机器 |
| `tests/smoke/e2e-smoke.ps1`（缺产物） | 2 | 报缺可执行文件 | — |
| `boundary-check --self-test` | 0 | 9 例自测通过 | 仓库根 |

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| CAP-001 桌面启动、窗口、日志与错误诊断 | 覆盖（冷启动、命令往返、崩溃日志路径） | 上表真实窗口两行 + `studio.log` 落盘 + panic hook exit 10 |
| CAP-002 类型安全 IPC、事件、命令取消 | 部分覆盖：类型安全 IPC/命令往返已通；**事件与取消未实现**（本批无事件、无长任务） | 生成契约零 diff；`get_app_info` DTO 双向类型检查；负向 `INVALID_ARGUMENT` 由 Rust 单测覆盖 |
| CAP-003 设置、主题、语言、数据目录 | 部分覆盖：`data_dir` 已由 `get_app_info` 返回；**设置/主题/语言 UI 未实现** | `AppInfoDto.data_dir` 在 UI ready 态展示 |
| contract §8 正向：Overview 显示 app/contract 版本与数据目录 | 通过 | 真实窗口截图（`.tmp/final-window.png`）+ correlation id 与日志一致 |
| contract §8 正向：刷新命令后 DTO 更新、日志有 correlation ID | 通过 | dev 模式两次 `get_app_info ok`，correlation id 递增 |
| contract §8 边界：未知 command 参数被拒绝并返回稳定 code | 通过（Rust 单测层） | `adapter_passes_invalid_view_mode_through_untouched`：`code == "INVALID_ARGUMENT"`、correlation id 保留、线格式无 `details`。**未通过真实窗口走通**（UI 只发 `studio`） |
| contract §8 边界：手工改生成物时 `check-generated` 失败 | 通过 | 预置 `RemovedType.ts` 后重生成消失；篡改后 `git diff --no-index` 非零 → `check-generated` 报错退出 1 |
| contract §8 边界：world-domain 非法依赖 Tauri 时边界检查失败 | 通过 | 注入 `rusqlite` → exit 1 单条 VIOLATION；注入环 + `Instant::now()` → exit 1 三条；还原 → exit 0 |
| contract §8 边界：无 Tauri 环境 Rust 单测仍可跑 | 通过 | 宿主 crate 自带 `[workspace]` 表，根 workspace 4 成员不含 Tauri；根 `cargo test --all-targets` 不编译 wry/tao |
| 生成器确定性 | 通过 | 两次冷目录生成 SHA256 一致；无 BOM；CR 字节 0 |

## 5. 确定性和恢复

- Golden/hash：本批无世界状态，无 golden 快照。确定性可验的是**生成物可复现**：两次冷目录生成字节一致，干净 clone 上 `check-generated` 无 diff。
- 回放：不适用（JOB-0002 起）。
- 存档 round-trip：不适用。
- 故障注入：本批只做了启动期故障——WebView2 缺失时由 panic hook 转为 exit 10 并打印可 grep 的 `studio: fatal:`，避免 harness 静默挂死；`WORLDCREATION_STARTUP_TIMEOUT_MS`（默认 20000，下限 1000）用于窗口未出现的退出码 11。
- 未覆盖的边界：退出码 11 的看门狗路径**从未在真机触发**（窗口总在预算内出现），仅由单测覆盖下限逻辑；"窗口 label 在配置里缺失"分支同样未走到。

## 6. 偏差

1. **生成器选 `ts-rs` 12.0.1 而非 `tauri-specta` v2**（contract §7 允许）。原因：`tauri-specta` 2.x 未发稳定版（registry 上仅 1.0.2），specta 本体也只有 `2.0.0-rc.22`；`ts-rs` 稳定、直接读 serde 属性（`SCREAMING_SNAKE` → `"INVALID_ARGUMENT"`、`snake_case` → `"studio"|"headless"`、`skip_serializing_if` → `details?:`），无需额外运行时。影响：`packages/contracts` 仍是唯一 UI 契约源；命令调用不在生成物里包一层 typed wrapper，`apps/studio/src/appInfo.ts` 是**手写的**薄封装（只这一处允许）。这是可逆实现细节，不改 ADR-0001 边界。批准：主理人按 contract §7 授权条款决定。
2. **`docs/dependency-rules.json` 的 dev-tools 许可增加 `app-api`**。原因：`contracts-gen` 必须读它生成契约的 API 面，原规则 `allowed_dependencies: []` 与 contract §6.4 直接冲突。同一对象加 `allowed_dependencies_rationale` 字段（检查器把 `*_rationale` 当仅文档字段，其他未知键仍 `exit 2`）。
3. **rayon 改为机器强制**。`docs/02` §8.2 原写"JSON 目前不约束 rayon"，我按该节意图把 `rayon` 加入 `world-domain`/`world-ai`/`fate-engine` 的 `forbidden_technologies`，并把文档改为"已机器强制"。`world-sim` 的并行许可仍靠"不在 forbidden 列表"表达。
4. **新增 `.gitattributes`**（契约未列）：`core.autocrlf=true` 的机器上干净 clone 会让生成物出现 CR，从而让 `check-generated` 假红。已实测干净 clone 的 CR 字节数为 0。
5. **`apps/studio` 的 `test` 脚本从 `node -e "process.exit(0)"` 改为真 vitest**（第一版是假绿，另行纠正）。
6. **宿主 `devUrl` 由 Vite 默认 5173 改为 `http://127.0.0.1:1420`**，并给 `devCsp` 补 `ws/http 127.0.0.1:1420`；生产 CSP 保持严格（脚本不允许 `unsafe-inline`）。原因：`vite.config.ts` 固定了 host/port/`strictPort`。

## 7. 未验证与风险

- 未运行项及原因：
  - **NSIS 打包未验证**。`pnpm tauri build`（捆绑安装包）没有跑过——需要图标已就绪（已有）与 WebView2 bootstrapper 下载。contract §9 的完成定义只要求"E2E 真实启动 Studio"，故不阻塞，但**首发前必须补**。
  - **CI 的 desktop job 未在 GitHub 上真实跑过**（仓库未推送）。本地等价证据是 `just test-e2e` 的 PASS。`ubuntu-latest` 上的 4 个 job 逻辑已用本地等价命令验证，但同样是"本地等价"，不是"CI 真实绿"。
  - `pnpm tauri dev` / `pnpm tauri build` 未跑（用 `cargo build` + 手工 Vite 代替）。
  - 真实窗口下的 `INVALID_ARGUMENT` 未走通（UI 只发 `studio`）。
  - 截图能证明"UI 已就绪"，不能证明像素/布局/交互（`tests/smoke/README.md` 已写明这个边界）。
- 推断项：CI 五个 job 的分工与失败语义是按本地等价命令推的，不是从远端运行记录读出来的。
- 已知风险：
  - `tests/smoke/e2e-smoke.ps1` 把断言写在脚本里；若有人把脚本改成 `exit 0`，CI 会绿。缓解：只有这一个可评审文件，失败日志上传为 artifact。
  - `ts-rs` 生成的 TS 类型比 Rust 略宽：`schema_version` 是 `number`（非 `u32`）、`details?: JsonValue | null`、`AppInfoRequest.view_mode: string`（故意宽，让 API 层返回 `INVALID_ARGUMENT` 而不是靠类型系统拒绝）。
  - 边界面板有 4 条是文本近似而非结构分析：`cross_crate_relative_imports`、`ui_world_state_writes`、`sync_llm_in_tick`、`training_writes_live_world_db`；`generated_contracts_manual_edit` 委托给 `just check-generated`。
- 下一 job 必须处理的问题：
  - JOB-0002 需要 `Tick` 之外的确定性内核（RNG 向量、canonical/二进制编码二选一、`world-math`）——本批的 `world-domain` 是占位，接口面够用但**尚无 `SystemMeta`/`stage`**。
  - 补上"领域 crate 出现 `tokio::spawn`/`Runtime::new`/`block_on` 即失败"的检查（docs/01 §3.1 要求，boundary-check 已实现 deterministic-async 规则，但规则表在检查器内而不是 JSON 里）。

## 8. 安全与性能

- 权限/工具/路径：`apps/studio/src-tauri/capabilities/default.json` 只授 `core:default`，窗口限定 `main`；未启用 `fs`/`shell`/`http` 插件；未安装 `@tauri-apps/plugin-log`（Rust 插件在用，前端无 `log:*` 权限）。数据目录由 `app_api` 给出，前端不做路径拼接。
- 敏感数据：日志只写 correlation id、版本、数据目录，无用户内容；未引入任何密钥。
- 性能是否达到 contract 目标：本批无世界状态、无性能目标（contract 未列）。可记录的实际数字：生产构建 `dist` JS 226.78 kB（gzip 70.99 kB）、CSS 2.44 kB；`studio-host.exe` 14.1 MB（debug）；冷启动到 `studio: ready` 1.28–2.71 s（debug 构建，未预热，3 次运行）。
- 若未达到：不适用。**注意**：以上启动数字是 debug 二进制，不能当作发布性能。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes（限：模块骨架、契约生成链、边界检查、just 命令契约、错误码与 correlation id 约定）。
- 标记 completed 的依据：contract §8 的 7 条命令在开发树与**干净 clone** 上退出码均为 0；§8 的 4 条边界项逐条有实测（除"真实窗口下的 INVALID_ARGUMENT"仅有单测）；E2E 真实启动窗口并完成命令往返。
- 回滚点：初始提交 `2f243fc`（本批全部为新增，`git revert` 即回到蓝图文档状态）。
- 需要重新评估的 ADR/未决事项：ADR-0001 无需改（生成器切换被 contract §7 预先授权）。新的未决项：是否在首发前把 NSIS 打包纳入 CI（建议 JOB-0013）；`ts-rs` 的窄化是否需要手写 `schema_version: u32` 覆盖（建议 JOB-0002 一并定）。