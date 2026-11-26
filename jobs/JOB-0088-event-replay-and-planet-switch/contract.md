# JOB-0088：把事件地点用起来，并让星图回到导航

- 状态：已完成（收口记录见同目录 verification.md）
- 能力判定：不推进能力账本。四件都是把 JOB-0087 已经落地的 `place` 读出来用、把已经存在的世界切换搬到地图上、把 JOB-0087 摘下去的入口原样挂回来，没有新的领域事实、没有新 IPC、没有契约改动
- 起始 HEAD：e0cdf1a
- 回滚点：e0cdf1a

## 本 job 解决的 4 件事

| # | 问题 | 处理 |
| --- | --- | --- |
| 1 | 事件流只有「已加载的最近 N 条」，没有时间维度：想知道某一段时间发生了什么，只能自己翻 | 地图分区新增时间窗：`mapReplay.ts` 纯函数（全 BigInt，不经 `number`）算出 tick 范围、按 32 个桶画直方图、两根滑块定起止、可播放；`eventsInWindow` 只筛已加载的行。界面双读数「命中 X / 已加载 Y」，不声称能看到没加载的历史 |
| 2 | JOB-0087 让事件带了 place，但读侧只能用来看，不能用它筛 | 区域详情加「只看这一区的事件」（区域自己 + 区内所有地点）、地点内部加「在这里的事件」；筛选作为 `EventPlaceFilter` 传到事件分区，筛选条写明作用范围并提供清除 |
| 3 | 换世界要回顶栏下拉，而地图正是最需要「换一颗星球看」的地方 | 地图分区 head 增加「星球」行：列出 `worlds`，当前颗 aria-pressed 且不可再点，点别的走既有 `onSelectWorld`（`WorldFrame` 按 `key` 重建，全部读数换世界） |
| 4 | 星图被 JOB-0087 摘出导航后没有入口，哪怕在地图里选星球正是它的位置 | 撤掉 `parked: true`，星图回到主导航（五项）；`NAV_PAGES` 机制保留，将来再有搁置项仍只改一行 |

## 不可违反的不变量

1. **只筛已加载的行**。`event_feed` 只支持 `cursor` + `limit`（`docs/07` §4），没有 tick 范围与地点过滤；`world_state_view(geography)` 与 `being_list` 读的都是**当前**状态，没有历史快照。所以界面必须写「命中 X / 已加载 Y」，不许出现「回到 tick N 的世界」这种说法。
2. 时间窗与地点筛选都是**前端标记**，不进契约、不改 Rust、不加 IPC。窗口变化不重新发请求。
3. tick 只走十进制字符串 + BigInt：`parseTick` 用 `/^\d+$/`，脏行丢弃；不许 `Number()` 转换（tick 是 u64，2^53 之后会丢精度）。
4. `bucketCounts` 与 `bucketBounds` 必须共用同一套整数除法：否则拖到的柱子与柱子里的计数差一格。
5. 窗口落在已加载范围之外、或 null、或范围为空时，**不 reset state 而是视为「全部时间」**——reset 会与渲染赛跑，用户拖到一半换世界就会闪。
6. `eventsInWindow` 与 `filterEventsByPlace` 在筛选为 null 时必须返回**同一个引用**，避免每帧新数组把下游 `useMemo` 全部打穿。
7. `place_id` 为 null 的事件在任何地点筛选下都不出现（「与地点无关」不是任何区域的事）。
8. 减少动效偏好（`prefers-reduced-motion: reduce`）下不自动播放，并写明原因。
9. 颜色只许用语义令牌，`map.css` / `world.css` 零十六进制；星图重新回到导航后仍只按种子看星系，选星球在地图上做。
10. 不许改弱任何断言：`App.test.tsx` 与 `shell.a11y.test.tsx` 里「星图被搁置」的断言要**反转**成「星图已回来」，不是删掉。
11. 注释与文档中文；提交说明中文。

## 不属于本 job

- 事件分页的范围查询或地点过滤下沉到 `app-api`（要动契约与 IPC，另起 job）。
- 地形/人口的历史回放（需要世界历史快照，模型里没有）。
- 星图页本身的重做或删除（`StarMap` 保持「按种子看星系」，与地图选星球并存）。
- 时间窗与「此刻」分区的联动（「此刻」永远是当前状态）。
- 真实 Tauri 宿主里对着活世界跑一遍（见 verification §7）。

## 验收命令

    cd apps/studio && npx tsc --noEmit -p tsconfig.json
    cd apps/studio && npx vitest run --reporter=dot
    cd . && python tools/dev/ui-class-check.py
    cd . && just verify
    cd . && just test-replay

## 写作用域

apps/studio/src/map/{mapReplay.ts,mapReplay.test.ts,MapTimeline.tsx,MapTimeline.test.tsx,MapSection.tsx,MapSection.test.tsx,map.css}、apps/studio/src/pages/world/{eventPlace.ts,eventPlace.test.ts,EventFeedPanel.tsx,EventFeedPanel.test.tsx}、apps/studio/src/pages/{WorldPage.tsx,world.css}、apps/studio/src/{App.tsx,App.test.tsx,shell.a11y.test.tsx}、jobs/JOB-0088-*/、docs/03、docs/07、README.md。

## 完成定义

上述验收命令全绿；时间窗、地点筛选、星球行与星图入口在明暗两套皮肤下都有截图或量测为证；两份文档与 README 记录；提交后按惯例单独提交一次绑定。
