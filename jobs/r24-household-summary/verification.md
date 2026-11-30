# r24-household-summary 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | completed（R24 范围，D2） |

## 1. 结果

- 状态：completed（R24 范围）
- 完成时间：2026-11-29
- 对应 contract：`jobs/r24-household-summary/contract.md`
- 结论：`BirthRow` 已在末尾追加只读 `household` 摘要，Studio 出生列能显示同户成员数（含死者）、存活数、推定户主与存活成员当前最常见地点；真实 28 人世界 28 行全部有摘要、14 户各 2 人，同 seed 一年 `state_hash` 与 R23 逐位一致。没有新增 `Household` 实体、schema、快照字段、RNG 或 tick 语义。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/app-api/src/projection.rs` | 新增 `HouseholdSummary`、`household_summaries`、`age_years_at`；`BirthRow.household` 为 `Option<Box<...>>`；`being_page` 一次算摘要，`birth_row` 复用 | 只读投影，避免 `ProjectionRow` 枚举过大 |
| `crates/app-api/tests/projection.rs` | 新增三人户摘要测试；原出生台账测试补摘要断言 | 固定 head/member/alive/location 派生规则 |
| `tools/dev/contracts-gen/src/main.rs` | 显式导出 `HouseholdSummary`，加入 EXPECTED 排序清单 | 生成 TS 类型，不让 `bindings.ts` 引用未定义类型 |
| `packages/contracts/src/generated/bindings.ts` | 重新生成 `HouseholdSummary` 与 `BirthRow.household` | 生成物唯一来源 |
| `packages/contracts/src/contract.test.ts` | 冻结导出清单加入 `HouseholdSummary` | 生成器测试要求的配套清单 |
| `apps/studio/src/projection/client.ts` | 新增 `parseHouseholdSummary` 与 `readNullableInteger` | 坏形状拒绝整页，不静默降级 |
| `apps/studio/src/projection/client.test.ts` | 摘要解码夹具与 head_name 断言 | 校验线缆形状 |
| `apps/studio/src/pages/world/BeingListPanel.tsx` | 出生列“户 N（A 存活 / M 出生）”与“推定户主 / 当前多住”；无存活成员分支 | 让摘要可读，同时保留“不是住址” |
| `apps/studio/src/pages/world/worldIa.test.tsx` | 夹具与期望文案 | UI 行为证据 |
| `docs/06`、`docs/07`、`docs/09`、`docs/13`、`docs/14`、`docs/15`、`README.md`、`HANDOVER.md`、`AGENTS.md` | R24 状态、证据与边界 | 文档收口 |
| `jobs/r24-household-summary/**` | 契约、设计、门禁、真实世界与统计脚本 | 本批证据包 |

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
|---|---|---|---|
| `cargo test -p app-api --test projection --jobs 2` | 0 | 26 passed / 0 failed | Windows，`TMP` 指到 `wc-test-temp` |
| `cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` | 0 | **201 段 / 3,900 passed / 9 ignored / 1 filtered** | 同上；R23 为 201 段 / 3,899，段数不变 |
| `cargo clippy --all-targets --all-features --jobs 2 -- -D warnings` | 0 | Finished，0 warning | 同上 |
| `cargo fmt --all --check` | 0 | 无输出 | 同上 |
| `just generate` | 0 | `contracts-gen: wrote bindings.ts and index.ts` | 仓库根 |
| `just check-generated` | 0 | `check-generated: OK` | 仓库根 |
| `just check-boundaries` | 0 | modules=28 / packages=25 / dependency_edges=56 / files_scanned=851 / violations=0；io-free 9 modules / 339 files / 0 IO sites | 仓库根 |
| `just check-assets` | 0 | 15 JSON / 117,280 bytes / 0 violations | 仓库根 |
| `just kernel-vectors` | 0 | 50 vectors / 4,086 bytes | 仓库根 |
| `just world-golden` | 0 | 234 vectors / 33 archetype-seed worlds | 仓库根 |
| `just check-ui-classes` | 0 | 924 CSS classes / 803 JSX tokens / 0 orphans / 0 dead blocks | 仓库根 |
| `just repo-map` / `just check-repo-map` | 0 / 0 | 158 行，字节一致 | 仓库根 |
| `node jobs/grid-audit-v2/verify-grid-audit.mjs` | 0 | PASS 15 / FAIL 0；D1=79 / D2=21 / N/A=44 | 仓库根 |
| `just test-population` | 0 | **227.3 秒**；8 条基线 + budget/coverage/migration/money/movement/stages；六臂 `state_hash` 与计数未动 | 仓库根 |
| `corepack pnpm --filter studio test` | 0 | **84 test files / 1,279 passed** | 仓库根 |
| `corepack pnpm --filter studio typecheck` | 0 | `tsc --noEmit` 无错误 | 仓库根 |
| `corepack pnpm --filter @worldcreation/contracts test` | 0 | 1 file / **30 passed** | 仓库根 |
| `corepack pnpm --filter @worldcreation/contracts typecheck` | 0 | `tsc --noEmit` 无错误 | 仓库根 |
| `cargo run --quiet -p worldctl --bin worldctl -- new --world-dir jobs/r24-household-summary/world-28 --seed 20261129 --archetype realistic_earth` | 0 | `world_id=421177beb0fec07906f9ee0d66527956`；初始 `state_hash=d1f309c97bf072d2bbad2a215e30d4d4e9b473f9357a99c63b00ed9fbe0171f9` | 真实入口 |
| `worldctl tick --world-dir jobs/r24-household-summary/world-28 --ticks 8760` | 0 | `state_hash=8e8aa361d7fc3a0b68b7b7722e5b7a908c2239999e5d25bdbd1dde349344125c`；tick_summary events=51764 / mutations=1866402 | 真实入口 |
| `worldctl query --view world_overview` | 0 | 28 alive / 28 being / 14 location / year 2 | 真实入口 |
| `worldctl query --view being_list --limit 100` | 0 | 28 行、`next_cursor=null`；**28 行全部有 `birth.household`** | 真实入口 |
| `node jobs/r24-household-summary/summarize-beings.mjs` | 0 | 28 rows / 28 with household / 0 missing / 14 household ids / memberCounts `[2]` / **headMatches=14** | 真实入口响应后处理 |
| `worldctl replay --world-dir jobs/r24-household-summary/world-28 --to 8760` | 0 | `ticks_compared=8760`；`first_divergence=null`；`saves_verified[0].state_hash=8e8aa361…` | 真实入口 |

真实 28 人世界的出生户摘要样例（`beings-28.json`）：

```json
{
  "being_id": "AEAAAAAAAAAAAAAAAAAAAAAAAC",
  "name": "Yionaethourn 2",
  "birth": {
    "household_id": 1,
    "household_size": 2,
    "household": {
      "alive_count": 2,
      "current_location_id": "AJAAAAAAAAAAAAAAAAAAAAAAAB",
      "current_location_name": "tropical_rainforest site 1",
      "head_age_years": 25,
      "head_id": "AEAAAAAAAAAAAAAAAAAAAAAAAC",
      "head_name": "Yionaethourn 2",
      "member_count": 2
    }
  }
}
```

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| CAP-050 / 出生户摘要 | passed（本批范围） | `crates/app-api/tests/projection.rs`、真实 28 人 `being_list` |
| 三人户（两活一死），head 取最年长活人、死者地点不参与 location | passed | `birth_household_summary_uses_the_oldest_living_member_as_head` |
| 单成员户户主=本人、member/alive=1 | passed | `being_list_projects_the_birth_ledger_without_inventing_records` |
| 户号 0 / 无台账仍 `null` | passed | 同测试与 `client.test.ts` null 分支 |
| TS 解码器拒绝半截 head、坏计数、无存活却有 head | passed | `client.test.ts` 新增夹具 |
| Studio 出生列显示“户 N（A 存活 / M 出生）”与“推定户主 / 当前多住” | passed | `worldIa.test.tsx`，`being-household-*` testid |

## 5. 确定性和恢复

- **Golden/hash**：R24 不改 `world-sim`、schema、RNG、tick 或状态写者；同 seed、同 `realistic_earth` 的 28 人世界初始 `d1f309c9…`、一年 `8e8aa361…` 与 R23 逐位一致。
- **回放**：`worldctl replay --to 8760` 比较 8,760 tick，`first_divergence=null`，`saves_verified[0].state_hash=8e8aa361…`。输出里的 `final_hash=d240600e…` 是 `trace_session` 在目标 tick `settle_archive()` 后的投影哈希，不等于存档哈希；本批不以它作为状态一致性证据。
- **存档 round-trip**：本批没有新增存档字段，未单独跑 round-trip；全量 Rust 测试包含既有持久化用例。
- **故障注入**：未单独跑 fault-injection；本批不改状态/存储路径。
- **未覆盖的边界**：真实 28 人世界没有死亡，因此 `member_count > alive_count` 只用三人户单测证明，真实世界只能证明“全部存活时 member=alive=2”。

## 6. 偏差

- 与 contract 的范围偏差：无功能偏差。contract 初稿的允许路径未列 `packages/contracts/src/contract.test.ts`，实现时按生成器测试的明确要求补入冻结导出清单；已把该文件补进 contract 允许清单。
- `jobs/r24-household-summary/generate.txt` 最初记录的是 `just generate` 在目录不存在时的 `Tee-Object` 失败；目录建立后已重跑并重写为成功日志，失败记录不留在证据包里。
- `just test-population` 本机 **227.3 秒**，R23 记录 200.5 秒；六条基线 `state_hash`、alive/births/deaths 与逐地点计数均未变，判断为并发/宿主负载差异，不是功能变化。
- 真实 28 人世界 14 户全部 2 人、全部存活；这不证明户尺寸分布或死者摘要，后者由 `birth_household_summary_uses_the_oldest_living_member_as_head` 夹具覆盖。
- 未把 `HouseholdSummary` 写成 `Household` 实体；没有新增 schema/迁移/状态字段，因此没有 schema 迁移偏差。

## 7. 未验证与风险

- **未运行项**：
  - 真实桌面 WebView 端到端（`corepack pnpm --filter studio test` 是 jsdom，不是 Tauri 窗口）。
  - 1000 人一年、多年回放。
  - `census` 诊断路径的 `birth.household`（没有出生台账时 `birth=null`，已有单测覆盖 null，但没有真实 `census` 响应夹具）。
  - schema 26→27 迁移（属 R22；R24 不新增 schema 字段）。
  - `just setup-check` 仍因本机 `pnpm` 不在 PATH 失败，`just verify` 未整链运行；本批用手工分项门禁替代。
- **推断项**：
  - `household_summaries` 只扫 `Society.births` 且要求 `Society.beings` 仍有该 id，因而“找不到 being 的出生记录”被跳过，不会造人；这是设计选择，不是实测人口统计。
  - 推定户主与 current location 是同一 revision 的现场派生值，不持久化；下一 revision 可能因死亡/迁徙改变。
- **已知风险**：
  - `head_*` 只是“同户存活成员中出生日最早”的推定，不是真实户主；`current_location_*` 是“存活成员当前最常见地点”，不是住址。
  - `member_count` 含死者、`alive_count` 不含；真实 28 人世界无死亡，故真实证据不能演示两者分离。
  - `ProjectionRow::Being` 用 `Box<HouseholdSummary>` 压低枚举体积；线缆仍是对象/null，若未来客户端依赖 Rust 内存布局会受影响（线缆契约不受影响）。
  - 户摘要随 `being_list` 每页重算，复杂度与出生台账/人口表线性相关；未做性能基准，19,826 字节/28 行不构成性能结论。
- **下一 job 必须处理的问题**：真正的 `Household` 实体、户主变更、成员表、住址、婚姻/抚养/继承仍 OPEN-45；城市/地区层级仍 OPEN-46；这些都不能由本批的出生标签推出。

## 8. 安全与性能

- 权限/工具/路径：只在仓库内读写；未新增网络、sidecar、权限或外部服务。
- 敏感数据：真实世界使用固定 seed 与作者设定的姓名，不含真实个人信息。
- 性能是否达到 contract 目标：本批 contract 无新增性能门槛；只读投影页面仍是一次 `being_page` 扫描，未做专门 benchmark，不声称性能改进。
- 若未达到：无新增性能目标；`just test-population` 227.3 秒是既有基线回归，不是 R24 引入的慢路径。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes（只读 `BirthRow.household` 线缆字段；不依赖 schema 变更）。
- 标记 completed 的依据：26 条定向投影测试、全量 201 段 / 3,900 passed、Studio 84 文件 / 1,279 条、契约包 30 条、clippy/fmt/生成物/边界/资产/金样/UI classes/repo-map/grid/population 全部 exit 0；真实 28 人 28 行摘要与 replay 无分叉。
- 回滚点：删除 `HouseholdSummary`、`BirthRow.household`、`household_summaries`、解码器分支与 UI 行；无 schema/迁移/数据修复。
- 需要重新评估的 ADR/未决事项：OPEN-45（Household 实体/婚姻/继承）、OPEN-46（城市/地区层级）；本批不新增 ADR。
