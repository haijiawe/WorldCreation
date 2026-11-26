# JOB-0079 验收记录：界面信息架构重构与视觉打磨

判定：**completed**（CAP-080 仍 partial）
起始 HEAD：`b445f0d`
落地提交：`a6dd46a（26 个文件，+2,543 / −331（26 files changed, 2543 insertions(+), 331 deletions(-)））`

## 1. 交付了什么

### 1.1 三个单元

| 单元 | 文件 | 字节 | 说明 |
| --- | --- | ---: | --- |
| UI 设计师 | `apps/studio/src/theme/tokens.css` | 10,805 | +24 条令牌（字号七档、行距五档、密度、分类色） |
| | `apps/studio/src/theme/widgets.css` | 10,565 | 表格/卡片/空态基件 |
| | `apps/studio/src/styles.css` | 49,041 | 全局规范（焦点环、滚动条、reduced-motion） |
| | `apps/studio/docs/视觉规范.md` | — | 规范的说明文档 |
| UX 架构师 | `apps/studio/src/pages/world/sections.ts` | 4,405 | 六个分区的唯一权威清单 |
| | `apps/studio/src/pages/world/WorldPulse.tsx` | 12,948 | 首屏判词（五档） |
| | `apps/studio/src/pages/world/LayersSection.tsx` | 6,600 | 家族切换器 + 两族面板 |
| | `apps/studio/src/pages/world/layers.ts` | 6,035 | 两族的层清单与文案 |
| | `apps/studio/src/pages/world/states.ts` | 7,017 | 空态文案（新增 `eventEmptyCopy`） |
| | `apps/studio/src/pages/WorldPage.tsx` | 24,880 | 8 页签 → 6 分区 |
| | `apps/studio/docs/world-page-ia.md` | — | 信息架构的说明文档 |
| UI 视觉验收 | `.tmp/ui-audit/report.md` | — | 12 条问题 + 38 次量测（**不进仓库**，只作证据） |

### 1.2 我修的接缝（五个单元都不覆盖的那几行）

| 缺陷 | 文件 | 修法 |
| --- | --- | --- |
| 两个孤儿类 | `apps/studio/src/pages/world.css`（16,009） | 补 `.world-pulse__verdict-panel`（左侧 emphasis 线 + 抬底色）与 `.world-pulse__events .rows--feed .rows__item + .rows__item`（事件行距 4px） |
| P10 id 撞车 | `apps/studio/src/state/geography/GeographyPanel.tsx`（21,350） | `shortId` 从「前 6 位」改为「后 6 位」；`cellLabel` 从「一律前 3 字」改为「超 22 字才截且保留尾部」 |
| P2 空态同形 | `apps/studio/src/styles.css` | 把 `.panel__state` 从提示分组里摘出，给虚线外壳 |
| P3 星图无焦点环 | `apps/studio/src/universe/universe.css`（5,618） | 星点描边 2px text 色 → 3px accent 色 + `paint-order: stroke` + 外发光 |
| P4 占位符 1.70:1 | `apps/studio/src/state/geography/geo.css`（8,884） | `.geo-grid__none` 从 `--color-border-strong` 改为 `--color-muted`（6.84:1） |

## 2. 十二条验收问题逐条结论

| # | 级别 | 结论 | 依据 |
| --- | --- | --- | --- |
| P1 首屏看不出世界在发生什么 | 高 | **已修** | 新首屏「此刻」实测判词「世界在推进 · 第 1 年 · 第 190 天 16:00」+「tick 4576 · 771 个生灵（767 存活）· 18 个地点 · 投影 revision 4576 不小于 tick」（截图 `n0-pulse.png`） |
| P2 空态与提示同形 | 高 | **已修** | `.panel__state` 现有虚线外壳 + 居中 + 内衬（`styles.css`），与 `.hint` 不再同组 |
| P3 星图 8 个焦点目标全无环 | 高 | **已修** | `.galaxy__system:focus-visible .galaxy__star` 改为 accent 3px + 外发光 |
| P4 `--color-border-strong` 当文字色 | 高 | **已修**（仅发现的那一处） | `.geo-grid__none` 改 `--color-muted`；其余同类用法本轮未逐一排查，见 §6 |
| P5 地点表 8 列溢出 | 中 | **不改**（判为可接受） | `.geo-table-wrap` 已有 `overflow-x:auto`（`geo.css:170-175`），宽表横向滚动而不是挤坏布局；验收报告把它记成「列不可见」是因为截图时没滚动 |
| P6 123/127 数值列未右对齐 | 中 | **未修** | 需要逐表改 `text-align`，且要先定义「哪些列是数值列」；已在 §6 记为待办 |
| P7 字号 25 档 + SVG 5px | 中 | **部分修** | 令牌层已收成七档（设计师交付），但既有规则里仍散着 rem/px；SVG 5px 标签未动（星图重排超出本批） |
| P8 错误态两套外壳 | 中 | **未修** | `StateViewPanel` 自有错误卡与共享 `FailureCard` 不一致；改它要动容器单元的组件 |
| P9 常驻外壳吃 59% Tab 停靠点 | 中 | **未修** | 需要给外壳做 roving tabindex / skip link，属交互层改动 |
| P10 id 截断 6 位全撞车 | 中 | **已修** | 改截尾部；两处测试夹具方向也一并纠正（原夹具 `padEnd` 正好为「截头部」背书） |
| P11 概览 5 卡挤 4 列 | 低 | **未修** | 需要改成 `auto-fit` 或 5 列，属 CSS 小改但会影响既有快照，见 §6 |
| P12 运行中 CSS 落后源码 | 中 | **已修** | 重新 `pnpm build` + 重建宿主后，实测 678 个类全部有定义（`ui-class-check`），首屏判词与新 IA 均生效 |

## 3. 行为证据（走真入口，不是单测）

- **新 IA 生效**：CDP 探针读出 `world-tab-button-{pulse,beings,events,layers,outputs,ops}` =「此刻,生灵,事件,分层,产出,运维」，`radiogroup:layer-family-switch` =「此刻的账本4 层 / 事实日志5 层」，两组层页签各 4 与 5 个。
- **首屏判词读真数据**：判词读 `world_overview`、事件读 `event_feed`，两者都是页面已持有的查询，这一屏不额外发请求（`WorldPulse` 单测断言 `invoke` 次数不变）。
- **账本族四层**：分层 → 此刻的账本 → 地理/经济/生态/文明，四张截图各层读数与后端一致（地理 9 区域 18 地点；经济国库 596,001、18 市场全挂牌；生态 690 物种 1,041,895 g；文明帝国、人口 767、科技 4/8）。
- **日志族**：切到「事实日志 5 层」后层清单变为政治/军事/探索/舞台/产业，且账本族的层选择不丢。
- **事件页**：真事件行（`narrative.tick_digest by system:6`、`being.contact by system:5`，主体是完整 26 字符 base32）。
- **截图**：`.tmp/state-shots/n0-pulse.png` … `n8-outputs.png` 共 9 张 + `ia-map.json` + `n-facts.json`。

## 4. 门禁（安静树上，全部 exit 0）

```bash
pnpm -C apps/studio exec tsc --noEmit          # 0 错
pnpm -C apps/studio exec vitest run            # 65 文件 / 943 测试（基线 930，+13）
python tools/dev/ui-class-check.py             # OK (678 css classes, 573 jsx tokens, 0 orphans, 0 dead blocks)
pnpm -C apps/studio build                      # dist/index-DbVuDj7o.js 659,313 B + index-CwV2aIa-.css 98,788 B
just test-e2e-rebuild && just test-e2e         # PASS ready_in=0.43s freshness=ok
just verify                                    # exit 0（studio 943、python 689）
```

## 5. 偏差

1. **验收报告的 CSS 已过期**。报告只对 17:32 渲染的 `index-DtjHIj_J.css` 成立，而该构建在我拿到报告时已不在磁盘。我在新构建上重新探针取证，而不是照报告改。
2. **P5 判为「不改」**。报告说「表 1002px vs 容器 882px」是溢出，但 `.geo-table-wrap` 本来就有 `overflow-x:auto`；这属于「滚动后可见」，不是布局破。我没有为一条不成立的缺陷改代码。
3. **P1 由并行单元修复**，我复核而非重做。报告的措辞提醒过这一点（`WorldPulse.tsx` 命名正对应 P1 方向）。
4. **两个孤儿类是我自己造成的**。UX 单元写了类名、CSS 却挂在无人覆盖的接缝上；`ui-class-check` 抓到后才补。第一版我把行类名写成 `.event-feed__row`（全仓不存在），门禁没报是因为死样式检查按块前缀比对——**门禁绿不等于规则会命中**，这条已写进验收结论。
5. **测试夹具的方向错误被一并纠正**。`idOf(prefix) = prefix.padEnd(26,'A')` 让尾部恒为 `AAAAAA`，于是「截前 6 位」的断言天然成立；改成 `padStart` 后才真正测到尾部。
6. **`just test-e2e-rebuild` 不重编前端**。第一次重建后运行的仍是旧界面（页签还是 8 个），必须显式 `pnpm build`；随后又因 `apps/studio/src-tauri/target` 与 `.tmp/target-main` 两份产物并存触发 `ambiguous-artifact`，删陈旧那份才恢复。
7. **本批零 Rust 改动**、零 IPC 契约改动、零 npm 依赖新增；`SchemaVersion` 仍 8，两条金样未重生成，六臂基线未动。

## 6. 未验证 / 待办

- **P6 数值列右对齐**（123/127 未对齐）、**P7 剩余硬编码字号与 SVG 5px**、**P8 错误态两套外壳**、**P9 常驻外壳的 Tab 停靠点**、**P11 概览 5 卡布局**未修。
- **`--color-border-strong` 当文字色的其他实例**未逐一排查，只改了验收报告点名的那一处。
- **分层分区在面板之前有约 250px 解释文字**，实测首屏看不到地图本身（截图 `n1-geography.png`）。这是「解释优先」的副作用，属于下一轮密度调整。
- **`StateViewPanel` / `LayerViewPanel` 内部的层选择行仍是「伪 tabs」**（无 roving tabindex，键盘要逐个 Tab 才能横向移动）。
- **2560×1440 / 1920×1080 与 1280×720 三种视口只实测了 1600×1000**；更窄的降级路径（`geo.css:157` 的 `max-width: 640px`）未截图。
- **亮色主题不存在**，本轮只打磨暗色。
- 两个后端真缺陷（凭空造币、690 物种全在营养级 0）**不在本 job 范围**，见 contract「不属于本 job」。

## 7. 与前序 job 的关系

- 依赖 JOB-0078（「现状」四层读口 + `world_state_view` 命令）与 JOB-0077（六分区所需的 `world_overview` / `event_feed` 已在位）。
- JOB-0060 立的「页签常驻挂载 → 新面板必然多发一次 invoke」教训在本批再次生效：新增「此刻」分区后 `App.test.tsx` 的三条 `not.toHaveBeenCalled()` 立即变红，修法是注入替身而不是放宽断言。
- 2026-11-21 用户立的中文规则（m21095）：本批全部新增注释、文档、提交说明为中文；既有英文注释未整体转换。

## 8. 结论

界面从「12 个平铺页签」变成「6 个分区 + 两族账本切换」，首屏第一次能在 1600×1000 的一屏里同时给出判词、数字与最近发生；四条高危缺陷（首屏无信息、空态同形、星图无焦点环、占位符 1.70:1）已修并有截图或量测证据；id 撞车这个真缺陷也已修。**但十二条里仍有五条未修**（P6/P7 余项/P8/P9/P11），另有一个密度问题（分层分区解释文字挤掉地图）。这些都在 §6 列明，没有以「已全部解决」收尾。
