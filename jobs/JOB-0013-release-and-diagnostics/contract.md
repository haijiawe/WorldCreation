# JOB-0013-release-and-diagnostics 契约

## 1. 身份与状态

- job_id：JOB-0013-release-and-diagnostics
- 状态：**in progress（partial）**——切片 A（导入导出，CAP-079/093/097）与切片 C（打包升级回滚，CAP-116）已交付 2026-11-16，见 `verification.md` §1–§10 与 §11；切片 B（诊断与指标，CAP-114/115）**部分交付 2026-11-16**——库层采样/脱敏/计数器/错误环已实现并有测试（见 `verification.md` §12）；诊断包 `.wcdiag` 导出、`diagnostics.enabled` 开关、日志/trace 接线与 UI 未做。**本批次未收口，不得因切片 A、C 交付而标 completed**
- owner：主理人（契约、接缝、集成、最终验收）+ x3b-export-import（切片 A）+ x3c-packaging（切片 C）
- 开始日期：待定
- 依赖 job：JOB-0001（骨架与打包）、JOB-0001A（NSIS）、JOB-0004（会话与投影）、JOB-0005（模型状态与 trace 关联）、JOB-0009（世界卡内容）、JOB-0010（命盘导出）、JOB-0011（诊断与 trace）
- 可并行：切片 A（导入导出）、切片 B（诊断与指标）、切片 C（打包与升级）三组互不共享文件，可同时派发

## 2. 目标

这是**发布批次**，不是新功能批次。它只做三件事，以及一件必须诚实的事：

1. **切片 A — 世界卡与资产导入导出**（CAP-079 / CAP-093 / CAP-097）：世界、角色卡、命盘报告能导出成文件，再由**另一个进程**导入回来，且导入后状态与导出前逐字节一致。
2. **切片 B — 诊断与指标**（CAP-114 / CAP-115）：资源采样、结构化诊断包导出、trace 关联、错误面板；**采样准确、脱敏、可关闭**。
3. **切片 C — 打包、升级、回滚**（CAP-116）：干净机安装、sidecar/模型路径解析、升级保留用户数据、回滚可回到上一版。
4. **诚实的那件事**：把「本机无法取证的部分」写成一条门禁能读的清单，而不是在验收文档里含混过去。跨平台一致性（D1/OPEN-17）与 GitHub Actions 从未真跑这两件事，**必须**出现在 `verification.md` 的未验证段，且 `docs/09` 的 OPEN-17 不得被改成「已确认」。

**出口标准（`docs/03`）**：全量 AC 通过；干净机安装、导入导出往返、升级回滚、诊断脱敏各有真实证据；未取证项逐条列明。

## 3. 非目标

- 不做新玩法、新系统、新视图。任何「顺手加个 X」都不属于本批次。
- 不重写打包链（JOB-0001A 已冻结 NSIS 方案）。
- 不做代码签名证书（本仓无证书，且申请证书属于工作区外副作用）。
- 不做自动更新服务器（同上：需要外部基础设施）。
- 不实现 CAP-098（AI 世界生成工具）——它仍是唯一明确未交付的能力，留给后续批次。
- 不改 `docs/dependency-rules.json` 的既有 module 边界，除非切片 B 需要新模块（届时按第 0 步先改契约）。

## 4. 冻结接缝

### 4.1 导出文件格式

导出物是一个**目录**，不是单文件：

```
<name>.wcexport/
  manifest.json      # 唯一入口，见下
  world.json         # WorldState 的 canonical JSON（人类可读，不是权威存储）
  world.wcsnap       # 权威快照字节（与 world.json 必须一致，导入只用这一份）
  chart/*.json       # 命盘报告（可选，CAP-097）
  cards/*.json       # 角色卡（可选，CAP-079）
  assets/**          # 引用的内容资产副本（可选，CAP-093）
```

`manifest.json` 冻结字段：

```json
{
  "schema_version": 1,
  "export_kind": "world" | "character" | "chart" | "world_with_assets",
  "exported_by": "<app version>",
  "exported_at_tick": "<decimal string>" | null,
  "world_id": "<32 hex>",
  "snapshot": { "path": "world.wcsnap", "payload_hash": "<64 hex>", "payload_len": 123, "schema_version": 2 },
  "content_dataset_version": 1,
  "content_hash": "<64 hex>",
  "files": [ { "path": "world.json", "sha256": "<64 hex>", "bytes": 123 } ]
}
```

规则：
- `exported_at_tick` 是**世界 tick**，不是墙钟；没有世界时写 `null`。**禁止**写入 `Instant::now()`/`SystemTime::now()` 的读数。
- `files[]` 必须覆盖除 `manifest.json` 自身外的每个文件，`sha256` 与 `bytes` 必须与磁盘一致。
- `snapshot.payload_hash` 必须等于 `world.wcsnap` 头里的 `payload_hash`；两者不一致 → 导出失败，不写半成品。
- 导入**只信 `world.wcsnap`**：`world.json` 是给人看的，导入时若两者不一致，以快照为准并**在结果里报告差异**（`import_report.json_mismatch = true`），不静默忽略。

### 4.2 导入的路径安全（CAP-093 的验收核心）

- 导入必须先读 `manifest.json`，再**只按 `files[]` 打开文件**；不得扫描目录、不得跟随清单外的条目。
- 拒绝：绝对路径、`..` 段、盘符、UNC、符号链接/junction、大小写不敏感重名（Windows 上 `A.json` 与 `a.json` 不能共存）、单文件超过 512 MiB、总解压超过 2 GiB。
- 拒绝时退出码 2（用法/输入错误），错误码 `INVALID_ARGUMENT`，`details.reason` 必须是机器可读的短串（`path-escape` / `symlink` / `case-collision` / `too-large` / `not-a-directory`）。
- 测试必须包含**真实构造的恶意包**（`../` 逃逸、junction、大小写碰撞），每条一个用例，且断言「拒绝」而不是「清理后继续」。

### 4.3 诊断包（CAP-114）

`export_diagnostics` 产出一个 `.wcdiag/` 目录：

```
diagnostics.json    # 环境、版本、计数、最近错误
logs/*.log          # 脱敏后的日志尾部（默认每文件最多 2 MiB，最多 5 个）
resource.json       # 采样：RSS、句柄数、世界数量、快照字节总量
```

规则：
- **必须脱敏**：API 密钥、绝对用户路径（`C:\Users\<name>` → `%USERPROFILE%`）、模型 GGUF 绝对路径、`base_url` 的 userinfo。
- 必须能被**关闭**：`diagnostics.enabled = false` 时不采样、不写日志文件，但 `diagnostics.json` 仍可导出（写明「采样已关闭」）。
- `resource.json` 的采样不得在 tick 路径上读时钟；时间戳只能来自世界 tick 或显式的诊断会话。

### 4.4 指标与 trace 关联（CAP-115）

- 每条错误与每个模型调用记录都必须带 `correlation_id`，且该 id 必须能在日志里被 `grep` 到（JOB-0001 已建立格式）。
- 指标是**计数**，不是时序采样：`proposal.accepted/rejected/expired`、`model.calls/failures/empty_completions`、`projection.pages`、`save.commits`。禁止把延迟直方图放进世界状态。
- 错误面板只读这些计数 + 最近 N 条错误；不得引入第二个错误来源。

### 4.5 打包与升级（CAP-116）

- 安装包沿用 JOB-0001A 的 NSIS 方案与 `verify-installer.ps1`；本批次只追加三件事：
  1. **升级**：先装 v1、造一个世界、再装 v2，断言世界仍在、`schema_version` 正确、旧存档要么被接受要么被明确拒绝（不静默损坏）。
  2. **回滚**：装回 v1，断言 v1 拒绝 v2 存档并说明原因（`SNAPSHOT_VERSION_UNSUPPORTED`），且**不删除**用户数据。
  3. **sidecar/模型路径**：干净机（无 `WORLDCREATION_*` 环境变量）启动时，模型路径解析必须给出可诊断的失败，而不是崩溃。
- `mainBinaryName`（当前 `studio-host.exe` vs 产品名 `WorldCreation Studio`）在本批次**收口为一个决定**：改名或保留并在 README 说明。改名会让 JOB-0001A 的脚本与冒烟门禁的 exe 路径断言一起改，属可控成本。

## 5. 文件归属

| 单元 | 只许改 |
|---|---|
| a-export-import | `crates/app-api/src/export/**`、`crates/app-api/src/import/**`、`crates/app-api/tests/export_*.rs` |
| b-diagnostics | `crates/app-api/src/diagnostics/**`、`apps/studio/src/diagnostics/**`、`crates/model-client/src/redact.rs`（仅当需要复用） |
| c-packaging | `tests/packaging/**`、`apps/studio/src-tauri/tauri.conf.json`（仅 `mainBinaryName`）、`apps/studio/src-tauri/capabilities/**` |
| 主理人 | `docs/**`、`jobs/**`、`justfile`、根 `Cargo.toml`、`docs/dependency-rules.json` |

禁止：改 `crates/world-sim/**`（CAP-079/093/097 都不需要动模拟器）、改 `assets/**`、改别人单元的测试。

## 6. 验收命令

```
just verify                      # 必须 exit 0
just test-replay                 # 必须 exit 0
just test-fault-injection        # 必须 exit 0（Windows）
just test-e2e                    # 必须 exit 0（或 -Rebuild 后 exit 0）
just test-model-e2e              # 真实模型：有二进制则 exit 0，没有则 exit 3 并如实记录
just check-assets                # 必须 exit 0
cargo test --workspace --all-targets
pnpm -r test
pwsh -NoProfile -File tests/packaging/verify-installer.ps1
pwsh -NoProfile -File tests/packaging/upgrade-rollback.ps1    # 本批次新增
pwsh -NoProfile -File tests/export/round-trip.ps1             # 本批次新增
```

## 7. 退出码约定

- 0 成功；1 断言失败；2 用法/输入非法（含恶意包）；3 环境不可用（缺安装包、缺模型、非 Windows）。
- 与 JOB-0001A/JOB-0005 一致：**环境不可用不等于通过**，必须落在 3 且打印 `SKIPPED:` 或 `UNAVAILABLE:`。

## 8. 必须存在的变异

1. 导入时信任清单外的目录扫描 → 恶意包用例必须变红。
2. 导出时 `files[]` 漏掉一个文件 → 哈希校验必须变红。
3. 诊断包不过滤 `%USERPROFILE%` → 脱敏测试必须变红。
4. 升级时删除旧世界目录 → 升级测试必须变红。
5. `exported_at_tick` 写成墙钟读数 → 确定性扫描或金样必须变红。

## 9. 回滚点

本批次开始前的最后一个 commit。打包相关文件的回滚必须同时回滚 `tests/packaging/**`，否则门禁会因为脚本期望与实际产物不符而红。

## 10. 已知无法在本机取证的部分（必须写进 verification.md，不得省略）

1. **跨平台确定性（OPEN-17 / D1）**：本机无 WSL 发行版、无 docker、`git remote` 为空，Linux/macOS 上的 snapshot hash 从未验证。该结论只能标「未验证」，不得标「通过」。
2. **GitHub Actions**：`.github/workflows/ci.yml` 从未在真实 runner 上跑过。本地 CI 等价（`local-ci-equivalence.ps1`）是替代证据，不是同一件事。
3. **代码签名与自动更新**：无证书、无更新服务器。
4. **干净机**：本机已有 WebView2 与运行时；「干净机安装」只能在同一台机器上模拟（卸载后重装），不能证明目标机缺依赖时的行为。
5. **安装包字节可复现**：JOB-0001A 已证明同源码两次产出不同 SHA-256（makensis/PE 时间戳），门禁只能断结构。
