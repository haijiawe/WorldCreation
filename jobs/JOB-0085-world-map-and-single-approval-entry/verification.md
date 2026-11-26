# JOB-0085 验收记录：世界页地图分区 + 审批提交唯一入口

| 项 | 内容 |
| --- | --- |
| 提交 | deea70c |
| 规模 | 18 个文件，+2,725 / −130（18 files changed, 2725 insertions(+), 130 deletions(-)）|
| 环境 | Windows 11 26200 · Node v24.21.0 · pnpm 9.15.0 · vite 8.3.8 · Edge headless（CDP 9333） |
| 起始 HEAD | dd6996e（JOB-0084 绑定） |

## 1. 结果

**已交付。** 世界页多了一个第 2 分区「地图」：一张可缩放（0.5×–8×）、可平移、可点选、可键盘操作的 SVG 世界地图，点一格看该区的地址、气候编号、食物容量、地点清单与归属事件；事件归属按 subject 的当前所在地推算，界面上把推算方式与「只含已加载这一页」写明。审批提交表单从「窄栏 + 审批页各一份」收成一处，窄栏只留跳转。顺手删掉 `AgentDock.tsx` 里重复声明的 `DockSnapshot`（TS 声明合并让它一直没报错）。

三条验收命令全绿：`tsc` exit 0、`vitest` **72 文件 / 1046 条**、`ui-class-check` **748 类 / 630 token / 0 孤儿 / 0 死样式**。**Rust 门禁未运行**：本批 `.rs` 一字未改。

## 2. 变更清单

**新增（apps/studio/src/map/，7 个文件）**

| 文件 | 行数 | 作用 |
| --- | --- | --- |
| `mapView.ts` | 153 | 三层坐标（栅格 / 内容 / 屏幕）与变换的纯函数：`clampZoom`、`panBy`、`zoomAt`、`contentExtent`、`cellOrigin`、`cellCenter`、`cellOf`、`screenToUser`、`round2`；常量 `MAP_CELL=132`、`MAP_GUTTER=28`、`MAP_ZOOM_MIN=0.5`、`MAP_ZOOM_MAX=8`、`MAP_ZOOM_STEP=1.25`、`MAP_PAN_STEP=36` |
| `mapView.test.ts` | 139 | 19 条表驱动用例 |
| `WorldMap.tsx` | 542 | 纯 SVG 画布：密度四档着色、地点圆点（实心＝无市场，带环＝有市场）、选中描边、缩放读数、图例、键盘（方向键平移 / `+``-` 缩放 / `0` 复位 / `Esc` 取消） |
| `WorldMap.test.tsx` | 214 | 21 条 |
| `MapSection.tsx` | 483 | 分区容器：`useGeographyView` 读地理层、`attributeEvents` 做事件归属、右侧详情面板、三态（loading / error / empty） |
| `MapSection.test.tsx` | 352 | 19 条 |
| `map.css` | 469 | 全部走令牌，**零十六进制** |

**修改（6 个文件）**

| 文件 | 改动 |
| --- | --- |
| `apps/studio/src/pages/world/sections.ts` | `WorldSectionId` 加 `'map'`；`WORLD_SECTIONS` 在 `pulse` 之后插入一项（label「地图」、question「这个世界长什么样？哪一块住着谁、那里发生了什么？」、`reads: ['world_state_view','being_list','event_feed']`、`group: 'world'`） |
| `apps/studio/src/pages/WorldPage.tsx` | `WorldFrame` 的 section map 里挂 `<MapSection client={stateViewClient} worldId beings={beings.state} events={events.state} active={activeSection === 'map'} onOpenEvents={() => openSection('events')} />`；地图不再自己发 `being_list`/`event_feed` |
| `apps/studio/src/pages/world/worldIa.test.tsx` | 页签全等清单插入「地图」；`data-group-start` 从 `beings` 移到 `map`（`beings` 现在为 `null`）；方向键目标从 `pulse→beings` 改成 `pulse→map` |
| `apps/studio/src/agent/AgentDock.tsx` | 删掉提交表单与它的六个 state、`onSubmit`、`isApprovalTool`/`isApprovalScope` 两个收窄函数；`data-testid="agent-dock-submit"` 段落改成「提交审批请求」标题 + 一句说明 + `agent-dock-open-submit` 跳转按钮（无 `onOpenApprovals` 时渲染 `agent-dock-submit-nowhere`）；头注释新增「一处入口」一节；**同时删掉重复声明的 `export interface DockSnapshot`** |
| `apps/studio/src/agent/AgentDock.test.tsx` | 原「提交后回执说入队」用例改成「窄栏里不再挂提交表单，只把用户送到唯一入口」（断言 `approvals-submit-form` 为 null、`textbox` 数量 0、点击调用 `onOpenApprovals` 一次、`submit` 未被调用）；新增「没有跳转目标时说明白」一条。13 → 14 条 |
| `apps/studio/src/agent/AgentDockRail.test.tsx` | 「这一栏做不到什么」里原断言「唯一的文本框是 `approvals-submit-note`」改成「一个文本框都没有」；「写动作三态」的两条从 `submit` 改钉 `decide`（批准 #1）。7 条不变 |

**文档**：`docs/03-implementation-plan.md`（两行）、`docs/07-studio-ui-and-projection.md` §3.2 与 §5、`README.md`（JOB-0084 段之后一段）。

## 3. 实测证据

环境：`D:\WorldCreation`，HEAD 提交前为 dd6996e。

### 3.1 类型与测试

```
cd 'D:\WorldCreation\apps\studio'; npx tsc --noEmit -p tsconfig.json
→ TSC EXIT=0
```

```
cd 'D:\WorldCreation\apps\studio'; npx vitest run --reporter=dot
→ Test Files  72 passed (72)
→       Tests  1046 passed (1046)
→   Duration  11.75s（另一次 10.89s）
→ VITEST EXIT=0
```

逐文件读数（单独跑）：

| 文件 | 条数 |
| --- | --- |
| `src/map/mapView.test.ts` | 19 |
| `src/map/WorldMap.test.tsx` | 21 |
| `src/map/MapSection.test.tsx` | 19 |
| `src/agent/AgentDock.test.tsx` | 14（改前 13） |
| `src/agent/AgentDockRail.test.tsx` | 7（不变） |

合计 +3 文件 +60 条（JOB-0084 收口为 69 文件 / 986 条）。

### 3.2 类名门禁

```
cd 'D:\WorldCreation'; python tools/dev/ui-class-check.py
→ ui-class-check: OK (748 css classes, 630 jsx tokens, 0 orphans, 0 dead blocks)
→ UICLASS EXIT=0
```

改前 692 类 / 583 token。`map.css` 的十六进制实测为 0 处：

```
Select-String -Path apps\studio\src\map\map.css -Pattern '#[0-9a-fA-F]{3,8}'
→ （无输出）
```

### 3.3 真实页面（CDP 截图）

无 Tauri 宿主时所有 IPC 失败，四页只剩错误态，所以本批建了临时预览壳 `apps/studio/map-preview.html` + `map-preview.tsx`（假 client 返回 7 个 region / 6 个 location / 36 beings / 5 events，`import './src/styles.css'` + `initTheme()`），**截图后两个文件已删除**（`git status` 确认干净）。驱动器 `.tmp/shot.mjs`（headless Edge + CDP，钉 `prefers-color-scheme` 后导航、等 `readyState==='complete'`、`Page.captureScreenshot`）。

产出：

| 文件 | 尺寸 |
| --- | --- |
| `.tmp/preview/v13-map-light.png` | 69,626 B，1440×1000 |
| `.tmp/preview/v13-map-dark-selected.png` | 98,030 B，1440×1000 |
| `.tmp/preview/v13-map-zoom-light.png` | 105,037 B，1440×1000 |

观察：亮/暗两套皮肤下地图块（1px 边框 + 圆角）与详情栏都成立；选中格是 2.5px 强调色描边，厚度在缩放下不变；右侧详情给出坐标、名称、id、气候编号、食物容量、地点数、活人数，再列地点（「有市场（挂牌于 tick 412）」）与归属事件（含三句 caveat）；放大到 ×1.95 时内容按窗口裁切、文字随缩放变大，工具栏读数同步变成 ×1.95。

## 4. 行为覆盖

**`mapView.test.ts`（19）**：`clampZoom` 夹取与非法输入（NaN/Infinity 退回 1）、`panBy` 平移、`zoomAt` 锚点不动（缩放前后锚点屏幕坐标相等）、`contentExtent` 含留白且零格不为 0、`cellOrigin`/`cellCenter` 几何、`cellOf` 命中与越界返回 null、`screenToUser` 与 `zoom`/`pan` 的复合换算、`round2` 收尾。

**`WorldMap.test.tsx`（21）**：`densityStep` 八行表驱动（0/1/25/49/50/75/100/200 与最大值的关系）；格子名字与坐标；`aria-label` 含坐标；12 字截断（实测 `'一个非常非常长的区域名…'`）；`data-density` 取 4/1/0；地点圆点 `market` 真假、只铺 9 个时写 `+2`；空地虚线 rect 数量与 `--faded` 数量；点击回调；`aria-pressed`/`data-selected`/选中提示；Enter 与空格都选中；缩放读数 ×1.00 → ×1.25 → 复位；「地图外」；归属事件徽章 `9+`；图例含「深浅只表示活人相对密度」与「气候是编号」。

**`MapSection.test.tsx`（19）**：`attributeEvents` 五条（subject 是地点 / 是活着的 being / 死人不认领 / 认不出计入 unplaced / 区域不在清单宁可 unplaced）；`gridSize` 两条；`useGeographyView` 三条（无世界不发请求、`active=false` 不发请求且停在 loading、`enabled` 变 true 才读）；读取三条（tick 进说明、读失败重试调用 2 次、无区域是空态不是故障）；选中与详情（未选提示、点格给坐标/名称/id/四项读数/地点清单、再点取消、事件列表与 caveat 三句、徽章与计数同源、事件不可读时说「读不出来」且计数为 `—`、「在事件分区看全部」回调）。

**`AgentDock.test.tsx`**：窄栏里 `approvals-submit-form` 不存在、`textbox` 数量 0、跳转按钮调用一次、`submit` 未被调用；无跳转目标时渲染 `agent-dock-submit-nowhere`。

**`worldIa.test.tsx`**：页签文字全等清单含「地图」；`data-group` 与 `data-group-start` 随新分区更新；`ArrowRight` 从「此刻」到「地图」。

## 5. 确定性和恢复

- 视图状态（`zoom`/`pan`/`selectedRegionId`）只在内存，不落盘、不进 URL、不写世界状态；重开页面回到 `MAP_VIEW_INITIAL`。
- `round2` 把累积平移收到两位小数，避免拖动产生 1e-14 尾巴导致快照不稳定。
- 地图不写任何 IPC；读失败只影响本分区显示，不影响世界页其它分区。
- 无 `SchemaVersion` 改动、无契约改动、无金样重生成、无六臂基线移动——本批是纯界面。
- 回滚：`git reset --hard dd6996e` 即回到 JOB-0084 收口状态，无数据迁移。

## 6. 偏差

1. **自造的死常量被 `tsc` 抓住**：`WorldMap.test.tsx` 留了一个未使用的 `REGION_B`，`tsc` 报 `TS6133: 'REGION_B' is declared but its value is never read`（exit 1）。删掉该常量后 exit 0。删的是死字面量，没有删任何断言。
2. **一条测试把自己跑成 OOM**：`MapSection.test.tsx` 最初把 `client` 建在 `render` 里，`useGeographyView` 的 effect 依赖 client ⇒ 每次渲染都 `setPhase` ⇒ 无限循环，vitest 报 `Worker exited unexpectedly with exit code 134`（堆 4082 MB）。修法是提到 describe 作用域常量。
3. **容器侧同类坑**：`MapSection` 里 `const beingRows = ... : []` 每次渲染都是新引用，喂给三个 `useMemo` 等于白算。改成模块级 `EMPTY_BEINGS` / `EMPTY_EVENTS`。
4. **错误卡字段写错**：`StateViewFailure` 只有 `{code, reason, title, explanation, recovery, retryable}`，没有 `message`/`correlationId`；`tsc` 抓住后改成 `title={failure.title} code={failure.code ?? '（无稳定码）'} message={failure.explanation} recovery={failure.recovery}`。
5. **三个孤儿类被门禁抓住**：`map-detail__empty`、`map-panel__head` 只有类名没有样式，`map__spots` 则相反（挂了类名但没有规则）。前两个补成真实布局（flex column + gap），`map__spots` 直接删 className（`data-testid` 保留）。
6. **截图用了一次性预览壳**：本机没有 `studio-host.exe`，Tauri IPC 全失败，四页只剩错误态。为了看到地图的真实样式，建了 `map-preview.html`/`map-preview.tsx` 假数据壳，截图后删除。**这证明的是样式与布局，不是真实宿主下的数据通路。**
7. **顺手删掉一处重复声明**：`AgentDock.tsx` 的 `export interface DockSnapshot` 在 HEAD 里出现两次（成员完全相同）。TS 允许同类型成员合并，所以 `tsc` 一直绿。本批删掉第二份。

## 7. 未验证与风险

1. **真实 Tauri 宿主未跑**：本机没有可用的 `studio-host.exe`，地图的数据来自假 client。真实 `world_state_view(layer='geography')` 与本视图的字段对应关系是照契约写的，但没有在真实 IPC 往返上取证。
2. **事件归属是推算不是事实**：`EventRow` 无地点字段（见 contract「不属于本 job」第 2 条）。界面上写明了推算方式，但「某条事件当初发生在哪」这个问题在模型里无法回答。
3. **气候没有名字表**：`climate_code` 是 `u8` 编号，所以图例只能写「气候是编号、不参与着色」。给人看的地图缺一层语义。
4. **只在 7 个 region 的 fixture 上看过**：真实世界可能几十个 region，缩略态下的标签重叠与疏密没有实测。
5. **小世界居中留白偏大**：4×3 的世界铺在 1440 宽窗口里，SVG 居中会留大片空白。属观感，未改。
6. **窄栏跳转只在测试里点过**：`onOpenApprovals` 的真实接线（`App.tsx` 把 `setPage('approvals')` 传进 `AgentDock`）是既有代码，本批未在真实宿主里点一次。
7. **没有性能基准**：region 数量线性对应 DOM 节点（每格一个 `<g>`），未测 100+ 区的手感。没有虚拟化，因为地图本来就要一屏看全貌。
8. **星图暗色仍未复核**：JOB-0084 记下的那条遗留，本批没有动星图。

## 8. 安全与性能

- 零新增 npm 依赖：地图是手写 SVG，没有引图形库。
- 零新增 IPC 命令、零新增契约字段、零 `SchemaVersion` 变更。
- 不拼 HTML、不用 `dangerouslySetInnerHTML`、不 `eval`；所有文本走 React 文本节点。
- IPC 只在 `active` 且 `worldId` 非空时发出；页签常挂载但后台不空跑。
- 空数组引用常量化 + `useMemo` 依赖收敛，避免每次渲染重算归属与密度。
- 已知成本：归属是 O(事件数) 的线性扫描，事件只含已加载那一页，量级由 `event_feed` 分页限制。

## 9. 关闭

三条验收命令 exit 0；九个新增/修改的行为面都有测试钉住；截图三张（亮/暗/放大）在案；文档与 README 已更新；`.rs` 未改所以 Rust 门禁按规则不运行并在此声明。本 job 关闭。
