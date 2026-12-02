# quality-gate-cleanup 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | completed（`just verify` 被本机宿主环境的 1 条测试阻断，其余门禁与同一套全量测试的跳过版均通过） |

## 1. 结果

- 状态：completed
- 完成时间：2026-12-02
- 对应 contract：`jobs/quality-gate-cleanup/contract.md`
- 结论：contracts 冻结类型测试恢复为 30/30，前端 86 个测试文件 / 1,299 条测试通过；IPC 44、系统 53、世界页 7 分区、语义组 5 组等计数已在代码、状态真源与活跃文档中对齐；删除 `_being_at` 后 `world-sim` 编译与全量 Rust 测试通过；新增 `docs/20-current-implementation-map.md`，并把源码计数交叉校验接进 `doc-status-check`。没有改变世界行为、schema、快照、RNG、tick 顺序或命令裁决。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `packages/contracts/src/contract.test.ts` | `FROZEN_EXPORTED_TYPES` 从 109 补到 117，加入 8 个已生成类型 | 冻结集合与 `bindings.ts` 不一致导致 contracts 测试红 |
| `docs/status.json` | `tauri_ipc` 43 → 44 | 与 `generate_handler!` 实际 44 条对齐 |
| `README.md` | IPC 44、世界页 7 分区、移除 18 个冻结类型旧数字、文档索引加 `docs/20` | 清除当前事实漂移 |
| `AGENTS.md`、`HANDOVER.md` | IPC 43 → 44 | 同上 |
| `docs/07-studio-ui-and-projection.md` | IPC 43 → 44，并链接 `docs/20` | 同上 |
| `docs/17-design-baseline-audit.md` | 加“历史快照”提示，指向 `docs/20` 和 `docs/status.json` | 防止把停在 R31/R54 的审计当现状 |
| `docs/20-current-implementation-map.md` | 新建前端/后端 as-built 地图与目标 IA 映射 | 补上此前缺失的统一实现总账 |
| `apps/studio/docs/world-page-ia.md` | 8 → 7 分区，补“地图”行，测试读数改为 86 / 1,299 | 与 `WORLD_SECTIONS` 对齐 |
| `apps/studio/src/pages/world/sections.ts` | 分区 6 → 7，语义组 4 → 5，修正“从 8 个塌成 6 个” | 代码注释与真实常量对齐 |
| `apps/studio/src/pages/world/WorldTabs.tsx` | 分区 6 → 7，语义段 4 → 5 | 同上 |
| `apps/studio/src/pages/world/WorldPulse.tsx` | 分区 6 → 7 | 同上 |
| `apps/studio/src/pages/world.css` | 两处分区地图/分组注释 6 → 7、4 段 → 5 段 | 清理同一 IA 残留注释 |
| `apps/studio/src-tauri/src/lib.rs` | 顶部注释“四十条命令” → “四十四条命令” | 与 `generate_handler!` 对齐 |
| `crates/world-sim/src/systems/mod.rs` | 顶部注释 48 → 53 个系统 | 与 `ALL_META` 对齐 |
| `crates/world-sim/src/politics/dynasty.rs` | 删除无调用点的 `_being_at`，并移除遗留 `id_at` 导入 | 删除生产死代码 |
| `tests/performance/src/measure.rs` | 注释 48 → 53 个系统 | 与注册表对齐 |
| `tools/dev/doc-status-check/main.mjs` | 新增 `generate_handler!` 与 `ALL_META` 源码计数交叉校验；新增 `docs/20` 校验；旧计数加入 forbidden 模式 | 防止 status/文档与源码再次脱节 |
| `jobs/quality-gate-cleanup/contract.md`、`progress.md`、`verification.md` | 新建/回填 | 本批契约、进度与证据 |

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `pnpm -r test` | 0 | contracts 30/30；studio 86 files / 1,299 tests；总耗时 49.34 s | Windows；Node v22.23.2；pnpm 9.15.0 |
| `pnpm -r lint` | 0 | contracts / studio 的 `tsc --noEmit` 均 Done | 同上 |
| `cargo fmt --all --check` | 0 | 无 diff | Rust 1.96.0 |
| `node tools/dev/doc-status-check/main.mjs` | 0 | `PASS (67 checks across 8 files; baseline R84, updated 2026-12-02)` | Node v22.23.2 |
| `just check-generated` | 0（47.9 s） | `contracts-gen` 写出 `.tmp/generated`，与 `packages/contracts/src/generated` 无 diff | 仓库内新 target |
| `just check-boundaries` | 0 | 28 modules / 25 packages / 0 violations；898 files scanned | 同上 |
| `just check-repo-map` | 0 | `164 行, 与生成器字节一致` | `just verify` 内 |
| `just check-assets` | 0 | 15 个 JSON 文件 / 117,280 bytes 校验通过 | `just verify` 内 |
| `just kernel-vectors` | 0 | 50 vectors / 4,086 bytes | `just verify` 内 |
| `just world-golden` | 0 | 234 vectors / 33 archetype-seed worlds | `just verify` 内 |
| `just lint` 阶段 | 通过（随后进入测试） | `cargo fmt`、`cargo clippy --all-targets --all-features -- -D warnings`、`pnpm -r lint`、ruff、UI class 检查均未阻断 | `just verify` 内 |
| `cargo check -p world-sim --lib` | 0（6.3 s） | 使用仓库内 `.tmp/audit-target`；无 warning | Rust 1.96.0 |
| `cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip ... --test-threads=1` | 0（624.4 s） | **208 段 / 4,241 passed / 0 failed / 9 ignored / 4 filtered** | 跳过 4 条仓库文档已列出的宿主环境测试 |
| `just test-python` | 0（33.19 s） | **704 passed / 1 skipped** | 系统 Python 3.15.2；ruff 0.16.10 |
| `just verify` | 1（215.7 s；二次 159.9 s） | 两次都在 `cargo test` 的 `mcp-client` `the_child_receives_only_the_variables_the_spec_names` 处失败；子进程环境为 `["ComSpec","PATH","SBOX_SHARED_DATA_NAME","SystemRoot"]`，白名单只允许 3 个。第二次先在启动 `just verify` 的子进程环境里移除 `SBOX_SHARED_DATA_NAME`，测试仍看到它，说明变量由本机沙箱在创建测试进程时重新注入 | 本机沙箱注入 `SBOX_SHARED_DATA_NAME`；见 §7 |

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| 无新增 CAP；不升级 D 级 | N/A | 本批只做质量/文档收口 |
| contracts 冻结类型 | 30/30 通过 | `pnpm --filter @worldcreation/contracts test` |
| 前端世界页 IA | 86 files / 1,299 tests 通过 | `pnpm -r test`；`worldIa.test.tsx` 仍以全等断言检查 7 项 |
| `world-sim` 死函数删除 | 编译通过 | `cargo check -p world-sim --lib`；全量 Rust 测试 |
| 文档计数一致性 | 67 checks / 8 files 通过 | `doc-status-check`；新增源码交叉校验 |

## 5. 确定性和恢复

- Golden/hash：`just world-golden` 234 条通过；没有改世界状态或系统注册表，哈希基线未变。
- 回放：本批不触碰回放路径；`world-sim`/`worldctl` 测试随全量测试通过。
- 存档 round-trip：本批不改快照格式；相关测试随全量测试通过。
- 故障注入：本批不涉及；未运行。
- 未覆盖的边界：没有启动真实桌面窗口做 UI 交互；本批只改注释与文档，未改页面行为。

## 6. 偏差

- 与 contract 的范围偏差：额外修改了 `apps/studio/src/pages/world.css` 的两处注释，并把该路径补进 contract 的 owned paths；原因是发现同一 IA 还残留“六个分区/四段语义”的旧注释，属于同一问题的收口，不改变行为。
- 另一处必要修正：删除 `_being_at` 后 `id_at` 成为未使用导入，编译检查立即给出 `unused import` 警告，因此同文件移除该导入；未扩大行为范围。
- 为什么：这两处都是本批已确认漂移/死代码的直接后果，不处理会留下新的红项或误导注释。
- 对架构/依赖/数据格式的影响：无；未新增依赖、未改 schema/快照/RNG/tick。
- 谁批准：用户已要求“把他们解决了吧”，本批在自己声明的质量收口范围内执行；没有扩大到产品 backlog。

## 7. 未验证与风险

- 未运行项及原因：完整 `just verify` 在 `mcp-client` 的环境白名单测试处失败，原因是本机沙箱向子进程注入 `SBOX_SHARED_DATA_NAME`，而测试的 3 项白名单不含它。第二次运行前已在一个保留沙箱的父进程中移除该变量、再启动 `just verify`，测试进程仍收到它，确认是宿主在创建进程时重新注入，不是测试代码或本批改动造成。仓库 `AGENTS.md` §4.1 已把该测试列为本机 4 条已知跳过之一；按该文档的跳过参数重跑，208 段 / 4,241 passed / 0 failed / 9 ignored / 4 filtered，说明失败不是本批代码回归。
- 推断项：`docs/20` 的目标 IA → 实际入口映射来自当前 `App.tsx`、`PAGES`、`WORLD_SECTIONS` 与 `generate_handler!` 的静态核对；没有用真实用户走查验证每个入口的可达性。
- 已知风险：`docs/20` 与 `docs/status.json` 的计数已被 `doc-status-check` 校验；若后续新增 IPC/系统，必须同步更新，否则门禁会红。
- 下一 job 必须处理的问题：Agent 聊天/规划、5 个未交付 CAP、`S6-E15`/`S7-E15`、57 个宇宙层 D1、Training/Settings/Import 的产品 IA 取舍。

## 8. 安全与性能

- 权限/工具/路径：只读写仓库内文件；没有读取凭据、没有联网请求、没有改用户目录。
- 敏感数据：无。
- 性能是否达到 contract 目标：本批无运行时性能变更；`just check-boundaries` 与全量测试的耗时已记录，但不作为性能基线。
- 若未达到：不适用。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes；可依赖 `docs/20-current-implementation-map.md`、更新后的 `docs/status.json` 与本文件。
- 标记 completed 的依据：contracts 30/30、前端全量测试通过、`doc-status-check` 通过、`check-generated` / `check-boundaries` / golden / kernel 通过、`world-sim` 编译通过、全量 Rust 测试（按本机已知 4 条跳过）4,241 passed / 0 failed。
- 回滚点：`39fabf4`；按本文件 §2 的文件清单逐项 `git checkout` 即可回退，不涉及世界数据迁移。
- 需要重新评估的 ADR/未决事项：无新增 ADR；`docs/07` 的目标 IA 与实际入口是否合并为一份“目标 → 实际”文档，留给后续产品 IA 决策。
