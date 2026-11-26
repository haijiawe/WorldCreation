# JOB-0086：地图套娃下钻（世界 → 区域 → 地点），并补上第六层「文化」

- 状态：已完成（收口记录见同目录 verification.md）
- 能力判定：推进 CAP-060（文化、艺术、娱乐、建筑、节日）的**可见性**一格，不改能力成熟度。文化事实早就在 Narrative 里（系统 24），本轮补的是读模型（CultureView）与界面（分层第六页签 + 地图地点内部），**没有新增 world-sim 行为、没有升 SchemaVersion、没有重生成任何金样**
- 起始 HEAD：0d0afd9
- 回滚点：0d0afd9

## 本 job 解决的 6 件事

| # | 问题 | 处理 |
| --- | --- | --- |
| 1 | JOB-0085 的地图只有一级：点到某个区就到底了，看不见「这个区里有哪些地点」，也看不见「某块地上有什么」 | 世界 → 区域 → 地点三级下钻：区级是圆圈图（地点在模型里没有坐标，只能按名字排一圈并写明这一点），地点级是六块明细 |
| 2 | 世界图上完全看不出哪两个区之间有已探明的路线 | 世界图叠「已探明路线」：按区域对合成一条线，条数写在中点，全部是航行时用虚线；两端有一端不在本页就不画线只给计数 |
| 3 | 建筑读不出来：layer_view 只有五层（政治/军事/探索/舞台/工业），「这栋房子几级、建到哪一相」在界面上没有任何入口 | 新增第六层 LayerKind::Culture（追加在末尾）+ CultureView { coverage, buildings, works, festivals }，契约重新生成；分层页签多一个「文化」 |
| 4 | 地点内部到底能看什么没有说法：居民、市场、作坊、路线、建筑、事件散在三个不同读口里 | LocationInterior 六块，每块写明来源与「读不出来 ≠ 没有」；economy / industry / culture 三层只在地点级才读（懒加载） |
| 5 | 「房子里面的呢」——这个问题必须有诚实的回答 | 建筑只记到「地点 + 等级(1..=5) + 生命周期阶段 + 第几天」，**没有种类、没有名字、没有住户**；Being 只挂 location。界面把这句写在建筑块下面，不许用一栋房子暗示里面有谁 |
| 6 | 层级切换后状态会指向已经消失的东西 | 区域或地点在刷新后消失时不 reset 选中，而是算 effectiveLevel 回退到还有证据的那一级；末级用显式 guard 给 map-level-unknown 兜底，不用 as 断言 |

## 不可违反的不变量

1. 不新增 IPC 命令：文化层走既有的 world_layer_view，LayerKind 只在末尾**追加**（NAMES 是上行词汇，新层不许插队，否则旧调用方的位置含义会变）。
2. 不升 SchemaVersion、不改 WorldState 布局、不动 kernel-vectors / world-golden / 六臂基线——本轮零 world-sim 行为改动。
3. CultureView 的行只说模型里有的事：建筑没有种类/名字/住户；作品不记标题；节日只记「年 + 年内序号（从 0 起）+ 到场人数」，界面照实印原值，不写「第 1 场」。
4. 三级下钻每往下一级只读那一级真正需要的补充数据：世界级只读 exploration（叠线要用），economy / industry / culture 只在地点级才发请求。
5. 事件归属继续按 subject 当前所在地推算，界面必须写出推算方式与「本页」范围；推算不出来的计入「未定位」。
6. 空 / 读不出来 / 没有世界三件事分开：读失败说「读不出来」，成功但为空说「没有」，不许互相冒充。
7. map.css 零十六进制，颜色只走语义令牌；颜色只承载活人相对密度，气候 u8 不参与着色。
8. 不许改弱任何断言。worldIa.test 与 views/layers.test 里的层清单随「第六层」同批更新（多了一层就是清单变了），不是放宽。
9. 注释与文档中文；提交说明中文。

## 不属于本 job

- 让建筑有种类、名字或住户：那要在 world-sim 的文化事实里加字段并升 SchemaVersion，属世界状态改动。
- 让事件**真的**带地点（JOB-0085 遗留的同一件事）。
- 文化层的时间窗（LEDGER_WINDOW_YEARS = 12）与 Coverage 口径差的界面化说明（现在只在 caveat 里说「只记到窗口内」）。
- 星图页暗色外观复核（JOB-0084 遗留）。
- 区级图上显示路线**方向**（现在只画线 + 计数，方向在左侧事实里读）。
- 真实 Tauri 宿主里对着活世界跑一遍（见 verification §7）。

## 验收命令

    cargo test -p app-api
    cd packages/contracts && npx vitest run
    cd apps/studio && npx tsc --noEmit -p tsconfig.json
    cd apps/studio && npx vitest run --reporter=dot
    cd . && python tools/dev/ui-class-check.py
    cd . && just lint
    cd . && just verify

## 写作用域

crates/app-api/src/views/culture.rs（新建）、crates/app-api/tests/views_culture.rs（新建）、crates/app-api/src/{layer_view.rs,views/mod.rs,workspace.rs}、tools/dev/contracts-gen/src/main.rs、packages/contracts/src/{generated/bindings.ts,contract.test.ts}、apps/studio/src/map/**、apps/studio/src/views/**、apps/studio/src/pages/world/layers.ts、apps/studio/src/pages/WorldPage.tsx、jobs/JOB-0086-*/、docs/03、docs/05、docs/06、docs/07、README.md。

## 完成定义

七条验收命令全绿；三级下钻 + 路线叠线亮暗两套皮肤各有截图为证；两份文档与 README 记录；提交后按惯例单独提交一次绑定。
