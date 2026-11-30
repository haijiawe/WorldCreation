# r21-birth-projection 验证记录

- job_id：`r21-birth-projection`
- 结论：**passed（R21 范围）**
- 验证日期：2026-11-29
- 验证环境：Windows / PowerShell 7.6.4；Rust 工作区；Studio（Vitest 5.1.0 + jsdom）
- 依据：`contract.md`、`design.md`、`docs/06` CAP-120、`docs/07`、`docs/09` OPEN-45/46

## 1. 结论边界

R21 只做**只读投影与 Studio 读模型**：`being_list` 每行在末尾追加 `birth: BirthRow | null`，有出生台账时展开性别、整岁、四柱、五行、实际出生时分、父母与祖德；没有台账时保持 `null`，Studio 显示“未登记”，不补默认八字。

本批**没有**改 `WorldState`、`BirthRecord`、`SchemaVersion`（仍 26）、`GeneratorVersion`（仍 4）、快照格式、RNG 或 tick 顺序；没有做家庭/户、婚姻、抚养、继承，也没有做独立 `City` 或真实行政区/地名。

`CAP-120` 与设计格 `S6-E7` 仍判 **D2**，不因“进了 UI”升级 D3：四柱与性别仍是作者量化/民用投影，没有真太阳时、经纬度、真实星历或现实出生登记校准。

## 2. 实际世界证据

### 2.1 建世界

```text
worldctl new --seed 20261129 --archetype realistic_earth --beings 28
```

- 世界目录：`jobs/r21-birth-projection/world-28`
- world_id：`429e1c5f13a9f22d1caaaa1dce7dd381`
- 初始 tick：`0`
- `state_hash`：`341732772d63dbff6365eefd3b55e104cc42ba828274fa2c5a2f5c0fbb155f63`
- 日志：`new-28.log`

注意：这是 R21 专用 seed `20261129` 的初始世界哈希，不是 R20 默认 seed 的 `8356c413…`；不能用两者直接比较“哈希有没有变”。R21 不改状态生成逻辑，确定性由全工作区 golden（33 个原型/seed 世界）另行守住。

### 2.2 投影读数

`worldctl query --view being_list --limit 500` 输出到 `beings-28.json`（stderr 为空，见 `beings-28.err`）。用 Node 对信封重新计数：

```json
{
  "view": "being_list",
  "revision": "0",
  "rows": 28,
  "birth_nonnull": 28,
  "birth_null": 0,
  "first_id": "AEAAAAAAAAAAAAAAAAAAAAAAAB",
  "first_birth": {
    "age_days": 1095,
    "age_years": 3,
    "ancestral_virtue": 0,
    "birth_day": -1095,
    "birth_hour": 19,
    "birth_minute": 9,
    "element_counts": [1, 1, 1, 1, 4],
    "father_id": null,
    "mother_id": null,
    "pillars": ["丙子", "庚子", "癸卯", "壬戌"],
    "sex": "male"
  }
}
```

核对点：

- 28 行全部 `birth != null`，0 行 `null`；正式开局每个人都从 `BirthRecord` 读到了台账。
- 首行年/月/日/时四柱为 `丙子/庚子/癸卯/壬戌`，与 `BirthRecord.bazi.pillars` 逐柱对应；不是 UI 重算。
- `birth_day=-1095`、`age_days=1095`、`age_years=3`：默认 365 天世界的整岁派生正确，出生日早于纪元（负值）也能算。
- `father_id`/`mother_id` 为 `null` 表示开局既有居民的父母没有进入本世界人口表（R19 口径），**不是**“没有父母”或“没有八字”。
- `element_counts` 合计 8（四柱八字，每字一行），与 R19 `BirthBazi` 的五元素计数一致。

### 2.3 无台账分支

没有另建真实 `census` 世界来查询 `null`；无台账分支由 `crates/app-api/tests/projection.rs` 的 `being_list_projects_the_birth_ledger_without_inventing_records` 覆盖：

- fixture being 1 写入 `founder_record(..., 11_900)`，断言 `age_days=12004`、`age_years=32`、四柱长度 4、五行和 8；
- fixture being 2 不写台账，断言 `birth = None`；
- 对 being 1 与 being 2 分别序列化，断言 `json["birth"]["birth_day"] = -11900` 与 `json["birth"] = null`，确认线上是显式 `null` 而不是缺字段。

这满足“没有台账不得伪造”的契约；**未**用真实 `census` 输出取证，是本节明确的未验证项。

## 3. 门禁结果

### 3.1 已实测（本地真实执行）

| 命令 | 结果 | 证据 |
|---|---|---|
| `cargo test -p app-api --test projection` | **exit 0，25 passed / 0 failed** | `projection-test.txt` |
| `cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` | **exit 0，201 段 / 3,893 passed / 9 ignored / 1 filtered** | `test-all.txt` |
| `cargo clippy --all-targets --all-features --jobs 2 -- -D warnings` | **exit 0，0 warning** | `clippy.txt` |
| `cargo fmt --all --check` | **exit 0** | 见 `gates.txt` |
| `just generate` | **exit 0**，重写 `packages/contracts/src/generated` | `gates.txt` |
| `just check-generated` | **exit 0，OK** | `gates.txt` |
| `just check-boundaries` | **exit 0，0 violation**（io-free 339 个 .rs 文件扫描 0 命中；UI 世界写入 251 个文件 0 命中） | `gates.txt` |
| `just world-golden` | **exit 0，234 向量 / 33 个原型/seed 世界** | `gates.txt` |
| `just kernel-vectors` | **exit 0，50 向量 / 4,086 字节** | `gates.txt` |
| `node jobs/grid-audit-v2/verify-grid-audit.mjs` | **PASS 15 / FAIL 0**；D1 79 / D2 21 / N/A 44 | `gates.txt` |
| `just check-assets` | **exit 0，15 个 JSON / 117,280 字节校验通过** | `gates.txt` |
| `just check-ui-classes` | **exit 0，924 CSS / 803 JSX / 0 orphan / 0 dead block** | `gates.txt` |
| `just repo-map` + `just check-repo-map` | **exit 0，158 行，字节一致** | `gates.txt` |
| `corepack pnpm -r lint` | **exit 0**（contracts 与 studio 的 `tsc --noEmit` 均通过） | `pnpm-lint.txt` |
| `corepack pnpm --dir apps/studio typecheck` | **exit 0** | `studio-typecheck.txt` |
| `corepack pnpm --dir packages/contracts test` | **exit 0，30 passed / 1 file** | `contracts-test.txt` |
| `corepack pnpm --dir apps/studio test -- src/pages/world/worldIa.test.tsx src/projection/client.test.ts` | **exit 0，2 files / 68 tests passed** | `studio-targeted.txt` |
| `corepack pnpm --dir apps/studio test -- --maxWorkers=1` | **exit 0，84 files / 1,278 tests passed** | `studio-test.txt` |
| `git diff --check` | **exit 0** | 控制台 |

全量 Rust 测试从 R20 的 3,892 增至 **3,893**；新增的是 `being_list_projects_the_birth_ledger_without_inventing_records`。1 条 filtered 是 `mcp-client` 的宿环境白名单用例（宿主注入 `SBOX_SHARED_DATA_NAME`），与本批无关。

Studio 全量从之前 1,255 条增至 **1,278**，是本批新增/更新的 23 条 UI 与解码测试；84 个文件全部通过，没有使用 `--no-file-parallelism` 或 `--shard`。

### 3.2 环境偏差（已发生，不冒充全绿）

- `cargo test --workspace --all-targets --jobs 1 -- --test-threads=1` 在本机串行重跑时，跑到第 179 段 `world-sim --test rain_seasonality` 因 `memory allocation of 65536 bytes failed`（退出 `STATUS_STACK_BUFFER_OVERRUN`）中断，汇总为 179 段 / 3,573 passed / 0 failed。该次日志保留为 `test-all-serial-oom.txt`；低并发 `--jobs 2 --test-threads=2` 随后完整通过 201 段 / 3,893 passed。判定为宿主 commit/虚拟内存压力，不是 R21 代码失败。
- Studio 之前尝试 `--no-file-parallelism`（单 worker 跑全部文件）在 24/25 文件时 worker 崩溃，日志保留为 `studio-test-no-file-parallelism.txt`；`--shard=1/2` 曾遇 `WebAssembly.instantiate(): Out of memory`，日志 `studio-shard1.txt`。最终用 `--maxWorkers=1`（每文件一个 worker、同时只跑一个）完整通过 84/84，结果以 `studio-test.txt` 为准。
- `just lint` 在本机 exit 1，原因是 `justfile` 直接调用 `pnpm`，而当前 shell 只有 `corepack pnpm`（`pnpm` 不在 PATH），不是代码 lint 失败；等价的 `corepack pnpm -r lint` 已 exit 0。日志 `just-lint.txt`。
- `just verify` / `just test-python` 的 `ruff` 环境阻塞沿用 `AGENTS.md` §4.1；R21 未重跑 `just test-population`，R20 的 debug 人口门禁 OOM 偏差仍见 `jobs/r20-start-population/verification.md` §5。

### 3.3 未验证

- 未跑真实桌面 `just test-e2e` 或 Tauri 页面交互；R21 的 UI 证据是组件测试、严格解码器测试与 `tsc`，不是 WebView 实机点击。
- 未用真实 `census` 世界查询 `birth: null`；该分支只有投影单测夹具证据。
- 未做性能压测：500 行页的 `BirthRow` 增量只按字段体积与既有 `MAX_PAGE_BYTES` 推断，未测真实 500 行响应大小/延迟。
- 未重跑 R20 三档开局人口（3/28/1000 人）的完整命令；R21 只在 28 人世界取证。
- 未验证 1,000 人以上开局时每人 `BirthRow` 的投影页序列化成本。

## 4. 已实测 / 推断 / 未验证

### 已实测

- 28 人正式开局：28/28 行 `birth` 非空；首行性别、整岁、四柱、五行、出生时分与 `BirthRecord` 一致。
- 无台账 fixture：`birth = null` 且 JSON 显式 `null`，UI 测试显示“未登记”。
- 前端解码器：合法 `birth` 通过；缺失 `birth`、柱数错误、坏形状抛 `ProjectionDecodeError`。
- 契约生成：`BirthRow` 在 `bindings.ts` 有独立导出，`birth` 为 `BirthRow | null`；`check-generated` 无手写漂移。
- 全工作区 Rust 测试、clippy、fmt、boundary、golden、kernel、grid、assets、UI 类名、repo-map、contracts 测试、Studio typecheck 与全量组件测试均通过（除 §3.2 环境偏差）。

### 推断

- R21 没有改 schema/快照/RNG/tick，所以已有世界不应因本批改变状态哈希；这一推断由 33 个 golden 世界的 234 向量与 R20 六臂哈希未重钉来支撑，**没有**用同一 seed 在 R20/R21 两版二进制上各跑一遍做直接对比。
- `BirthRow` 对 500 行页的字节增量远低于 `MAX_PAGE_BYTES`，由字段数量与类型推断；未做真实 500 行压力测试。
- `days_per_year=0` 时 `max(1)` 防除零、未来出生钳 0，是代码路径与单测边界推断；未构造真实坏状态世界。

### 未验证

- 真机 WebView 交互与可访问性；
- 真实 `census` 的 `null` 投影；
- 500 行页性能；
- 1,000 人以上开局的投影序列化；
- 桌面端旧客户端遇到新增 `birth` 字段的兼容行为（契约只承诺 additive 与“旧客户端忽略未知字段”，没有实际旧客户端）。

## 5. 与契约的逐条对照

| 契约验收项 | 结果 | 证据 |
|---|---|---|
| 正式开局 28 人每行 `birth` 非 `null` | 通过（28/28） | `beings-28.json` + `new-28.log` |
| 无台账 fixture/诊断显示 `null`，UI“未登记” | 通过（fixture） | `projection.rs` 测试、`worldIa.test.tsx` |
| `just check-generated` 干净、无手写 DTO | 通过 | `gates.txt` |
| 表格列与 CSS 对齐、UI 类名门禁 | 通过 | `check-ui-classes`、`worldIa.test.tsx` |
| 不改 schema/快照哈希/RNG/tick | 通过（代码与 golden） | `check-generated`、`world-golden`、`kernel-vectors` |

## 6. 剩余风险与未决

- **D2 不是 D3**：R21 只让已有出生事实可读；出生时刻仍是 `fate-world-projection` 民用投影，没有真太阳时/经纬度/真实星历；性别与祖德是典籍方向 + 作者量化，没有现实出生性别比校准。
- **OPEN-45 仍部分**：家庭/户实体、婚姻/意愿、抚养义务、继承顺序未建；`day_index + slot` 配对仍是临时确定性规则；`census` 仍无出生台账；`app-api` 旧命盘导出仍走代理生日。
- **OPEN-46 仍开**：没有独立 `City`，`--region` 只能匹配引擎生成的 Region 名，不能把 `Location` 冒充“宿州”等真实城市。
- **前端严格解码的代价**：缺 `birth` 或坏形状会让整页解码失败；这是有意的 fail-closed，但对旧服务端/旧夹具不宽容。仓内唯一客户端已同步生成契约。
- **`birth_day` 的线缆类型**：当前用 JSON number；若未来世界日接近 2^53，必须改成十进制字符串并升契约版本，不能让前端 `BigInt` 猜。

## 7. 回滚

撤销 `BeingRow.birth`、`BirthRow`、`birth_row()`，回退 `contracts-gen` 的 `BirthRow` 插入与生成文件，删除 Studio 出生列/`parseBirthRow`/测试夹具即可；没有持久化迁移、没有 schema 升版、没有数据回滚。
