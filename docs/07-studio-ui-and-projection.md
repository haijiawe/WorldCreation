# Studio UI、投影与前后端契约

> 实现任务：本文保留为设计依据；可执行任务、依赖和验收见 [`23-implementation-task-backlog.md`](23-implementation-task-backlog.md)。两者冲突时先改本文，再改任务卡。

> 状态：外壳、五态骨架与世界页均已交付（真实 Tauri 窗口、`get_app_info` IPC 往返、干净退出均有取证）；当前宿主注册 **46 条** Tauri 命令。UI 的所有世界数据来自 Rust projection，不读取世界内部状态。当前前后端落地映射见 [`docs/20`](20-current-implementation-map.md)。

## 1. UI 技术基线

| 关注点 | 选择 | 约束 |
|---|---|---|
| 框架 | React + TypeScript strict + Vite | 不在 renderer 跑模拟 |
| 路由 | React Router | 路由即 capability 入口 |
| 远端/投影状态 | TanStack Query | 缓存键带 world_id/revision；事件驱动失效 |
| 临时 UI 状态 | Zustand | 只放面板开关、选中项、草稿等；禁止 persist 世界 |
| 组件基础 | Radix primitives + Tailwind | 无障碍和主题 token 统一 |
| 图标 | Lucide | 不手绘不一致图标集 |
| 虚拟列表 | TanStack Virtual 或经验证的等价方案 | 千/万级列表不得一次渲染 |
| 单元/组件测试 | Vitest + Testing Library | 测行为，不测内部 state 名 |
| E2E | Playwright，驱动真实 Tauri 构建或受控 IPC stub | 至少关键链路走真实 Rust |
| 契约 | `tauri-specta`/生成器产出的类型 | 生成源唯一；UI 不手写重复 DTO |
| 星图/重图形 | Canvas 2D 或 WebGL，按基准选择 | 不默认引入 3D 引擎；先证明需要 |

**上表分两栏读**：已接入的是 React + TypeScript strict + Vite、Vitest + Testing Library，以及 `contracts-gen` 从 Rust DTO 生成的 TypeScript 契约；其余（React Router、TanStack Query、Zustand、Radix + Tailwind、Lucide、TanStack Virtual、Playwright、`tauri-specta`）都还是**候选，尚未接入**。写实现时按实际依赖判断，不要把候选当既定事实。

`tauri-specta` v2 当前官方仓库明确面向 Tauri 2 并支持 command/event 类型生成；项目仍处于 v2 预发布线时，JOB-0001 必须做一次可逆 spike。若工具链不满足稳定构建，回退为 Rust DTO schema + `ts-rs`/等价生成器加薄 typed invoke 包装，领域契约不变。

## 2. 信息架构

```text
AppShell
├─ Overview               世界总览、运行状态、指标、近期事件
├─ World                  世界规则、世界设定、区域/地点、生态与宇宙入口
│  ├─ Rules
│  ├─ VirtualWorld / Planets
│  └─ Events / Timeline
├─ Universe               星图、LOD、焦点星、非焦点摘要
├─ Beings                 Being 列表/详情/编辑/脑与关系/卡片
├─ Story                  剧情、命运弧、天道、编年史
├─ Agent                  Runtime 会话、run、工具、审批、trace
├─ Import                 文本/小说/资料/卡片/资产导入
├─ Training               模型、训练 run、评估报告
└─ Settings               模型、数据目录、插件、安全、诊断
```

Chat/Copilot 是全局侧栏，不复制每个页面的模型客户端；任何页面发起 AI 任务都创建 `operation_id` 并订阅统一状态。

UI 路由只负责组合和导航；能力权限、参数 schema 和业务校验在 app-api。

## 3. 页面契约

每个页面必须具备：

- `loading/empty/ready/error/backpressure` 五种可见状态。
- 查询键包含 `world_id` 和所需 revision；世界切换时不串数据。
- 只读投影的刷新方式：手动、事件失效、轮询三者只能按场景选，不默认全局高频轮询。
- 失败显示稳定错误 code 和可执行恢复动作；不吞错、不用空数组冒充成功。
- 大列表采用虚拟化/分页；单次 IPC 不传完整世界。
- 键盘可达与基础 UI 可访问性；关键操作有确认/撤销。
- E2E 至少覆盖真实入口、错误状态、世界切换。

### 3.1 Overview

- 展示 session 状态、tick、revision、速度、backpressure、tick 耗时、AI 队列。
- “开始/暂停/调速/保存”是 command，不是本地改标志。
- 数据过期时标 stale，不显示伪实时。

### 3.2 World / Universe

- 世界编辑器按 schema 分组，修改是草稿；提交时生成 versioned command。
- 星图只拉 LOD；聚焦后才拉星球详情。切换星球不能在 tick 中做。
- **星图已回到主导航（JOB-0088），但「选星球」在地图上做**：JOB-0087 曾把星图标成 `parked`
  摘下导航，理由是选星球应该在世界/地图上下文里完成而不是先切一张图。JOB-0088 把那条路补上
  （地图 head 的「星球」行），同时把星图挂回导航——它现在仍是「按种子看星系」，与地图的星球行
  并存。`parked` 机制与 `NAV_PAGES` 保留，当前没有任何条目带它；将来再有搁置项仍然是只改一行，
  不要删页面代码——删掉就再也回不来，而搁置是可逆的。
- 任何“重新生成世界”必须显式确认，不覆盖既有快照。
- 世界页的一级分区是「此刻 / 地图 / 生灵 / 事件 / 分层 / 输出 / 运维」七项，语义分四组
  （`now` / `world` / `structure` / `artifacts`）。新增分区等于改信息架构：页签全等清单、
  `data-group-start`、方向键落点三处断言必须同批更新，不许用「包含」式弱断言绕过。
- 「此刻的天空」条（R37）常驻在世界条**内部**（事实行之后，世界条最后一行），**不进一级分区**，
  也不能挂在世界条之后——世界条是 sticky 且含推进单元，挂在后面会被整条永久盖住（实测落在文档
  1189px 处）。它读 `sky_view`（公历日期时刻、
  星期、节气、月相，外加每座参照城市的日出/正午/日落/昼长），与世界条的「日历」并列——后者是
  世界历（第 N 年第 D 天），前者是同一 tick 的现实公历投影。`tick` 取自同一份 `world_overview`
  行，tick 变了才重取；没有概览时显示加载态，不把「还没读到」当成「空天空」。城市行缺参照坐标时
  显示 `unknown` 与原因，极昼/极夜照实标，绝不画一个假日出。
- 地图分区只发一条查询（`world_state_view(layer='geography')`），`being_list` 与 `event_feed`
  由世界页容器持有并传入——同一份数据不该有两个订阅者，也不该在分区后台空跑 IPC。
- 地图是三级，不是一个平面：世界 → 区域 → 地点。世界级是栅格图（region 自带 `(x, y)`），
  区域级是圆圈图（location 在模型里没有坐标，只能按名字排一圈，界面必须写明「远近不代表距离」），
  地点级是六块明细（居民 / 市场 / 作坊 / 路线 / 建筑 / 事件）。
- 每一级只读那一级真正需要的补充数据：世界级读 `exploration`（叠线要知道两端在哪个区），
  `economy` / `industry` / `culture` 只在地点级才发请求。层级是 UI 状态，区域或地点在刷新后
  消失时回退到还有证据的那一级，不 reset 成一张静默的世界图。
- 世界级有两种叠线，别混在一起：**路线**（`exploration.routes` 折成区对）是「有路可走」，
  实线、带路线条数；**流动**（`geography.flows`）是「刚才真的有人走」，带箭头的虚线、与路线
  横向错开 7 个单位以免重合，人数 > 1 才画角标。流动来自后端 30 tick 窗口（`FLOW_WINDOW_TICKS`），
  由 `society.beings_moved` 聚合事件与 `nature.population.migration` 折成 region 对，最多 12 条
  （`MAX_FLOWS`）——它回答「此刻谁在动」，不回答「历史上走过多少」，所以不给累计值（JOB-0092）。

### 3.3 Beings / Story

- Being 详情通过 `being_id + revision` 查询，关系、脑、记忆按 tab 懒加载。
- 故事/事件时间线是 projection；允许重建和删除缓存。
- AI 文本与权威状态分开显示，待裁决 proposal 不能伪装成已发生事实。

### 3.4 Agent

- 运行面板显示 run/session、计划、工具调用、审批、预算和 trace。
- 高风险工具调用必须显示目标、参数摘要、影响范围和批准按钮。
- 取消只停止后续步骤；已发生的世界 command 不能“取消消失”，需要补偿/审计。

### 3.5 Import / Training

- 导入先预检、再执行、最后报告部分失败；不静默覆盖现有实体。
- 训练进程、模型制品、评估结果分离展示；训练完成不等于自动启用。
- 外部文件路径由系统文件选择器授权，UI 不能拼任意路径。

## 4. 投影协议

### 4.1 查询

```text
query(world_id, view, cursor?, limit?) -> ProjectionPage {
  world_id, view, revision, reset, rows, next_cursor, projection_hash
}
```

- `revision` 与行内所有 u64（`tick`、`revision`、`sequence`）在 wire 上都是**十进制字符串**：`number` 超过 2^53 会静默丢精度，而这是能玩十万 tick 的模拟器。
- `rows` 是唯一的行载体（不用 `items|detail` 二选一）：一个 view 要么是列表要么是单行，单行的 `rows` 长度为 1，客户端不必为两种形状写两条路径。
- **成功返回的页 `reset` 恒为 `false`**（首页与带游标页都一样）；`next_cursor` 与 `projection_hash` 两个键**恒存在**，值可以是 `null`。客户端不得据 `reset` 清屏。
- 游标有效期：`BACKPRESSURE` 不使游标失效（瞬时状态，原位重试合法）；只有 `STALE_REVISION` 使游标失效，且它是一次**错误返回**而非一页数据：`ApiError { code: "STALE_REVISION", details: { cursor_revision, current_revision, page } }`，`page` 是整页新鲜的首行页（其中 `reset: true`）。UI 按码分支即可拿到新行，不必再发一次请求。
- `projection_hash` 在本批恒为 `null`（保留字段）：UI 不得对未实现的完整性校验形成依赖。
- 这两个 DTO 是 `just generate` 的产物（`packages/contracts/src/generated/bindings.ts` 里的 `ProjectionPage` / `ProjectionRequest` / `ProjectionRow` / `ProjectionView` 等）——**UI 禁止手写副本**，施工期的手写占位已经漂移过一次。
- 细节契约见 `jobs/JOB-0004-simulation-slice/contract.md` §5.3 与 §5.3.1。

- `view` 是封闭枚举，JOB-0004 冻结的是三个：`world_overview`（单行，`rows` 恒为 1 行，钳到 1 行、不接受游标）、`being_list`（按 `being_id` 升序，页 100 上限 500）、`event_feed`（按 `(tick desc, sequence desc)`，页 100 上限 500）。后续批次（0006 星图、0007 经济、0011 Agent）按同一信封追加 view，**不得改动已有 view 的字段语义**。
- 每个 view 定义字段、最大页大小、排序、支持的筛选和 revision 语义；`limit` 超出上限报 `INVALID_ARGUMENT` 而不是静默截断。
- R21 起 `being_list` 的每个 `BeingRow` 在末尾追加 `birth: BirthRow | null`（additive，已有字段语义不变；见 `jobs/r21-birth-projection/contract.md`）。`BirthRow` 只读展开出生日/时/分、性别、父母、祖德、四柱与五行计数，并派生 `age_days`/`age_years`；没有出生台账的 `census`/诊断状态必须是 `null`，界面显示“未登记”，不得用默认八字冒充。`birth_day` 是 JSON number（世界日远小于 2^53），不是 u64 字符串。
- R22 起 `BirthRow` 末尾再追加 `household_id` / `household_size`（都是 JSON number）：前者是出生户号，`0` 表示未立户；后者是投影时统计的同户存活人数，不是历史峰值。Studio 出生列显示“户 7（2 人）”，户号 0 显示“未立户”，`title` 标明“出生户，不是当前住址”。这是出生事实标签，不是 `Household` 实体、户主或住址；没有台账仍为 `null`。
- R24 起 `BirthRow` 末尾追加 `household: HouseholdSummary | null`（additive，已有字段语义不变）：摘要由同一批 `BirthRecord` 派生，`member_count` 含已死成员、`alive_count` 只算存活；`head_*` 是“同户存活成员中出生日最早者”的推定户主，`current_location_*` 是存活成员当前最常见地点，不是住址。`alive_count=0` 时两者全 `null`。Studio 出生列在摘要存在时显示“户 N（A 存活 / M 出生）”并另起一行“推定户主 X · 当前多住 Y”；词面必须保留“推定/当前多住”，不得称为真实户主或住址。仍有户号 0/无台账的 `null` 分支。真实 28 人世界 28 行全部有摘要、14 户各 2 人、每户一名推定户主；`being_list` 响应 19,826 字节，同 seed 一年 `state_hash=8e8aa361…` 与 R23 一致。
- `event_feed` 的下界是**世界的第一条事件**，不只是活日志的第一条：保留策略会把老事件裁进归档（`narrative-archive.bin`，见 `docs/09` OPEN-25），投影在活日志翻完后继续向归档要页（JOB-0090）。归档行由归档记录里存的 actor / subject / place 渲染，`place_name` 仍是「现在的名字」而不是事发时的名字。请求形状不变——游标 `Continuation::Event{tick, sequence}` 本来就够表达「从哪一条往下翻」。
- 不把 SQL 或任意字段选择器暴露给 UI。

### 4.2 增量

```text
ProjectionEvent {
  world_id, revision, view, kind: reset|upsert|remove|invalidate,
  ids, payload_version
}
```

- 同一个 world/revision 的增量可重复消费，UI 用 revision 去重。
- 只发变化 ID 或小 DTO；大页面收到 invalidate 后按需重查。
- 事件不保证长期重放；断线/落后超过阈值时发 reset 或重查。

### 4.3 缓存

- 按 `world_id` 隔离，不能把两个世界列表混进同一 cache。
- 失效由统一 projection event bridge 完成，组件不得各自监听 Tauri 全局事件。
- 缓存可随时丢弃；UI 不得把缓存当作可提交状态。
- 临时草稿如果重要，保存为显式 draft command/本地版本化草稿，不藏在 Zustand persist。

### 4.4 传输编码与尺寸上限

投影按载荷规模分三档，不搞“统一 JSON”（权威规则见 `10-performance-budgets-and-transport.md` §3）：

| 档 | 典型 view | 编码 | 单次上限 |
|---|---|---|---|
| 小 DTO | `being_detail`、`world_summary`、`agent_run` | JSON | 256 KB |
| 批量表格 | `being_list` 分页、`market_board`、`timeline_page` | 列式二进制（postcard/MessagePack + 定长数组） | 8 MB，单页 ≤2,000 行 |
| 几何 / LOD | `planet_lod`、银河视图、地图 | 结构化二进制 + `Float32Array`/`Uint32Array` 直传（`tauri::ipc::Response`） | 32 MB |

- 10 万星球按 JSON 估算 15–25 MB、parse 200–400 ms，会击穿 U1；因此几何与批量表格不得走 JSON。
- **现状**：上表的三档是规范要求，**尚未全部实现**。今天所有投影都走 JSON，单次上限 256 KB、分页 ≤500 行；8 MB / 32 MB 两档的列式二进制路径还没有代码。改这一档属于不可逆边界，必须先有 ADR 与 `just check-generated` 的配套生成物。
- 二进制载荷由生成的分片解码器解析，UI 不手写字节偏移；字段增删必须过 `just check-generated`。
- `ProjectionEvent` 保持 JSON；大数组只发 `invalidate`，由 `query` 按需拉取。
- 载荷字节按 view 分桶计入 `metrics.ipc_payload_bytes`；超限记 `PROJECTION_PAYLOAD_TOO_LARGE` 并降级为分页。

## 5. 视觉与交互基线

- 默认中文界面，字符串集中管理；en-US 作为后续语言，不在组件内散落硬编码。
- 主题使用语义 token（背景、面板、文字、危险、成功、警告、模拟速度），不在每个组件硬编码颜色。
- 主题是**三档意图**（自动 / 亮 / 暗），落地只有一个属性：`<html data-theme="light|dark">`；
  `system` 不写进 DOM，由 `prefers-color-scheme` 解析一次、系统变化时重新解析。选择存
  `localStorage['worldcreation.studio.theme']`，**存的是意图不是解析结果**——存结果会让用户
  换系统主题后应用不再跟随。`main.tsx` 在 `createRoot` 之前调 `initTheme()`，否则暗色用户
  先闪一帧白底。
- 颜色的唯一来源是 `apps/studio/src/theme/tokens.css`：`:root` 是亮色（暖纸），
  `:root[data-theme='dark']` 把整份色板覆盖成暗色（暖黑）；其余令牌（字体、间距、圆角、密度）
  两套皮肤共用。组件 CSS 里不得出现十六进制，唯一例外是数据可视化色（星等、行星分类、
  覆盖度四步色），它们也必须在 `tokens.css` 里命名后引用。
- 文字对比度按「它实际出现的那层底」算：面板、第二层、下沉底、页面底四层都要 ≥ 4.5:1；
  实心块上的字同样 ≥ 4.5:1（亮色实心橙上压深墨而不是白字——白字只有 2.97:1）。
- 星图画布（`--color-canvas`）在两套皮肤下都保持深底：把星图翻成白底会丢掉星等的视觉编码。
  这是刻意的例外，不是漏了主题。
- 中国股票/经济涨跌颜色若涉及金融展示，默认红涨绿跌；在组件层显式定义，不全局假定。
- 数字带单位与格式器；时间同时显示 tick 与本地历法，调试模式显示原始 tick。
- 长操作有进度、取消、失败原因；不伪造进度百分比。
- 错误和空状态不显示“未知错误”作为唯一内容。
- **禁用态必须与非禁用态可辨**：`.button:disabled` 降到 0.5 透明度、`cursor: not-allowed`，悬停不再变强调色（`.button:hover:not(:disabled)`）。给禁用按钮留悬停反馈等于告诉用户「点得动」——JOB-0089 之前全站 `.button` 一条禁用样式都没有。
- **直方图要读得出刻度**：0 条的桶不画柱子（`--empty` 把 `min-height` 归零、底色透明），满高柱之间留 2px 缝——均匀分布时一排满高柱靠缝分隔，1px 会糊成一整条色块。读数紧跟「时间窗」标签、用行内流而不是 `flex` + `gap`（后者把一句话拆成七八截）。
- **字号阶只有一套**，在 `tokens.css` 里：`--text-2xs` 12px 到 `--text-xl` 28px，正文基准
  `--text-base` 15px（中文在这个字号下笔画才不糊）。新增档位是**加档**不是抬比例——`--text-2xl`
  22px 落在 `--text-lg` 与 `--text-xl` 之间，给读数卡主读数与次级标题用；28px 已被页面 h1 与
  世界页判词占住。组件样式里不写 px 字号。
- **页头是三段式**：小标 + h1 + 一句副标题。小标用 `.studio__kicker`（`--text-2xs` / 600 /
  `0.12em` / `--color-muted`），元素是 `<p>` 而不是 heading——它不进文档大纲，屏幕阅读器
  不该把「观测」「治理」读成章节。橙色只留给判词与强调链接，小标一律静音。中文不用 700 以上字重
  （笔画会糊），也不做 `text-transform: uppercase`（对中文无效，只是给英文留的坑）。
- **动效只有两个时长与一条曲线**：`--duration-fast` 120ms、`--duration-base` 180ms、
  `--ease-out: cubic-bezier(0.2, 0.7, 0.3, 1)`。组件里不写 `ease` / `ease-in-out` 字面量。
  `prefers-reduced-motion: reduce` 由 `styles.css` 末尾一段 `!important` 把全站过渡与动画置
  `none`（不是缩到 1ms——那仍然在闪），新增过渡自动被它覆盖，不需要另写分支。
- **读数卡（`.world-metric`）**：底色是 `--color-inset`，组件里不再手搓 `color-mix` 凑第五种
  底；每张卡首行是主读数（`--text-md` / 600 / `--leading-tight`），其余行 15px / 400——一屏五张
  卡，眼睛要有一个落点。
- **标题归页面，面板不自带标题**：页面把名字写成 `h1` 之后，同名的面板 `h2` 必须让位，否则一屏
  两个同名标题、文档大纲里两节同名。做法是容器组件给一个 `titled` 开关（默认`true`，页面挂载时
  传 `false`），而不是直接删掉面板标题——面板单独使用（测试、别处嵌入）时仍要自洽。
  `ApprovalsPage` 是第一个这样用的页面。
- **主读数一屏只有一个**：顶栏的 `tick` 用 `.ds-stat--hero`（值 `--text-2xl` 22px / 600），其余
  读数（世界名、待审批计数）保持 `--text-md`。仪表盘与「一堆等重小卡片」的区别就在于有没有一个
  数字比别的重；给了两个就等于没给。
- **间距走阶**：`world.css` 的 `margin` / `padding` / `gap` 一律用 `--space-1..8`（4/8/12/16/20/
  24/28/32px），不写 10px、14px、18px 这类半档值——它们对不上任何台阶，只会让相邻卡片有 2px 的
  不齐。发丝级（1/2/3/6px）是视觉修正，仍然写 px，见 `tokens.css` 间距段的注释。栅格轨道的
  `minmax()` 用 rem 写（`14rem` 而不是 `220px`），字号被用户放大时轨道跟着长。
- **一级阴影是「离开纸面」不是「描一圈边」**：`--elev-1` 用低透明度 + 大模糊 + 负扩散
  （`0 2px 10px -6px`），落影从边框外 6px 才收尾；写成 `0 1px 2px` 会在暖纸底上描出一圈灰边，
  读起来像脏边而不是高度。
- **一屏先分块，再排版**：审批面板从「规则段 → 每页条数 → 重新读取 → 总量 → 裁决参数 → 队列 → 审计 → 表单」的连排，改成四块：读取与分页 / 筛选 / 裁决 / 提交一条审批请求。分界只用「静音小标题 + 一条上边框」（`.apx__block` / `.apx__block-title`），不加卡片底、不加阴影——块是扫读单位，不是第二个容器。
- **状态贴在它的控件旁边，不夹在块与块之间**：loading 与读失败的错误卡留在「读取与分页」块里、紧贴「重新读取队列」；同一屏不画两颗一模一样的按钮——读失败时错误卡自带重试，工具栏那颗就不再渲染。
- **没有行可裁决时不画参数表**：整个「裁决」块只在 `view.status === 'ready'` 时渲染。读失败时读者看到的应该是「没读到」，不是一张可以填的 tick 与驳回理由。
- **间距走阶是全站约定，不止 `world.css`**：`universe` / `layers` / `narrative` / `ai` 四份样式表也收到 `--space-1..8` 上；台阶上没有 14px，所以 14px 落到 `--space-3`（12px），这是刻意的，不是漏改。6px 这类发丝值保留 px。
- **地图是窗口，不是一张图**：`WorldMap` 的 `zoom`/`pan` 是 UI 状态，地图内容是内容坐标，
  两者之间的换算全部在 `mapView.ts` 的纯函数里（`screen = user * zoom + pan`，只有这一条式子，
  别处不许出现第二个版本）。缩放范围 0.5×–8×、一格 132 用户单位、四周留 28 单位给最外圈标签。
  以锚点缩放时锚点屏幕位置必须不动（`pan' = a - (a - pan) * (z'/z)`）——漏掉这一项，滚轮缩放会跑偏。
- **地址是栅格坐标，不是经纬度**：region 的 `(x, y)` 就是模型里的地址，原点左上，界面写「坐标 3, 7」。
  悬停光标在留白或地图外时写「地图外」，不吸到最近的一格——把空白算成最近的一格，读数就会指着
  远处报名字。键盘是同一套视图状态：方向键平移、`+`/`-` 缩放、`0` 复位、`Esc` 取消选中，
  每个 region 本身也是可聚焦按钮（Enter/空格选中）。
- **地图颜色只承载一件事：活人相对密度四档**（相对全场最大值，图例写明）。气候是 `u8` 编号、
  没有名字表，所以不参与着色——否则颜色会暗示一套并不存在的分类。地点用圆点：实心＝无市场、
  带环＝有市场（挂牌时间写在详情里）。地图不给颜色加第二层含义，也不引图形库。
- **归属要有出处**：`EventRow` 自 JOB-0087 起带 `place_id` / `place_name`，是内核在事件**写入那一刻**
  从世界状态里读出来、随事件永久保存的，不是读侧按 subject 当前位置倒推的。归区规则：place 是
  location ⇒ 它所在的区；place 本身是 region ⇒ 那个区；`null` ⇒ 事件与地点无关（派系政令、整场
  战争），**不算归属失败**；不在这页地理里 ⇒ 归不了区。界面上必须把后两种「不在图上」分开写
  （「另有 N 条与地点无关」/「另有 N 条记录的地点不在这页地理里」），并继续写明「只含已加载的
  这一页」——事件页一直在分页，图上不可能有全部历史。
- **地点是记录，不是推断，所以界面可以直说**：事件列表与「此刻」的每一行都显示地点名，没地点就
  写「与地点无关」，不写「未知」——「未知」暗示我们该知道而没查，实际是这条事实本来就不落在某个
  位置上。人走了以后旧事件仍指向旧地点，这正是把 place 写进信封的理由。
- **空、读不出来、没有世界是三件事**：没有世界不发请求；请求失败给错误态与重试；成功但 regions
  为空是「这个世界还没有区域」，不是故障。
- **路线叠线画在区域之后**：区域格子是不透明底，线画在它下面等于整条被盖住——首版就是这样
  截出一张「图例上有、画面上没有」的图。整组 `pointer-events: none`，点击照样落到下面的格子；
  两端有一端不在本页就不画线，只在区级节点上给计数徽章。
- **暗色的密度要另写一组比例**：亮色 6/11/17/24% 的混色在暖黑底上第一档与面板同色，暗色改成
  9/15/23/32%。色相与顺序不变——同一支强调色、同一套读数，只补偿暗色下的明度感知差。
- **建筑只说「几级、哪一相」**：`Building` 没有种类、没有名字、没有住户，界面就写
  「2 级 · 已建成 · 定址于第 83 天」，并在块下面明说「房子里面的」在这个模型里读不到。
- **时间窗只筛已加载的行，界面必须自己说出来**：`event_feed` 只有 `cursor` + `limit`，没有 tick
  范围、也没有地点过滤（`docs/07` §4）。所以地图的时间窗是纯前端筛选，读数永远写成
  「命中 X / 已加载 Y 条」，不写成「这一段共 N 条」——后者会让人以为看完了全部历史。
  tick 一律十进制度字符串 + `BigInt`，不经 `number`（u64 过了 2^53 就开始丢精度）。
- **窗口越界不 reset，而是按「全部时间」处理**：窗口落在已加载范围之外、或换世界之后旧窗口失效时，
  在渲染里算一个 `effectiveWindow` 就够；不要用 effect 去 setState 清窗口，那会与渲染赛跑，用户
  拖到一半换世界会闪一帧旧值。直方图的分桶与区间上界共用同一套整数除法，否则拖到的柱子和柱子里
  的计数会差一格。
- **地点筛选是一个可清除的标记，不是一个不可见的状态**：从区域/地点跳过来时，事件分区顶部出现
  「只看 <地点> · 命中 X / 已加载 Y · 清除筛选」；筛完为空要写「这是筛选结果为空，不是事件流为空」，
  否则读者会以为这个世界没有事件。`place_id` 为 `null` 的事件在任何地点筛选下都不出现——「与地点
  无关」不是任何区域的事。

## 6. UI 性能门禁

- 每个列表 view 支持分页；10k 行使用虚拟化。
- 高频 event 合并到动画帧或固定窗口；不得每 token/每 tick 触发整树重渲染。
- 星图/图表离屏不计算；页面隐藏时停止非必要订阅。
- C1/C2 负载下普通交互 P95 < 100 ms，监控长任务和 IPC payload bytes；单次投影载荷超限时记 `PROJECTION_PAYLOAD_TOO_LARGE` 并降级为分页（见 §4.4）。
- 组件有 memo/selector 不是目标，减少数据量与订阅范围才是。

## 7. E2E 场景

1. 新建世界 → 开始/暂停/调速 → 显示 tick 与状态一致。
2. 修改世界规则 → 保存 → 关闭重开 → 恢复。
3. 生成宇宙 → 缩放到 10k/100k LOD → 聚焦 → 切回 → 非焦点未全量实例化。
4. Being 列表 → 详情 → 脑/关系 → AI 提案待审批 → 拒绝/接受。
5. 模型离线 → 页面显示降级 → 世界继续 → 恢复模型后继续。
6. 保存/载入 → 回放到相同 revision/hash。
7. Agent run → 工具审批 → 取消/失败 → trace 可查。
8. 导入一个坏文件 → 部分失败报告，不覆盖原实体。
9. 世界 A/B 切换 → 页面数据不串、保存归属正确。
