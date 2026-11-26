# JOB-0088 验收记录：事件回放、地点筛选与星图回到导航

| 项目 | 值 |
| --- | --- |
| 提交 | a768ba7 |
| 规模 | 21 个文件，+1,800 / −48（21 files changed, 1800 insertions(+), 48 deletions(-)）|
| 起始 HEAD | e0cdf1a |
| 日期 | 2026-11-22 |

## 1. 结果

完成。四件交付面各自可验证：

1. **时间窗**：地图分区新增 `MapTimeline`，32 桶直方图 + 两根窗口滑块 + 播放；`mapReplay.ts` 全部用 BigInt 计算 tick，界面双读数「命中 X / 已加载 Y 条」，明确只作用于已加载的行。
2. **地点筛选**：区域详情「只看这一区的事件」与地点内部「在这里的事件」都把 `EventPlaceFilter` 带到事件分区，筛选条可清除、并区分「筛选结果为空」与「事件流为空」。
3. **星球行**：地图 head 列出所有世界，当前颗 `aria-pressed`，点别的颗走既有 `onSelectWorld`。
4. **星图回到导航**：撤掉 `parked`，主导航五项；`NAV_PAGES` 机制保留。

## 2. 变更清单

### 新增

| 文件 | 行数 | 说明 |
| --- | --- | --- |
| apps/studio/src/map/mapReplay.ts | 201 | 时间窗纯函数：`parseTick` / `tickRange` / `tickAtStep` / `stepOfTick` / `eventsInWindow` / `bucketCounts` / `bucketBounds` / `nextWindow` / `defaultWindow` / `formatWindow`，全 BigInt |
| apps/studio/src/map/mapReplay.test.ts | 199 | 21 条：脏 tick、2^53 精度、桶与窗口对齐、到头、默认窗口 |
| apps/studio/src/map/MapTimeline.tsx | 235 | 直方图 + 起止滑块 + 播放（420ms/步）+ 减少动效守卫 + 无 tick 降级 |
| apps/studio/src/map/MapTimeline.test.tsx | 160 | 9 条：读数、拖动、播放到末尾、减少动效、降级 |
| apps/studio/src/pages/world/eventPlace.ts | 63 | `EventPlaceFilter` / `placeFilterForRegion` / `placeFilterForLocation` / `filterEventsByPlace` |
| apps/studio/src/pages/world/eventPlace.test.ts | 122 | 6 条：区域含区内地点、null 语义、保序、空 ids |
| apps/studio/src/pages/world/EventFeedPanel.test.tsx | 113 | 6 条：筛选条、计数、清除、筛完为空 |
| jobs/JOB-0088-event-replay-and-planet-switch/contract.md | — | 本批契约 |
| jobs/JOB-0088-event-replay-and-planet-switch/verification.md | — | 本文件 |

### 修改

| 文件 | 说明 |
| --- | --- |
| apps/studio/src/map/MapSection.tsx | 新增 `worlds` / `onSelectWorld` props，`onOpenEvents` 改收 `EventPlaceFilter`；`window` state 与 `effectiveWindow`（越界视为全部，不 reset）；head 增星球行与时间窗；区详情底部两颗按钮；地点级事件带地点筛选 |
| apps/studio/src/map/MapSection.test.tsx | 新增 describe「星球与时间窗（JOB-0088）」6 条；`renderSection` 支持新 props |
| apps/studio/src/map/map.css | `.map-planets*`、`.map-timeline*`、`.map-detail__actions`，零十六进制 |
| apps/studio/src/pages/world/EventFeedPanel.tsx | `place` / `onClearPlace` props；筛选条、计数、空态区分 |
| apps/studio/src/pages/world.css | `.event-filter*` 系列，零十六进制 |
| apps/studio/src/pages/WorldPage.tsx | `eventPlace` state；地图与事件分区之间传筛选 |
| apps/studio/src/App.tsx | 撤掉 universe 的 `parked: true`；`parked` 的 JSDoc 重写 |
| apps/studio/src/App.test.tsx | 「星图又被搁置」的断言反转为「星图已回来」，钉 `PAGES.filter(parked) === []` 与五页签顺序 |
| apps/studio/src/shell.a11y.test.tsx | 「四个页签」改「五个页签只留一个 Tab 停靠点」 |

## 3. 实测证据

| 命令/入口 | 退出码或结果 | 关键输出 | 环境 |
| --- | --- | --- | --- |
| `cd apps/studio && npx tsc --noEmit -p tsconfig.json` | 0 | 无输出 | Windows，Node v24.21.0，TypeScript 项目引用 |
| `cd apps/studio && npx vitest run --reporter=dot` | 0 | `Test Files 79 passed (79)` / `Tests 1161 passed (1161)`，12.25 s | jsdom |
| `python tools/dev/ui-class-check.py` | 0 | `ui-class-check: OK (857 css classes, 735 jsx tokens, 0 orphans, 0 dead blocks)` | 仓库根 |
| `cd apps/studio && npx vitest run src/map/mapReplay.test.ts` | 0 | 21 passed | jsdom |
| `cd apps/studio && npx vitest run src/map/MapTimeline.test.tsx` | 0 | 9 passed | jsdom，`toFake:['setInterval','clearInterval']` |
| `cd apps/studio && npx vitest run src/map/MapSection.test.tsx` | 0 | 33 passed（含新增 6 条） | jsdom |
| `cd apps/studio && npx vitest run src/pages/world/eventPlace.test.ts src/pages/world/EventFeedPanel.test.tsx` | 0 | 6 + 6 passed | jsdom |
| `just verify` | 0 | 工作区 **189 测试段 / 3,435 passed / 0 failed / 9 ignored**（与 JOB-0087 逐段相同，Rust 一字未改）、contracts **27 passed**、studio **79 文件 / 1,161 条**、python **689 passed in 13.86s**、`check-generated: OK`、`ui-class-check: OK (857 css classes, 735 jsx tokens, 0 orphans, 0 dead blocks)` | 仓库根，`CARGO_TARGET_DIR` 默认，日志 `.tmp/verify-0088.log` 4,794 行、末行 `VERIFY_EXIT=0` |

### UI 实测（headless Edge + CDP，1440 宽）

无 Tauri 宿主，因此用一个一次性预览壳（`apps/studio/map-preview.html` + `map-preview.tsx`，假 client 供 3 个世界 / 6 个 region / 8 个 location / 36 个 being / 34 条事件）挂真实组件与真实样式表，截完即删，`git status` 确认无残留。

| 页面/步骤 | 观察结果 |
| --- | --- |
| 世界 → 地图（亮色，1440×1100） | 星球行三颗，当前颗暖橙底 + 描边、`aria-pressed=true`；时间窗直方图 32 根、两根滑块在两端；重读「全部时间 · 命中 34 / 已加载 34 条」 |
| 世界 → 地图（暗色） | 同上，当前颗仍可辨（accent-soft 底 + 26% accent 边框），直方图柱子用 `--color-border` 在暖黑上可读 |
| 点一个区域格 | 右侧 `region-aside` 出现：坐标 0, 0 / 河湾 / 四项读数 / 地点清单 / 「进入这一区 ›」；底部并排两颗按钮「只看这一区的事件」「在事件分区看全部」 |
| 点「只看这一区的事件」 | 事件分区出现筛选条「只看 渡口 · 命中 4 / 已加载 34 · 清除筛选」，行内印「地点 渡口」，只留 4 行 |
| 探针 `Runtime.evaluate` | `{"theme":"light","readout":"全部时间 · 命中 34 / 已加载 34 条","barsRect":{"x":39,"y":361,"w":1362,"h":34},"counts":"2,1,1,…,2","planets":[pressed true/false/false],"filterText":"命中 4 / 已加载 34","filterRows":4,"playDisabled":false,"resetDisabled":true}` |

截图：`.tmp/preview/v15-map-light.png`、`v15-map-dark.png`、`v15-map-detail-light.png`（选中区域）、`v15-full-light.png`，以及裁剪 `crop-v15-head.png`、`crop-v15-timeline2.png`、`crop-v15-aside.png`、`crop-v15-aside2.png`、`crop-v15-events.png`、`crop-v15-filter.png`、`crop-v15-dark-head.png`。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
| --- | --- | --- |
| 时间窗（`mapReplay`） | 通过 | 21 条纯函数用例；`bucketCounts` 求和 = 事件总数 |
| 时间窗（组件） | 通过 | 9 条：拖动只改一端、播放推进到末尾后停并 disabled、减少动效禁用播放 |
| 地点筛选（纯函数） | 通过 | 6 条：区域含区内地点、`place_id` 为 null 永不出现、null 返回同引用 |
| 地点筛选（面板） | 通过 | 6 条：计数文本、清除回调、筛完为空与事件流为空分开 |
| 星球行 | 通过 | 6 条：`aria-pressed`、点当前颗不回调、无 worlds 不渲染 |
| 星图回导航 | 通过 | `App.test.tsx` / `shell.a11y.test.tsx` 反转断言；UI 截图五项导航 |
| 键盘可达性 | 通过 | `shell.a11y.test.tsx`「五个页签只留一个 Tab 停靠点」 |

## 5. 确定性和恢复

- Golden/hash：无变化。本 job 零 Rust、零契约、零 `bindings.ts` 改动，金样与六臂基线不需要重钉。
- 回放：`just test-replay` exit 0——`session_persistence` **16 passed**、`worldctl` golden **4 passed**（日志 `.tmp/replay-0088.log`，末行 `REPLAY_EXIT=0`）。Rust 一字未改，回放逐位结果与 JOB-0087 相同。
- 存档 round-trip：未触及。
- 故障注入：未触及。
- 未覆盖的边界：窗口贴合到单个 tick（`formatWindow` 只写一遍，有用例）；窗口在换世界后失效（`effectiveWindow` 视为全部，无专门用例，靠 `WorldFrame` 的 `key` 重建兜底）。

## 6. 偏差

- 与 contract 的范围偏差：无功能范围偏差。两处实现取舍记录如下。
- 为什么：
  1. `MapSection` 的窗口**不做 reset**，而在渲染时算 `effectiveWindow`：`reset` 要在 effect 里 setState，会与渲染赛跑，用户拖到一半换世界会闪一帧旧窗口。改成「越界即视为全部」，副作用是窗口值在 state 里留着，界面按全部处理。
  2. `EventFeedPanel` 的「筛完为空」单独给一条提示，而不是复用「事件流为空」：两者含义相反，复用会让用户以为世界没有事件。
- 对架构/依赖/数据格式的影响：无。零新依赖、零契约改动。
- 谁批准：用户 m03265「都做了」。

## 7. 未验证与风险

- 未运行项及原因：
  - `just verify` 已补跑并 exit 0（读数见 §3）；`just test-replay` exit 0（16 + 4 passed，见 §5）。
  - 本 job 零 `.rs`、零 `packages/contracts` 改动，所以工作区 189 段 / 3,435 条与 JOB-0087 逐段相同——这是「没有碰到 Rust」的证据，不是「跑了但没变」。
  - 真实 Tauri 宿主：本机无 `studio-host.exe`，UI 验证走一次性预览壳 + 假数据。
- 推断项：真实世界里 `worlds` 超过一页时星球行的换行表现未量测；36 个 being / 34 条事件是假数据，真实规模下直方图分布形态会不同。
- 已知风险：
  1. 直方图在事件分布均匀时读起来像一排等宽色块（每桶 1 条、柱高相同），信息量低。数据侧问题，未改图形。
  2. 读数「命中 X / 已加载 Y」被推到面板最右端（实测 x=1187），与左侧标题「时间窗」相距很远，窄屏下会被挤到第二行。
  3. `全部时间` 按钮的禁用态与可用态视觉差别小，容易被当成可点。
  4. 时间窗只筛事件与活跃度，地形与人口仍是当前状态——文案已写明，但用户可能仍期待「回到当时」。
  5. 星图回到导航后，它自己仍只有「按种子看星系」，与地图的星球选择功能有重叠，未来要么合并要么删。
- 下一 job 必须处理的问题：无阻塞项。可选：把 `event_feed` 的范围/地点过滤下沉到 `app-api`（要动契约），那样筛选就不再受「已加载」限制。

## 8. 安全与性能

- 权限/工具/路径：只读前端；预览壳与 dev server 用完即删/即停，无凭据。
- 敏感数据：无。
- 性能是否达到 contract 目标：无 contract 性能目标。窗口筛选是纯数组遍历（34 条量级），直方图 32 桶一次 `useMemo`；`eventsInWindow` / `filterEventsByPlace` 在 null 时返回同引用，避免下游 `useMemo` 失效。
- 若未达到：不适用。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes
- 标记 completed 的依据：`tsc` 0、`vitest` 79 文件 / 1161 条全绿、`ui-class-check` 0 孤儿 0 死样式，四件功能在明暗两套皮肤下有截图与量测。
- 回滚点：e0cdf1a
- 需要重新评估的 ADR/未决事项：`event_feed` 是否要把时间/地点过滤下沉到后端（当前只能筛已加载，属于已知能力缺口）。
