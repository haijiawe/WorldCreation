# JOB-0075 验收记录 —— 界面铺开与推进通路

| 项目 | 内容 |
| --- | --- |
| Job | JOB-0075 |
| 判定 | completed |
| 能力 | 无单一 CAP 闭环（界面缺口 + 推进通路） |
| 落地提交 | `71dbdaf` |
| 规模 | `118 个文件，+17,396 / −1,525` |
| 起始提交 / 回滚点 | `c60e86f` |

## 1. 交付了什么

八个并行单元（七个纯前端 + 一个 Rust），加一次由我做的集成接线。**每个单元的数字我都自己复跑过一遍**，
下表「复跑」列是我的实测，不是单元的自我报告。

| 单元 | 复跑结果 | 交付要点 |
| --- | --- | --- |
| `ui-shell` | `src/theme` 30 条 | 令牌单一来源 `theme/tokens.css`（11 个既有令牌 + 字号/间距/层级）、13 个通用小部件、表驱动页面表、顶栏 `StudioTopbar`；`App.tsx` 15,707 → 25,800 B（我接线后又到 28,495 B） |
| `ui-world` | `src/pages` 52 条（35 旧 + 17 新） | 世界页重写为三层（世界条 / 概览指标卡 / 页签区）；新建 `world/WorldBar.tsx`、`OverviewGrid.tsx`、`WorldTabs.tsx`、`BeingListPanel.tsx`、`EventFeedPanel.tsx`、`PanelPager.tsx`、`states.ts`、`format.ts`、`pages/world.css` |
| `ui-layers` | `src/views` 32 条 | 五层视图统一「判定阶梯」（`VERDICT_STEPS`/`VERDICT_LADDER`）、`LayerSummary`/`LayerEmpty`、`layers.css`；覆盖度五档优先级逐字对齐 `crates/app-api/src/views/coverage.rs` |
| `ui-cards-growth` | `src/cards`+`src/growth` 198 条 | 卡片抽屉 `CardDrawer.tsx`、`cards.css`；成长样本流 `samples.ts`/`GrowthSampleStream.tsx`/`growth.css` |
| `ui-narrative-universe` | `src/narrative`+`src/universe` 133 条 | 编年 `chronicle.ts`、`narrative.css`；派生星图 `galaxy.ts`/`GalaxyView.tsx`（SVG、可聚焦、键盘可达）、`universe.css` |
| `ui-approvals-agent` | `src/approvals`+`src/agent`+`src/ai` 112 条（既有 85 条断言一条未改） | 审批页三区（队列/审计/回执）+ j/k/Enter 漫游 + 筛子；`AiPanel` 六根仪表条（BigInt 算占比，避免 2^53 失真）；`agent.css` |
| `ui-ops` | `src/diagnostics`+`src/models`+`src/transfer` 101 条 | 诊断指标摘要与动作日志；模型下载停滞检测；**补上卡片导出/导入从未接线**这个真缺口 |
| `advance-ipc` | `cargo test -p app-api --test advance` 8/8、`app-api` 222 + 8 全绿、宿主 41 全绿、`src/advance` 35 条 | `advance_world` 从 `app-api` 到宿主到 Studio 全链路；`ADVANCE_MAX_TICKS = 1000`、`ADVANCE_DEADLINE = 20 s`、`ADVANCE_SLICE_TICKS = 64` |

### 1.1 我做的集成接线（本 job 真正的接缝）

三处接缝，全部落在我手上，因为没有任何一个单元同时拥有两边：

1. **`AgentDock` → 顶栏**：新增可选 `onStateChange`，把栏里**真实读到**的 AI 状态与待批数上报外壳。
   顶栏不自己再发一次 IPC —— 同一 tick 两次读会给出两个不同的 pending，顶栏显示哪个都是猜的。
2. **`WorldPage` → 顶栏**：新增可选 `onOverview`，把概览行的世界名与 tick 上报。
3. **`AdvanceControl` → 世界页**：`App` 造控件、按**页面当前选中的世界**求值后挂进世界条的槽位；
   推进成功后 `advancedTick` 更新顶栏、`advanceEpoch` 自增让整页重挂载（否则面板里每一行还是旧 tick 的事实）。

### 1.2 集成时抓到的三个真缺陷（都是我自己的接线错误，不是单元的问题）

| 缺陷 | 症状 | 根因 | 修法 |
| --- | --- | --- | --- |
| 槽位被路由函数丢弃 | `panel-advance` 在 DOM 里根本不存在 | `WorldRoute` 是 `PAGES` 表与页面之间的转接层，它只透传自己解构出来的字段；我把 `advanceSlot` 加进 `PageRenderProps` 却没加进 `WorldRoute` 的解构与透传 | 在 `WorldRoute` 里解构并传下去 |
| 槽位的 worldId 是「偏好」不是「选中」 | 控件渲染出来了，但四个按钮全禁用，点了什么也不发生 | 槽位是现成节点，由 `App` 用 `worldId` prop 造；而自动选中发生在世界页里，`App` 的 `worldId` 一直是 `undefined` | 槽位类型改为 `(worldId: string \| null) => ReactNode`，由世界页用自己的 `selectedId` 求值 |
| 顶栏 tick 不更新 | 推进报告写了 `to_tick: "10"`，顶栏仍是「—」 | `onAdvanced` 只去改 `overview`，而概览没读到行时 `overview` 是 `null`，我那个 `previous === null ? previous : …` 直接原样返回 | 单独存 `advancedTick`，顶栏顺序 `tick ?? advancedTick ?? overview?.tick` |

第三条的教训值得单独记：**「没有名字可配」不是「没有数可显示」**。概览缺失时硬造一个只填了 tick 的对象是编数据，
但把真实读数丢掉同样是错的；正确做法是让顶栏有两个独立来源，各自标明自己是什么。

另外两处是我自己的操作失误：`AgentDock` 的 `onStateChange` effect 被我的幂等脚本重复插入一次（判据只查「旧串是否消失」，而原 effect 仍在），
以及 `WorldPage` 用了 `useEffect` 却没导入（`tsc` 直接报 `TS2304`）。都已修。

## 2. 文件字节表

改前字节一律用 `git cat-file -p HEAD:<path>` 取，不用记忆；改后取工作区真实长度。下表不是全量（全量见 §5 的 `git show --stat`），是每个单元的代表文件，用来证明「改动落在它自己声明的写作用域里」，以及三个接缝文件（`App.tsx`、`App.test.tsx`、`WorldPage.tsx`）确实只被我这一轮改过。

| 文件 | 改前 | 改后 |
| --- | ---: | ---: |
| `apps/studio/src/theme/tokens.css` | —（新建） | 4,730 |
| `apps/studio/src/theme/widgets.css` | —（新建） | 9,165 |
| `apps/studio/src/theme/ui.test.tsx` | —（新建） | 13,817 |
| `apps/studio/src/App.tsx` | 16,204 | 28,495 |
| `apps/studio/src/App.test.tsx` | 16,965 | 24,215 |
| `apps/studio/src/styles.css` | 28,651 | 32,620 |
| `apps/studio/src/pages/WorldPage.tsx` | 23,528 | 19,910 |
| `apps/studio/src/pages/world/worldIa.test.tsx` | —（新建） | 20,879 |
| `apps/studio/src/views/coverage.tsx` | 7,267 | 9,894 |
| `apps/studio/src/views/layers.css` | —（新建） | 6,212 |
| `apps/studio/src/approvals/ApprovalsPanel.tsx` | 19,944 | 12,340 |
| `apps/studio/src/approvals/ApprovalsQueueZone.tsx` | —（新建） | 7,407 |
| `apps/studio/src/agent/AgentDock.tsx` | 19,158 | 22,295 |
| `apps/studio/src/ai/AiPanel.tsx` | 16,062 | 20,737 |
| `apps/studio/src/universe/GalaxyView.tsx` | —（新建） | 16,605 |
| `apps/studio/src/universe/galaxy.ts` | —（新建） | 8,466 |
| `apps/studio/src/narrative/NarrativePanel.tsx` | 14,826 | 23,550 |
| `apps/studio/src/growth/GrowthSampleStream.tsx` | —（新建） | 12,139 |
| `apps/studio/src/cards/CardDrawer.tsx` | —（新建） | 2,640 |
| `apps/studio/src/diagnostics/DiagnosticsPanel.tsx` | 15,581 | 25,608 |
| `apps/studio/src/models/ModelDownloadPanel.tsx` | 38,279 | 53,576 |
| `apps/studio/src/transfer/WorldTransferPanel.tsx` | 27,339 | 46,304 |
| `crates/app-api/src/advance.rs` | —（新建） | 18,335 |
| `crates/app-api/src/workspace.rs` | 64,737 | 71,295 |
| `crates/app-api/tests/advance.rs` | —（新建） | 11,698 |
| `apps/studio/src-tauri/src/lib.rs` | 142,335 | 145,148 |
| `apps/studio/src/advance/client.ts` | —（新建） | 11,820 |
| `apps/studio/src/advance/AdvanceControl.tsx` | —（新建） | 11,279 |
| `apps/studio/src/advance/AdvanceControl.test.tsx` | —（新建） | 10,990 |

## 3. 行为证据

### 3.1 推进链路（Rust 侧，单元自证 + 我复跑）

`crates/app-api/tests/advance.rs` 八条集成测试全部经 `Workspace::advance_world`（宿主命令的同一入口），
推进后用 `world_overview` 投影核对新 tick：

`advancing_five_ticks_moves_the_world_exactly_five`、`two_advances_are_continuous_and_the_second_reuses_the_open_world`、
`too_many_ticks_is_refused_and_the_world_does_not_move`、`zero_ticks_is_refused_with_its_own_reason`、
`the_cap_itself_is_accepted`、`the_same_advance_from_the_same_save_reaches_the_same_hash`、
`the_advance_is_saved_so_a_reopened_world_starts_at_the_new_tick`、`an_unnamed_world_with_nothing_open_is_refused`。

两条单元测试钉住 deadline 分支：注入 `Duration::ZERO` 时**恰好**跑 `ADVANCE_SLICE_TICKS = 64` tick 并落盘（重开世界仍在 64），
不注入时跑满请求数。这两条是「超时不假装成功」的唯一证据 —— 真实 1,000-being debug 世界要等 ~29.5 s，放进测试只会变成 flake。

### 3.2 推进链路（前端 + 接缝，我新加的一条）

`App.test.tsx` 新增 `App / advance slot`：渲染 `App`（世界页 + 全部注入替身）→ 断言 `panel-advance` 存在 →
点 `advance-10` → 断言替身收到 `{ worldId: 'world-1', ticks: 10 }`（**不是 null，不是别的世界**）→
断言顶栏 tick 变成 `10` → 断言 `invokeMock` 一次都没被调用（全部走注入的 client）。

这条测试是「缺口 1 已补」的证据：单元自报「仓库里没有任何地方 import `src/advance/`」，现在有，而且是按选中世界求值的。

### 3.3 既有诚实禁用未被「做全」

| 界面 | 状态 | 依据 |
| --- | --- | --- |
| 命盘导入 | 禁用 + 说明 | 宿主没有 `import_fate_chart`；命盘由世界状态派生（`crates/app-api/src/export/fate.rs:513`），重新导出即可复现 |
| 卡片删除 | 禁用 + 三步手工做法 | `delete_character_card` 在 Rust 侧不存在（宿主 27 条命令里只有七条卡片命令） |
| 叙事事件类型 | 不显示 | `kind`/`subject` 被 §3.2 的 DTO 故意丢弃 |
| 星图坐标 | 标注「派生布局」 | `StarSystemRow` 只有 `system_index` 与 `world_seed`，没有坐标 |

## 4. 门禁

`全部在安静的树上、由我亲手跑，逐条 exit 0（日志 `.tmp/gate-0075.log`）：

```
cargo fmt --all -- --check                                            exit 0
cargo clippy --workspace --all-targets --all-features -- -D warnings  exit 0
cargo test --workspace --all-targets --no-fail-fast                   exit 0
cargo clippy --manifest-path apps/studio/src-tauri/Cargo.toml --all-targets -D warnings  exit 0
cargo test --manifest-path apps/studio/src-tauri/Cargo.toml            41 passed
just verify                                                           exit 0
just test-replay                                                      exit 0
just test-fault-injection                                             exit 0
just test-population                                                  exit 0
just test-e2e（先 test-e2e-rebuild）                                  exit 0
pnpm -C apps/studio exec tsc --noEmit                                 exit 0
pnpm -C apps/studio exec vitest run                                   55 文件 / 758 测试
```

`just verify` 内部的关键读数：`boundary-check: violations=0`（26 modules / 23 packages / 50 edges）、
`kernel-vectors OK (3418 bytes, 44 vectors)`、`world-golden matches the generator (234 vectors, 33 archetype/seed worlds)`、
`packages/contracts` 27 passed、`apps/studio` **55 文件 / 758 测试**、`services/training` **689 passed**。

两条金样**没有重生成**：本 job 一行 Rust 世界状态都没改（`advance` 只是把已有的 `WorldSession::advance` 抬到 IPC 上），
`SchemaVersion` 仍是 7。`

## 5. 清单命令

```bash
git show --stat 71dbdaf
```

## 6. 偏差（做了但与 brief 不同的事）

1. **推进槽位改成渲染函数**：brief 里写的是「传一个 `ReactNode`」。实测那样拿不到选中的世界，按钮永远禁用（§1.2）。
2. **推进成功后整页重挂载**：代价是 `AdvanceControl` 的报告节点随之消失（用户看不到「跑了几个 tick」）。
   换来的是面板不会把旧 tick 的事实当新 tick 展示。报告本身由 `AdvanceControl.test.tsx` 覆盖。
3. **`ui-ops` 两个面板超过 600 行阈值**：`ModelDownloadPanel.tsx` 1,271 行、`WorldTransferPanel.tsx` 1,089 行
   （`AGENTS.md` 的阈值是 600）。为保持既有公开面不变没有拆文件，记在这里当债。
4. **推进 DTO 不进 `packages/contracts` 冻结清单**：与 `growth`/`approval` 先例一致，wire 形状由 Rust `Serialize`
   与 TS `parseAdvanceReport` 两侧钉住；代价是 TS 手写类型。
5. **`DiagnosticsOp` 没有 advance 计数器**：那是十元闭集之外的枚举，改它要动 `diagnostics/ops.rs`（不在单元写作用域），
   所以 advance 借记了一次 `WorldOpen`，诊断面板里看不到「推进了几次」。

## 7. 未验证

1. **真实 Tauri 窗口里的点击**：门禁只到 `clippy`/`test`/`tsc`/`vitest`；界面是人工截图核对的（tick 4000 / 生灵 767 / 地点 18），
   但「在窗口里点一次推进并看到 tick 变化」没有自动化证据。
2. **deadline 在真实大世界上端到端触发**：只有注入 `Duration::ZERO` 的单元测试（§3.1）。
3. **`REPLY_TIMEOUT` 那条「世界线程卡死」分支**：无测试覆盖。
4. **release 端到端性能门禁**：探针实测 1,000 being 在 release 下 5.2 ms/tick、debug 29.5 ms/tick，但没有进 `docs/10` 的门禁表。
5. **跨页面状态一致性**：推进后重挂载已验证；但「两个页签同时打开同一世界」时的竞态没有测。
6. **CAP-044 的模型侧缺口**：无市场地点仍到不了、无钱包货币、120 g 运力未在新路网下重测 —— 未动，需单独一轮。

## 8. 与前序 job 的关系

- **JOB-0074**（Agent 常驻栏）是这一批的起点：它把栏做出来，这一批把栏里的数接到顶栏、并把界面整体铺开。
- **JOB-0070**（卡片批量导出 + 叙事面板）与 **JOB-0067**（审批 + 成长面板）的面板在这一批被重写，但**能力判定不变**。
- **JOB-0072/0073**（阶段门槛、事件归档）不受影响：本批零 `world-sim` 改动、零 `SchemaVersion` 变化、金样未重生成。

## 9. 结论

界面从「能读到数」推进到「能看出重点、能就地动作」；世界第一次能在界面里被推进，且推进是**唯一**的写命令，
有明确上限、有超时、超时给真实的部分结果。八个单元的自报数字与我复跑的完全一致，没有一处需要下调。

三处接线缺陷说明一件事：**并行单元各自绿，不等于拼起来能跑**。它们都在「谁的写作用域都不覆盖」的接缝里，
只有一条端到端的 App 级断言能抓住。
