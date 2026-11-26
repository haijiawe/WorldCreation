# JOB-0013 全量验收与发布 —— 验收记录

| 项 | 值 |
| --- | --- |
| 判定 | **partial**（切片 A/C 已交付，切片 B 未开工） |

> **绑定提交：`e78b3e4`**（"Land nine batches: model sidecar, universe, economy, society, cognition, fate, agent, training, release"）。
> §3 的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0，4 条金样）、`just test-fault-injection`（exit 0，3/3 窗口 PASS）、`just test-e2e-rebuild`（exit 0，新鲜度门禁通过、真实窗口 `list_worlds` 往返）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 1743 passed / 0 failed / 4 ignored。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-domain/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

## 1. 结果

**本批次 `partial`：切片 A（导入导出）与切片 C（打包升级回滚，CAP-116）已交付**；
切片 B（诊断与指标，CAP-114/CAP-115）尚未开工，因此不得因为本文件存在而认为 JOB-0013 收口。

切片 A 的三项能力按注册表验收列逐条判定：

| CAP | 判定 | 依据 |
|-----|------|------|
| CAP-079 世界卡导入导出 | **部分** | 世界的导出/导入已可跨进程 round-trip 且 `state_hash` 保持；**角色卡与可编辑「世界卡」未实现**（无卡片 schema、无创建/编辑 UI） |
| CAP-093 资产/文件导入导出 | **部分** | 路径安全全项落地、完整性由 `files[]` sha256 保证、失败导出不碰既有目标；**但导出包里只有 `world.wcsnap` 与 `world.json` 两个文件**，`chart/`、`cards/`、`assets/` 尚无生产者 |
| CAP-097 命盘/报告/世界摘要导出 | **未交付** | 命盘计算（JOB-0010）已交付，但没有任何导出/打印路径 |
| CAP-116 安装、便携包、升级、回滚 | **部分** | 真实 NSIS 包安装/卸载、升级后回滚、干净机首启三条门禁全绿（§11）；**回滚腿是模拟的、无代码签名、无自动更新、便携包未做、安装包字节不可复现** |

## 2. 变更清单

新增（`crates/app-api`）：

- `src/export.rs`（612 行）——`export_world` / `import_world` 的编排与报告
- `src/export/hash.rs`（386）——`content_hash` 的规范化计算
- `src/export/manifest.rs`（519）——`manifest.json` 的读写与逐文件校验
- `src/export/paths.rs`（574）——导入路径安全
- `src/export/import.rs`（341）——导入落地
- `src/export/report.rs`（70）——`ExportReport` / `ImportReport`
- `tests/export_round_trip.rs`（688）、`tests/export_import_safety.rs`（519）
- `tests/release/round-trip.ps1`（336，CRLF）、`tests/release/README.md`（96，LF）

修改：`crates/app-api/src/lib.rs`（模块声明与 re-export）、`apps/studio/src-tauri/src/lib.rs`（宿主命令
`export_world`/`import_world`）、`tools/dev/contracts-gen/src/main.rs` 与
`packages/contracts/src/contract.test.ts`（`FROZEN_EXPORTED_TYPES` 16 → **18**，新增 `ExportReport`、`ImportReport`），
以及重生成的 `packages/contracts/src/generated/bindings.ts`。

## 3. 实测证据

主理人亲自复跑（`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-main`）：

| 命令 | 结果 |
|------|------|
| `cargo test -p app-api --all-targets` | **143 passed**（70 + 2 + 12 + 11 + 8 + 19 + 21），0 failed |
| `cargo clippy -p app-api --all-targets --all-features -- -D warnings` | exit 0 |
| `cargo fmt -p app-api -- --check` | exit 0 |
| `just check-generated` | `check-generated: OK` |
| `pnpm -C packages/contracts test` | **27 passed** |
| `python jobs\\JOB-0000B-doc-fixes\\tools\\rerun-checks.py` | 六项全 PASS |
| `pwsh -NoProfile -File tests\\release\\round-trip.ps1` | exit 0：`IMPORTED: world 060…000 tick 777 revision 12 json_mismatch false state_hash fd2987a221decaadfac3ccb401edb1297bb330e5fbfc4367256dd722744813de` / `round-trip: OK (export -> delete -> import preserved state_hash)` |

`round-trip.ps1` 是**跨进程**的：进程 1 造一个世界（seed 6 "Fornax"、tick 777、revision 12）→ 导出 → 写 report；
ps1 自己删掉原世界；进程 2 先断言原世界不存在 → 导入 → 重开 session → 比较 `state_hash`。
这条比同进程内存往返强：它真的把状态落过盘、跨了进程边界。

## 4. 行为覆盖

**导出目录格式**（冻结接缝 §4.1）：`<name>.wcexport/` 下 `manifest.json` 是唯一入口，`world.json` 是人读镜像，
`world.wcsnap` 是权威载荷。`content_hash = sha256("wcexport/1\\n{kind}\\n{world_id}\\n" + 按 path 排序的 "{path}\\t{sha256}\\t{bytes}\\n")`。
`schema_version` 读 `world_store::SUPPORTED_SCHEMA_VERSIONS`，**不硬编码**；`exported_at_tick` 只写世界 tick（不读墙钟）。

**导入路径安全**（CAP-093 的核心，逐项都有测试）：绝对路径、`..` 上溯、Windows 盘符、UNC 前缀、
符号链接、大小写碰撞、单文件 > 512 MiB、总量 > 2 GiB——全部拒绝，原因码是闭集
`path-escape|symlink|case-collision|too-large|not-a-directory`。
导入已存在的 `world_id` → `INVALID_ARGUMENT`，且**不带** `details.reason`（reason 闭集只服务路径安全，不混用）。

**完整性**：`manifest.json` 声明每个文件的 sha256 与字节数，导入时逐文件校验；
`world.json` 与快照解析出的状态不一致时 `json_mismatch: true`（作为报告字段，不是静默通过）。

**失败原子性**：导出先写临时目录再改名，失败时**不碰**既有目标目录。

## 5. 确定性和恢复

同一世界导出两次得到相同 `content_hash`（清单按 path 排序、不写墙钟）。
跨进程 round-trip 的 `state_hash` 逐字节相等（`fd2987a2…`），即「导出 → 删除 → 导入」不改变世界状态。
`report`/`manifest` 的所有字段排序稳定（`files[]` 按 path 升序）。

## 6. 偏差

1. **`files[]` 当前恒为 2 项**（`world.wcsnap` + `world.json`）：`chart/`、`cards/`、`assets/` 目录已预留但无生产者。
   这让 CAP-093「打包美术等附带资源」没有被真正走过。
2. **`INVALID_ARGUMENT` 不带 `details.reason`**（已存在的 `world_id`）：`reason` 闭集只服务路径安全，混用会让人误判来源。
3. **`exported_at_tick` 只写世界 tick**，不写 `SystemTime`——遵守确定性红线（领域侧不读时钟）。
4. **`FROZEN_EXPORTED_TYPES` 精确比较到完整清单**（18 个），任何新增导出类型都会让 contracts 测试变红，这是故意的。
5. `round-trip.ps1` 依赖测试二进制里的具体测试名（`export_…`），是**脆弱耦合**：重命名测试会静默降级这个脚本的强度。

## 7. 未验证与风险

- **跨机器/跨平台确定性未取证**：round-trip 只在本机同一棵树上跑过；无 CI、无 WSL、无 docker。
- **大包边界只测了清单声明值**：>512 MiB 单文件、>2 GiB 总量没有真造出这么大的文件来跑。
- **旧 schema 降级未实测**：包里 `schema_version` 不被当前版本支持时的拒绝路径没有端到端用例（只有单元级）。
- **无 UI 端到端**：只有 app-api 命令层与宿主命令登记，没有 `tauri::test` 的 IPC 调用。
- 角色卡 / 世界卡的创建与编辑完全未实现（CAP-079 因此只能判部分）。

## 8. 安全与性能

路径安全是这批的主要安全面，逐项拒绝（见 §4）。此外：导入不执行包内任何内容（只读文件与字节）、
不跟随符号链接、大小写碰撞检测覆盖 Windows 的大小写不敏感文件系统。
性能未做基准：导出/导入的耗时与包大小线性相关，未纳入 C1 基线。

## 9. 关闭

允许后续 job 依赖：`ExportReport`/`ImportReport` 与 `.wcexport` 目录格式已冻结，可被切片 B 的诊断包复用同一套清单校验。
**不得**据本文件把 JOB-0013 标为完成——切片 B、C 未交付。
回滚点：`05a1593`。

## 10. 变异证明

私有副本 + 私有 target，每条后 `cargo clean -p app-api`；真树零改动，还原后 SHA-256 三份全等。

| # | 变异 | 结果 |
|---|------|------|
| M1 | 去掉 `files[]` 的 sha256 校验 | `tampered_human_readable_file_is_refused` FAILED，打印 `json_mismatch: true, file_count: 2` |
| M2 | 允许 `..` 逃逸 | `parent_directory_escape_is_refused` FAILED，`file_count: 3` |
| M3 | 去掉临时目录 + 改名 | `failed_export_never_touches_an_existing_destination` FAILED |

M1 用的篡改是**等长**替换（`Lynx` → `LYNX`）：字节数检查挡不住，只有 sha256 能抓——这正是 M1 存在的理由。

**M2 的第一版是假变异（必须记录）**：只删掉 `..` 检查时 11 个测试**全绿**，因为那条路径先撞上了另一条
「组件以点结尾」的规则。把它改成真正的逃逸路径后才见红。教训与 JOB-0003 的「变异不可编译等于没证」同类：
**变异必须证明它真的改动了被观测的那条判定**，而不是碰巧被另一条规则挡住。


## 11. 切片 C：打包、升级与回滚（CAP-116）

### 11.1 门禁（全部冷启动，工作区无既有 target）

| 脚本 | 耗时 | 末行 / 关键摘要 |
|------|------|------------------|
| `tests/packaging/verify-installer.ps1` | 124 s | `PACKAGING: PASS installer=…WorldCreation Studio_0.1.0_x64-setup.exe size=3888692 sha256=D5B6B657…761E0` |
| `tests/packaging/upgrade-rollback.ps1` | 131 s | `upgrade=0.1.0->0.1.1 world=28e5d814bf44129500bb7b3021133eb1 schema_version=4 rollback=SNAPSHOT_VERSION_UNSUPPORTED rollback_simulated=yes mutation=none killed_pid=28776,3872,4100 registry_key_removed=True left_behind=0 freed=13.4 MiB` |
| `tests/packaging/clean-machine.ps1` | 7 s | `install=pass data_dir=C:\Users\Administrator\AppData\Roaming\com.worldcreation.studio created=True env_stripped=0 sidecar_error=NotFound ai_mode=disabled->no_model webview2=157.0.4341.46` |

变异腿：`upgrade-rollback.ps1 -Mutation upgrade-deletes-world` → **exit 1**（16 条断言红）。
环境不可用（构建超时）→ **exit 3**（`SKIPPED: the 0.1.0 NSIS build timed out after 5.2 s`），
按约定 3 不是通过。

### 11.2 新增与修改

新增：`tests/packaging/{upgrade-rollback.ps1, clean-machine.ps1, lib/evidence-common.ps1, harness/Cargo.toml, harness/src/main.rs}`。
harness 的 `Cargo.toml` 自带 `[workspace]` 空表，**故意不是 workspace 成员**——否则会被
`docs/dependency-rules.json` 的边界检查当成新模块。
修改：`tests/packaging/README.md`。
**未动**：`verify-installer.ps1`、`local-ci-equivalence.ps1`、`tauri.conf.json`、`capabilities/**`、任何 `crates/**`。

### 11.3 `mainBinaryName` 的决定

**保留 `studio-host.exe`，不改名**（`tauri.conf.json` 本来就没有 `mainBinaryName` 键）。
改名须同步修改 `tests/smoke/e2e-smoke.ps1`（不在本切片可写范围），而对 CAP-116 零收益。
这条决定与理由已写进 `tests/packaging/README.md`。

### 11.4 哪些是真、哪些是模拟（必须留在记录里）

**真实**：NSIS 安装包本体、安装/卸载、注册表键、`studio-host.exe` 真实进程、`worldctl`、`world-store` 装/读、
`app-api` 的导出、WebView2 版本探测。

**模拟**：
1. **回滚腿整体是模拟**。仓库里没有「`SUPPORTED_SCHEMA_VERSIONS` 更窄」的旧二进制，
   做法是把 `.wcsnap` 55 字节头偏移 11 处的 LE u32 改成 `999`，让当前二进制拒绝它。
   gates 在打印时会标 `! SIMULATED`，摘要里带 `rollback_simulated=yes`。
   因此这证明的是「**拒绝路径不删数据**」，不是「旧版本真的能装回新存档」。
2. **「升级」是声明的版本差**：0.1.1 用 `tauri build --config '{"version":"0.1.1"}'` 从同一份源码构建，
   不是两个不同提交的产物。

### 11.5 偏差与契约↔实现的矛盾

1. **host 从不 spawn sidecar**（`SidecarConfig::discover` / `SidecarHandle::spawn` 在宿主里没有调用方）。
   因此「坏 GGUF 路径弹 GUI 错误框」在本版本**不可能**发生；可诊断性只体现为
   `ai_mode=disabled→no_model` 加上 `model-client` 真实的 typed `NotFound`。契约的这条要求当前无处落地。
2. **同一条件两套措辞**：`world-store` 说 `snapshot schema 999 is not supported (supported: up to 4)`，
   `app-api` 说 `SNAPSHOT_VERSION_UNSUPPORTED`。门禁只断言退出码、版本号与「拒绝」语义，不钉死文案。
3. **安装包字节不可复现**：同源三次构建得 3,888,165 / 3,888,490 / 3,888,692 字节，sha256 各不相同。
   门禁只比结构，不比哈希。

### 11.6 未验证与风险

- **代码签名**：无证书，安装包未签名。
- **自动更新**：没有更新服务器，也没有更新检查代码。
- **跨机器 / 跨用户**：全部 per-user（只写 `HKCU`、无提权），未在第二台机器或第二个用户下验证。
- **无 WebView2 的机器**：本机已有 157.0.4341.46，未走 `downloadBootstrapper` 路径。
- **真实旧二进制与真实 schema 迁移**：见 §11.4。
- **GitHub Actions**：仓库无 remote，CI 从未真跑。

### 11.7 磁盘

打包腿的临时树峰值 1.923 GiB，已删净两次（第二次释放 1,922.3 MiB），D: 空闲 45.48 GiB；
registry、进程与备份目录全部清理（`left_behind=0`）。
harness 二进制随 target 一起删除，下次运行会自动重建（约 40 s）。

## 12. 切片 B：诊断与指标（CAP-114 / CAP-115）

> 交接事实：本切片的四个源文件（`metrics.rs` / `errors.rs` / `sample.rs` / `redact.rs`）是前一个执行者留下的**从未编译过**的草稿；`diagnostics/mod.rs` 与 `lib.rs` 的挂载当时不存在。本节记录的是「接手 → 编译 → 绿 → 变异 → 判定」的实际结果，不含推测。

### 12.1 接线与实现

- 新增 `crates/app-api/src/diagnostics/mod.rs`：声明 `errors` / `metrics` / `redact` / `sample` 四个子模块，并在模块根 re-export 公共类型（`ProcessSample`、`DiagnosticsSession`、`Metrics`、`Metric`、`MetricsSnapshot`、`RecentErrorDto`、`Redactor`、`RedactionReport`、占位符与 `RULE_*`），让 host/UI 只依赖 `app_api::diagnostics::*` 一个稳定路径。
- `crates/app-api/src/lib.rs` 增加 `pub mod diagnostics;`（按字母序放在 `catalog` 之后）。
- `sample.rs`：抽出纯函数 `pub fn cpu_percent_milli(used_ms: u64, elapsed_ms: u64) -> Option<String>`（`elapsed_ms == 0` 返回 `None`），`DiagnosticsSession::sample()` 改为调用它。原来分母藏在 `sample()` 内联算术里，无法单测；抽出来后 CPU 百分比的分母有了唯一可测点（也是变异③的靶点）。
- `redact.rs`（草稿从未编译，因此三个真实缺陷从未暴露，本次修掉）：
  1. `Authorization: Bearer <token>` 被两条规则先后命中，输出成 `%REDACTED% %REDACTED%`：现在 `Bearer` 作为 scheme 词交 bearer 规则处理，键值规则跳过它。
  2. 幂等性破坏：`%MODEL_DIR%/x.gguf` 第二遍被再次折叠成 `%MODEL_DIR%%MODEL_DIR%/x.gguf`：占位符后紧邻的 `/` 不再被当作新绝对路径的起点。
  3. `https://%USERINFO%@host` 第二遍仍计 `applied += 1`：已含 `%` 的 userinfo 段不再重脱敏。
  4. 另修 `ANTHROPIC_API_KEY=...` 这类下划线前缀键名识别（`_` 视为键名边界），以及 `clippy::unnecessary_sort_by`。
- `sample.rs` 的一处**测试自身写错**：原断言「单线程忙循环 CPU 百分比 ≤ 100 %（`<= 100_000`）」，但采样是**进程级**（`GetProcessTimes`），`cargo test` 在同一进程里并行跑多条测试，实测 `491428`（= 491 %）。改为按 `std::thread::available_parallelism()` 设上限（本机 20 核），否则这条测试断言的是错误的事实。

### 12.2 测试与门禁

- `cargo test -p app-api --all-targets`：**183 passed / 0 failed**。基线 143 → +40（lib 单测 70 → 98 即 +28；新增集成测试 `tests/diagnostics.rs` 12 条）。分项：98 + 2 + 12 + 12 + 11 + 8 + 19 + 21。
- `cargo clippy -p app-api --all-targets --all-features -- -D warnings`：通过（0 warning）。
- `cargo fmt -p app-api`：已格式化。
- `just check-generated`（同一私有 target）：**OK**（`contracts-gen: wrote bindings.ts and index.ts` → `check-generated: OK`）。切片 B 的所有类型都没有 `#[derive(TS)]`，`packages/contracts/src/generated` 未发生变化。
- `tests/diagnostics.rs` 的 12 条覆盖：
  1. 真实采样（`rss_bytes > 1 MiB`、`thread_count >= 1`、`handle_count >= 1`、`cpu_time_ms` 有值、裸采样无百分比）；
  2. 采样结构可序列化、7 个 wire 字段齐全、反序列化往返一致、未知字段（如 `latency_histogram`）被 `deny_unknown_fields` 拒绝；
  3. 同 session 两次采样：百分比存在且 ≤ 100 % × 核数，`cpu_time_ms` 单调不减；
  4. `elapsed == 0` → `None`，不 panic（含 `session.sample()` 立即采样路径）；
  5. 脱敏：输出里没有用户名、没有任何盘符路径、没有 API key、没有 url 密码，且保留 `%USERPROFILE%` / `%MODEL_DIR%/Qwen3-8B.gguf` / `%REDACTED%` / `%USERINFO%` 占位符；
  6. 对照组：同一段输入**未脱敏时确实**带用户名、盘符路径、密码、key（证明 5 的断言不是空转）；
  7. 脱敏幂等（第二遍 `applied == 0`）且普通文本不被改动；
  8. 错误环导出稳定码字符串 + `correlation_id` / `source` / `message` 不可变，`ApiError.details` 不进入环；
  9. 10 个 `ErrorCode` 的 wire 字符串逐个钉住，且全为 `SCREAMING_SNAKE_CASE`；
  10. 环上限 20 条（先进先出淘汰）、消息截断到 512 + `...`；
  11. 坏输入不 panic（空字段、空 message、非法 metric 名、`null` / 错类型反序列化返回 `Err`）；
  12. 计数器形状：`{metrics: [{name, value}]}`，无延迟/时序字段，快照顺序等于闭集枚举顺序。

### 12.3 真实采样值（本机 Windows，20 逻辑核）

用私有副本里的探测程序 `cargo run -p app-api --example diag_probe` 取的真实输出（探测程序只在 `D:\WorldCreation\.tmp\diag-mut` 里，未进主树）：

```json
bare     = { "platform": "windows", "rss_bytes": "4427776", "handle_count": "68", "thread_count": "4",
             "cpu_time_ms": "46", "cpu_percent_milli": null, "unavailable_reason": null }
session1 = { "platform": "windows", "rss_bytes": "4554752", "handle_count": "68", "thread_count": "4",
             "cpu_time_ms": "312", "cpu_percent_milli": "56595", "unavailable_reason": null }
session2 = { "platform": "windows", "rss_bytes": "6701056", "handle_count": "68", "thread_count": "4",
             "cpu_time_ms": "359", "cpu_percent_milli": "38737", "unavailable_reason": null }
```

解读：裸采样 4.2 MiB RSS / 68 句柄 / 4 线程 / 46 ms 累计 CPU，且**没有**百分比（没有 session 就没有窗口）；两个 session 点分别是 56.595 % 与 38.737 %，`cpu_time_ms` 从 312 → 359 单调增。

### 12.4 三条变异（私有副本，主树未被改动）

私有副本：`D:\WorldCreation\.tmp\diag-mut`（只含需要的 13 个 crate + `assets/`，独立 `CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-mut`）。每条变异先备份原文件、改一处、跑 `cargo test -p app-api --test diagnostics`、贴原始失败文本、立刻 restore。restore 后同一副本 12/12 绿，说明红灯来自变异本身。

**变异① — 去掉脱敏函数里的路径替换（删掉 model-path 与 user-profile 两条规则的应用）**

```
thread 'redaction_removes_the_user_name_every_drive_path_and_every_credential' panicked at crates\app-api\tests\diagnostics.rs:239:5:
the user name must not survive redaction: failed to open C:\Users\alice_dev\AppData\Roaming\WorldCreation\logs\session.log: Access is denied (os error 5); while loading model D:\Profiles\alice_dev\models\Qwen3-8B.gguf for base_url=https://%USERINFO%@proxy.example.com/v1 with api_key=%REDACTED%
test result: FAILED. 11 passed; 1 failed
```

同一变异下 `redact.rs` 的 8 条单元测试同时变红（纵深防御），例如：

```
panicked at crates\app-api\src\diagnostics\redact.rs:633:9:
assertion `left == right` failed
  left: "failed to open C:\\Users\\alice\\AppData\\pipe"
 right: "failed to open %USERPROFILE%\\AppData\\pipe"
```

**变异② — 把 `handle_count` 恒设为 `None`**

```
thread 'a_process_sample_reports_this_process' panicked at crates\app-api\tests\diagnostics.rs:44:28:
handle_count must be reported on this platform
test result: FAILED. 11 passed; 1 failed
```

**变异③ — 把 `cpu_percent_milli` 的分母从 `elapsed_ms` 改成常量 `1000`（并去掉零窗口守卫）**

```
thread 'a_zero_length_window_yields_no_percentage_and_does_not_panic' panicked at crates\app-api\tests\diagnostics.rs:177:5:
assertion `left == right` failed
  left: Some("0")
 right: None
test result: FAILED. 11 passed; 1 failed
```

### 12.5 CAP-114 / CAP-115 判定

- **CAP-114（诊断包）— 部分交付。** 已交付：真实进程采样（RSS / 句柄 / 线程 / 累计 CPU + session CPU 百分比）与四条脱敏规则（用户目录、模型绝对路径、API key、url userinfo；含幂等与「未脱敏必泄漏」对照），全部有测试与真实数值。**未交付**：`.wcdiag/` 诊断包本身（`diagnostics.json` / `logs/*.log` / `resource.json` 的落盘）、`diagnostics.enabled=false` 开关、日志采集、host 命令接线。证据：`grep diagnostics::` 在 `app-api` 之外零命中（唯一命中是 `lib.rs` 的 `pub mod diagnostics;`），即没有任何生产调用方，端到端「导出一个诊断包」不存在。
- **CAP-115（指标与 trace 关联）— 部分交付。** 已交付：8 个闭集计数器（`Metric::ALL`，快照只有 `name` + `value`，结构上无法表达延迟直方图）、最近 20 条错误环（512 字符截断、稳定 wire 码、`ApiError.details` 不进入）、10 个错误码 wire 字符串有测试钉住。**未交付**：生产路径没有任何 `record()` 调用点（`Metric::*` 在 `diagnostics` 之外零命中），因此计数器目前恒为 0；`correlation_id` 虽然随 `ApiError` 传递，但没有日志层把它写进可 grep 的日志；错误面板所需的 host 命令与 UI 都不存在。
- **UI：未做。** 没有 `apps/studio/src` 的诊断面板、客户端调用或前端测试。原因：面板的数据源（host 命令 `diagnostics_snapshot` / `diagnostics_sample`）不存在，此时做面板只能造假数据；按约定「不糊假面板」，且本切片优先级是代码与测试绿。

### 12.6 未验证项

- **非 Windows 平台**：`sampling_supported()` 为 false 时全部数字字段为 `None` 只有单测断言，未在 Linux/macOS 上真实运行。
- **采样粒度误导**：采样是进程级（`GetProcessTimes` + 进程工作集），并行测试下可合法超过单核 100 %（实测 491 %）。若诊断包把它当「单核占用率」解读会误读。
- **真实宿主进程未采过**：句柄/线程数只在测试进程上验证，未在 `studio-host.exe`（Tauri + WebView2）上采样。
- **脱敏是启发式**：不识别 UNC 路径（`\\server\share`）、不识别 `%LOCALAPPDATA%` 等 shell 变量写法、不识别注册表路径；未做模糊测试或真实日志语料回归。
- **`.wcdiag` 包 / 开关 / 日志 / 错误面板 / trace 关联**：均未实现，因此 CAP-114、CAP-115 都没有端到端验收，只有库层证据。
- 本切片未改 `docs/**`，未改 `packages/contracts/**` 生成物；`cargo test/clippy/fmt` 三门禁在 `D:\WorldCreation\.tmp\target-diag2` 私有 target 下通过。
