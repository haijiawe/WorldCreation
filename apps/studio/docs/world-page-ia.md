# 世界页信息架构与交互流程（本次落地说明）

本文记录 `apps/studio` 世界页这一轮信息架构（IA）与交互流程改动：改了什么、为什么这么改、
哪些取舍是**有意**的、哪些问题还没解决、以及验收证据。
只描述已经落到代码里的东西；设想与待办单独放在第 7、8 节，不与已实现内容混写。

> 2026-12-02 校正：JOB-0085 已把「地图」落为第 2 个分区，实际一级结构是 **7 个分区**；本文原先把这次改动停在 6 个，现已按 `sections.ts` 的 `WORLD_SECTIONS` 对齐。

## 0. 边界

| 项目 | 约定 |
| --- | --- |
| 写作用域 | `src/pages/**`（含 `src/pages/world/**`）与本文档。 |
| 未改 | `src/theme/**`、`src/styles.css`、`src/state/**`、`src/views/**`、`src/cards/**` 等各面板目录（含其 CSS）、`crates/**`、`src-tauri/**`、`packages/contracts/**`。 |
| 依赖 | 未新增任何 npm 依赖，未新增任何 `invoke` 命令。 |
| 数据 | 不编造任何数值；后端没有的能力在界面上标注「未接入」（见第 6 节）。 |
| 注释/文档 | 一律中文。 |
| 相关文档 | 颜色、字号、圆角等**样式层**规则见 `apps/studio/docs/视觉规范.md`（另一单元所有），本文不重复定义样式令牌。 |

## 1. 改动前的问题

四条，都能在改动前的代码里指认：

1. **一级页签 8 个平铺，语义混杂。** 改动前 `WorldPage.tsx` 的 `tabs` 数组是
   生灵 / 事件 / 叙事 / 卡片 / 成长 / 诊断 / 现状 / 五层。八项里其实有四类东西挤在同一层：
   数据视图（生灵、事件）、导出物（叙事、卡片）、分层视图（现状、五层）、运维动作（成长、诊断）。
   读者无法从页签文字判断「这一项和那一项是什么关系」。
2. **两套层切换器同级并存。** 「现状」内层 4 层（地理/经济/生态/文明，读 `world_state_view`），
   「五层」内层 5 层（政治/军事/探索/舞台/产业，读 `world_layer_view`）。两屏长得几乎一样，
   但回答的是两类问题：一个是「现在账上有多少」，另一个是「从事实日志里裁出的窗口，可能看不到」。
   把这两种答案做成同级页签，读者必须先点进去才知道区别。
3. **首屏只有数字，没有「正在发生什么」。** 改动前默认落在「生灵」，首屏是一张最多 25 行的表格；
   事件必须切页签才看得到。也就是说，打开世界页第一眼读到的是「谁活着」，而不是
   「这个世界是不是在动、刚才发生了什么」。
4. **空态与错误态两套写法。** 生灵有空态成因分析（`beingEmptyCopy` → `being-list-empty-reason`，
   区分「没选世界 / 世界还没推进 / 没有生灵 / 全员已死亡 / 当前页为空」），事件流只有一句固定
   文案；而「现状」面板另有一套自己的错误卡（`state-view-error` + 自有标题/错误码/解释/恢复建议），
   与其它面板共用 `panelStates.tsx` 的 `FailureCard` 结构不一致。

## 2. 新的一级结构：8 → 7 个分区

一级导航从 8 个塌成 7 个，并给每个分区一句「这一区回答什么问题」。清单唯一权威在
`src/pages/world/sections.ts` 的 `WORLD_SECTIONS`，页签条与首屏分区地图都从它派生
（两处各写一遍必然漂移，漂移后地图会指向不存在的分区）。

| 分区（页签文字） | 回答的问题 | 读什么 | 语义组 |
| --- | --- | --- | --- |
| 此刻 | 世界现在处在什么状态？最近发生了什么？ | `world_overview`、`event_feed` | 现在 |
| 地图 | 这个世界长什么样？哪一块住着谁、那里发生了什么？ | `world_state_view`、`being_list`、`event_feed` | 世界内容 |
| 生灵 | 谁在这个世界里活（或死）着？ | `being_list` | 世界内容 |
| 事件 | 已经提交了哪些世界事实？ | `event_feed` | 世界内容 |
| 分层 | 按层看：此刻的账本，还是事实日志？ | `world_state_view`、`world_layer_view` | 结构 |
| 产出 | 从这个世界导出了什么？（散文与角色卡） | `narrative_query`、`list_character_cards` | 产物 |
| 运维 | 数据怎么写出去、模型与诊断现在怎么样？ | `growth_export`、`export_world`、`model_download`、`ai_status`、`diagnostics_report` | 系统 |

合并的只有两组**本来就是同一类**的东西：

- 叙事 + 卡片 → 产出（都是从这个世界向外导出的东西）；
- 成长 + 转账 + 模型 + AI + 诊断 → 运维（都是一次性的写出门/下载/自检动作，不是日常阅读对象）。

**没有**把两个都要频繁读的数据视图并到一起（生灵与事件仍是两个分区）：它们的筛选语义、
分页语义、空态成因都不一样，合并只会把两种「为什么这里是空的」混成一句。

语义组（现在 / 世界内容 / 结构 / 产物 / 系统）**不额外占一行**：它只体现在页签条上的分组分隔线
（`.world-tabs__tab[data-group-start]`）与首屏地图的分组标题上。给组再加一层可点的 tablist
会重新制造第 1 节里的那个问题——层级越多，读者越要猜「我现在在哪一层」。

## 3. 首屏「此刻」

`src/pages/world/WorldPulse.tsx`，默认分区。四块，阅读顺序就是「一句话 → 证据 → 变化 → 去哪儿」：

1. **判词**（`world-pulse-verdict-line`，`data-kind` 五档）：`loading` / `unavailable` /
   `world-fresh`（tick 0）/ `revision-behind`（投影落后）/ `running`。判词是本屏最大一行字，
   字号大于面板标题：读者先拿结论，再决定要不要看细节。判词由纯函数
   `pulseVerdict(status, row)` 推出，没有 `Date.now()`、没有随机、没有副作用。
2. **概览卡**（`OverviewGrid`）：判词的证据（tick、日历、revision、生灵数、地点数）。
3. **最近发生的**（`world-pulse-events`）：`event_feed` 里 `sequence` 最大的 3 条，
   附「查看全部事件（可翻页）」。
4. **分区地图**（`world-section-map`）：七个分区各自回答什么。是**真按钮**，点了就切分区——
   地图与导航共用同一份清单，地图不会指向不存在的分区。

### 3.1 为什么这一屏不新增请求

判词读 `world_overview`，最近事件读 `event_feed`：两者都由 `WorldFrame` 已经持有
（世界条与概览卡共用同一个查询）。所以「此刻」没有引入任何新 `invoke`，
切到世界页的请求数不变，测试里的调用计数也不变。

### 3.2 为什么概览卡从「每屏都有」搬到「只在此时」

改动前 `OverviewGrid` 固定挂在页签区**上方**，任何分区都占一块屏。而世界条是 sticky 常驻的，
已经显示 tick / 日历 / 生灵数 / 地点数 / 投影健康芯片——同一组数字在每一屏被画两遍。
现在概览卡只在「此刻」出现，作为判词的证据；其它分区把这块屏还给了内容本身。

代价（有意接受）：`revision` 与 `page revision` 这两个数字从此只出现在「此刻」。
世界条保留的是 tick 与健康芯片，所以「投影落后」这件事仍然在任何分区可见，
只是要核对具体数字需要回到「此刻」。

## 4. 「分层」：分区 + 两族 + radiogroup

`src/pages/world/LayersSection.tsx` + `src/pages/world/layers.ts`。

- **家族切换器**用 `role="radiogroup"`（`layer-family-switch`，`aria-label="分层家族"`），
  两个选项「此刻的账本」（4 层）/「事实日志」（5 层）。选中态 `aria-checked`，
  roving `tabindex`，方向键（←→↑↓）移动焦点**并**选中、首尾环绕、Home/End 跳首尾。
- 两族面板**都常驻挂载**，非活动那一族只切 `hidden`（`layer-family-panel-state` /
  `layer-family-panel-fact`）。与一级页签同一条约定：卸载会丢掉已读到的行并重发请求。
- 家族说明（问题、读哪个命令、有哪几层）与**该族独有的注意事项**（日志族的 coverage 判决）
  单独成行：`layer-family-detail`、`layer-family-caveat`。「这段历史看不到」与「没有发生」
  的区别不是面板内部细节，必须写在选择器旁边。

### 4.1 为什么家族切换器不是第三个 tablist

这是本次最需要解释的取舍。三条路都考虑过：

| 方案 | 代价 | 结论 |
| --- | --- | --- |
| A. 合并成一个 9 层选择器 | 需要 `state/StateViewPanel.tsx` 与 `views/LayerViewPanel.tsx` 接受受控 `layer` prop——两目录不在本单元写作用域；而且合并会把「当前状态」与「历史窗口」混成一份选择，恰好丢掉要讲的那个区别 | 不做（见第 8 节后续信号） |
| B. 保留两个一级页签（现状 / 五层） | 就是第 1 节的问题 2；两屏同形，读者必须先点进去才知道区别 | 不做 |
| C. 收进一个「分层」分区，家族用 radiogroup，层仍由各面板自己的 tablist 说了算 | 多一层选择；但每一层的语义都被一句话说明了 | **采用** |

选 radiogroup 而不是 tablist 的两处实质差别：

- **语义**：它选的是「用哪一份数据」，不是「看哪一格内容」。用 tablist 表示两族，会让它和
  面板内部那两条层选择行在语义上完全等价，键盘用户会遇到三层同形控件，却不知道哪一层在换什么。
- **键盘**：radiogroup 的方向键按 APG 同时移动焦点与选中项，与 tablist 相同；但两层叠在一起时，
  形状不同至少能让读者分辨「我刚才换掉的是数据源，不是层」。

**层仍然是面板自己那条 tablist 说了算**——那是唯一权威，本页不重复实现层选择。

视觉上因此出现第三种控件形态，这是有意的：

| 形态 | 用途 |
| --- | --- |
| 下划线页签（`.world-tabs__tab`） | 换分区（换「页面」） |
| 胶囊页签（`.state-panel__tabs` / `.layer-tabs__tab`） | 换同一面板内的数据切片（换「层」） |
| 边框选项块（`.world-family__option`） | 换「用哪一份数据」（换「家族」） |

第二种与第三种不是同一个东西：前者在面板**内部**，后者在面板**之上**。把它们做成同一形态，
正好抵消这次改动想消除的混淆。

## 5. 空态与错误态的一致性

- `src/pages/world/states.ts` 新增 `eventEmptyCopy(row)`，与既有的 `beingEmptyCopy(row)` **同形**：
  `{ kind, text, detail }`，`kind` 为 `unknown` / `world-fresh` / `page-empty`。
  事件分区（`event-feed-empty-reason`）与首屏（`world-pulse-events-empty-reason`）读同一个函数，
  所以同一份「空」不会出现两种解释。
- 诚实边界：`WorldOverviewRow` **没有**事件条数字段，所以 `page-empty` 分支明说
  「概览不提供事件总数，无法断定是从未产生事件还是分页边界」，不假装知道总数。
- **判词不重复画错误卡**：概览读不出来时判词只说「暂缺」并指向下面的概览卡。
  同一份失败在一屏里出现两次，读者会以为是两处不同的故障。
- 判词本身不是 live region：它随查询结果变化，首屏加载会变两三次，用 `role="status"`
  会把中间态全部念出来。真正的 live region 是各面板的背压卡（`panelStates.tsx` 里已有）。

## 6. 未接入的东西，界面上怎么标

| 能力 | 现状 | 界面表现 |
| --- | --- | --- |
| `advance_world`（推进世界） | 不在本页实现，由外壳通过 `advanceSlot` 注入 | 外壳传了槽位：世界条渲染真实按钮，「此刻」说明「推进动作由世界条提供（`advance_world` 是唯一的写命令）」。**没传槽位**：世界条显示「推进动作未接入…」占位（`world-bar-advance-placeholder`），「此刻」同步标注「未接入」，不放假按钮（`world-pulse-honesty`）。`App.tsx` 目前是传入的。 |
| 事件总数 | 契约里没有这个字段 | 只说「最近 3 条」，从不声称「一共只有 N 条」 |
| 日志族 coverage | 由 `world_layer_view` 自己给判决 | 判决阶梯留在该面板的说明里；家族切换器旁只提醒「可能是看不到，而不是没有」 |

## 7. 键盘可达性与读屏（已落地清单）

| 控件 | 模式 | 键盘 |
| --- | --- | --- |
| 一级分区（`world-tab-root`） | `tablist` / `tab` / `tabpanel`，`aria-selected`、`aria-controls`、`aria-labelledby` | roving `tabindex`；←/→ 循环；Home/End；焦点跟随选中项 |
| 分层家族（`layer-family-switch`） | `radiogroup` / `radio`，`aria-checked`、`aria-describedby` 指向说明 | roving `tabindex`；←→↑↓ 循环；Home/End；焦点与选中同步；空格/回车走原生 click |
| 首屏地图按钮、`world-pulse-open-events` | 原生 `button` | Tab 可达；`:focus-visible` 有 2px 描边（`world.css`） |
| 页签面板容器 | `tabpanel` | `tabindex={0}`，可滚动区域可聚焦 |

**程序化跳转的焦点交接。** 首屏地图按钮、「查看全部事件」、以及分层面板里的「跳到诊断」
都在某个分区面板**内部**；切分区后那块 panel 变成 `hidden`，浏览器会把焦点丢回 `body`。
所以这三条路径统一走 `WorldPage.tsx` 的 `openSection(id)`：切完分区后把焦点放到目标页签上
（页签条常驻可见，交接不打断阅读）。点页签本身不改焦点——那是用户已经按下的位置。

新增元素没有引入 `outline: none`，焦点样式统一走 `:focus-visible`（未改 `styles.css` 与 `theme/**`）。

## 8. 已知缺口与后续（未做，需要决策或越界）

1. **两族的层选择行仍是「伪 tabs」。** `state/StateViewPanel.tsx` 与 `views/LayerViewPanel.tsx`
   内部的层选择行有 `role="tab"` 与 `aria-selected`，但没有 roving `tabindex`、没有方向键、
   没有 Home/End、没有 `aria-controls` 与 `tabpanel` 角色。它们各自的测试锁定了现有行为，
   目录又不在本单元写作用域，所以本次未改。建议由各自单元按 `pages/world/WorldTabs.tsx`
   同款实现补齐；若要复用同一个组件，需要先决定它放在哪一层（当前 `WorldTabs` 在 `pages/` 下，
   被 `state/`、`views/` 引用会形成「面板目录依赖页面目录」的反向依赖，
   而 `AGENTS.md` 禁止无明确所有者的 `shared/`）。
2. **`StateViewPanel` 自有错误卡与 `panelStates.tsx` 的 `FailureCard` 不一致。**
   两处的结构、字段名与按钮文案都不同。正确做法是让前者复用后者，但这同样跨目录，
   且 `panelStates.tsx` 的位置需要先定（同上）。在此之前，同一类失败在两个面板里长得不一样——
   这是已知缺口，不是本次引入的。
3. **`world.css` 仍使用裸 rem 字号与 `--radius` 别名。** 视觉规范 §9.6 已列出该文件的原始值，
   属于本单元（`pages/world.css` 所有者）后续按令牌迁移的工作。本次新加的规则沿用了邻接规则的
   写法以保持文件内一致，没有在同一次改动里夹带全局字号迁移。
4. **彻底合并 9 层选择器的信号。** 如果后续出现「读者反复在两个族之间来回找同一层」的反馈，
   再考虑方案 A：那时需要 `state/` 与 `views/` 接受受控 `layer` prop，
   并且必须在界面上保留「账本 vs 日志窗口」的区别（否则等于把本次修掉的问题放回去）。
5. **`src/pages/world/layers.ts` 里 `FACT_LAYER_LABELS` 是一份局部标签表。**
   `views/LayerViewPanel.tsx` 的 `LAYER_LABELS` 未导出，跨目录又不可改，所以这里配一份可缺省的
   副本：新加一层找不到中文名就退回显示层 id。测试
   （`worldIa.test.tsx` 的「层标签与面板真实渲染一致」）会拿面板渲染出的 `layer-tab-<name>`
   文本核对这张表，漂移会被抓出来。`views/` 导出 `LAYER_LABELS` 后本表应改为引用。

## 9. 验收证据

| 检查 | 命令 | 结果 |
| --- | --- | --- |
| 类型 | `pnpm -C apps/studio exec tsc --noEmit` | 退出码 0，无输出 |
| 测试 | `pnpm --filter studio test` | 86 个测试文件、1,299 条测试全部通过（2026-12-02 当前读数） |

新增/改写的测试在同文件 `src/pages/world/worldIa.test.tsx`，覆盖：

- 一级分区恰好是 7 项且顺序固定（全等断言，不放宽为「至少」）、默认落在「此刻」；
- 语义分组的 `data-group` / `data-group-start`；
- 判词五档（含 tick 0、投影落后、读取失败）；失败卡在一屏里只出现一次；
- 「最近发生的」按 `sequence` 取前 3 条，且用超过 2^53 的 u64 验证 **BigInt 比较**（`number` 会排错）；
- 事件流空态：首屏与事件分区 `data-reason` 相同，且不声称总数；
- 分区地图七个按钮都可切分区；「查看全部事件」走同一条路；从首屏跳分区时焦点交接到目标页签（不掉回 body）；
- 家族 radiogroup 的 `aria-checked` / roving `tabindex` / 两族都常驻挂载；
- 家族键盘：←→↑↓ 环绕、Home/End、焦点跟随；切族不改变另一族的层选择；
- `layers.ts` 的层标签与两个面板真实渲染的标签逐条一致（防漂移）。

未验证的部分（明确记录）：没有在真实 Tauri 窗口里做端到端的视觉与交互走查，
本文档中的界面描述来自 jsdom 测试与源码阅读，不是桌面运行截图。
