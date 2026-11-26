# JOB-0085：给世界页装一张能缩放的交互地图，并把审批提交收到一处

- 状态：已完成（收口记录见同目录 verification.md）
- 能力判定：不推进能力账本。地图是既有投影（`world_state_view` 的 geography 层 + `being_list` + `event_feed`）的新视图，不新增 IPC 命令、不新增字段、不改 SchemaVersion；审批提交入口收敛是信息架构决定
- 起始 HEAD：dd6996e
- 回滚点：dd6996e

## 本 job 解决的 5 件事

| # | 问题 | 处理 |
| --- | --- | --- |
| 1 | 世界页只有「此刻 / 生灵 / 事件 / 分层 / 输出 / 运维」六个分区，看不到「这个世界长什么样、哪一块住着谁」——地理层数据早在 `world_state_view` 里，界面上没有形状 | 新建世界页第 2 个分区「地图」（`WorldSectionId` 加 `'map'`，`group: 'world'`，`reads: ['world_state_view','being_list','event_feed']`） |
| 2 | 星图那套「窗口」手感（缩放、平移、点选）只长在宇宙页；世界内部的地图若只能缩到一屏看全貌，几十个 region 读不出疏密 | `WorldMap` 纯 SVG 画布：滚轮/按钮/按键缩放（0.5×–8×，锚点不漂）、拖动与方向键平移、点格选中、悬停读地址；`mapView.ts` 把三层坐标（栅格/内容/屏幕）与变换抽成纯函数 |
| 3 | `EventRow` 只有 `sequence / tick / kind / subject_id / summary`，**没有地点字段**，事件日志也不记「当时在哪」——直接画「本区事件」就是编 | 按 subject 的**当前**所在地推算归属（location ⇒ 它所在区；活着的 being ⇒ 它此刻所在 location 的区；其余计入「未定位」），界面上把这条推算与「只含已加载这一页」写明 |
| 4 | 同一张 `ApprovalsSubmitForm` 在 `AgentDock` 与审批队列页各挂一份，两份草稿互不可见；提交失败时错误出现在窄栏、用户却在看主区 | 表单只留审批队列页；窄栏里改成「去审批队列提交」跳转按钮（`data-testid="agent-dock-open-submit"`），没有跳转目标时明说而不是画一颗按不动的按钮 |
| 5 | `AgentDock.tsx` 里 `export interface DockSnapshot` 被声明了两遍（成员完全相同）。TS 的声明合并把同类型成员当合法，所以 `tsc` 一直是绿的 | 删掉重复的那份，只留一处并保留「`null` 是读不出来、不是 0」的注释 |

## 不可违反的不变量

1. 地图不新增 IPC 命令、不新增契约字段、不改 `SchemaVersion`；它只消费 `world_state_view(layer='geography')`、`being_list`、`event_feed`。
2. `being_list` 与 `event_feed` 由世界页容器持有并传入（`beings` / `events`），地图自己只发 **一条** 查询；`active === false` 时不发请求（页签常挂载，地图不该在后台空跑 IPC）。
3. 地址写「坐标 x, y」，**不许写经纬度**——模型里没有那两样东西。光标在留白或地图外时写「地图外」，不许吸到最近的一格。
4. 事件归属必须把推算方式与「本页」两个字写在界面上；归属不出来的事件计入「未定位」并给出计数，不许悄悄丢掉。
5. 颜色只承载一件事：活人相对密度四档。气候是 `u8` 编号、没有名字表，不参与着色；颜色一律走令牌，`map.css` 里不许出现十六进制。
6. 三态分开：没有世界不发请求；请求失败给错误态与重试；成功但 regions 为空是空态（「这个世界还没有区域」），不是故障。
7. 提交表单只许有一处。窄栏可以读、可以裁决（每次点击立刻写库、没有草稿），但不许挂表单。
8. 不许改弱任何断言。`worldIa.test.tsx` 的页签全等清单、`data-group-start`、方向键目标都随新分区更新（新增分区就是信息架构变了），不是放宽。
9. 不碰 Rust、不碰投影协议、不碰 Tauri 宿主、不新增 npm 依赖（SVG 手写，不引图形库）。
10. 注释与文档中文。

## 不属于本 job

- 气候编号 → 名字的对照表（真实缺口：`climate_code` 是 `u8`，没有名字表，所以图例只能写「气候是编号、不参与着色」）。
- 让事件**真的**带地点：那要在 `crates/world-sim` 的事件载荷里加字段并升 `SchemaVersion`，属世界状态改动，不在本批。
- 小世界（如 4×3）时 SVG 居中留白偏大（观感，非缺陷）。
- 星图页暗色外观的复核（JOB-0084 遗留）。
- 审批队列页与窄栏重复展示同一队列摘要（另一条，未做）。
- 任何 Rust 侧、投影协议侧的事。

## 验收命令

```
cd apps/studio && npx tsc --noEmit -p tsconfig.json
cd apps/studio && npx vitest run --reporter=dot
cd . && python tools/dev/ui-class-check.py
```

## 写作用域

`apps/studio/src/map/**`（新建）、`apps/studio/src/pages/WorldPage.tsx`、`apps/studio/src/pages/world/{sections.ts,worldIa.test.tsx}`、`apps/studio/src/agent/{AgentDock.tsx,AgentDock.test.tsx,AgentDockRail.test.tsx}`、`jobs/JOB-0085-*/`、`docs/03`、`docs/07`、`README.md`。

## 完成定义

三条验收命令全绿；亮暗两套皮肤 + 放大态各有截图为证；两份文档与 README 记录；提交后按惯例单独提交一次绑定。
