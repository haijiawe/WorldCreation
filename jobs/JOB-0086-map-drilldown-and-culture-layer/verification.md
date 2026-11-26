# JOB-0086 验收记录：地图套娃下钻与第六层文化

| 项目 | 值 |
| --- | --- |
| 提交 | f67993e |
| 规模 | 37 个文件，+4,891 / −108（37 files changed, 4891 insertions(+), 108 deletions(-)） |
| 起始 HEAD | 0d0afd9 |
| 日期 | 2026-11-21 |

## 1. 结果

完成。三个交付面各自可验证：

1. **地图三级下钻**：世界（可缩放、平移、点选的栅格图，叠已探明路线）→ 区域（地点按名字排成圆圈图，区外路线给计数徽章）→ 地点（居民 / 市场 / 作坊 / 路线 / 建筑 / 事件六块）。面包屑三级可回退，层级状态在刷新后缺失时回退到还有证据的那一级。
2. **第六层文化**：Rust 侧 LayerKind::Culture + CultureView（建筑 / 作品 / 节日），契约重新生成，分层页签多一个「文化」，地图地点内部显示该地点的建筑。
3. **路线的两处呈现**：世界图叠「已探明路线」（区域对合成一条、中点写条数、全航行时虚线），区级图内画本区地点之间的线。

## 2. 变更清单

### 新增

| 文件 | 说明 |
| --- | --- |
| crates/app-api/src/views/culture.rs | CultureView { coverage, buildings, works, festivals }；BuildingRow / WorkRow / FestivalRow；ledger 只看 now 之前 LEDGER_WINDOW_YEARS = 12 年 |
| crates/app-api/tests/views_culture.rs | 6 条：折叠三类事实、窗口外事实计入 coverage 但不折叠、空日志、剪枝日志、坏载荷、保留策略下的事实耐久 |
| apps/studio/src/map/mapDrill.ts | 三级 MapLevel、levelTrail、drillToRegion/drillToLocation/levelUp、indexRoutes、routesOfRegion/routesOfLocation、groupRoutesByRegionPair/groupRoutesByLocationPair、layoutRegionLocations、nodeOf、asLiteral、formatBp |
| apps/studio/src/map/RegionMap.tsx | 区级圆圈图：节点、市场环、区内连线、区外计数徽章、图例 |
| apps/studio/src/map/LocationInterior.tsx | 地点内部六块 + buildingPhaseLabel |
| apps/studio/src/map/mapAside.tsx | RegionAside / LocationAside（右侧事实栏） |
| apps/studio/src/map/mapDrill.test.ts | 20 条纯函数测试 |
| apps/studio/src/map/RegionMap.test.tsx | 14 条 |
| apps/studio/src/map/LocationInterior.test.tsx | 18 条 |
| apps/studio/src/views/CultureLayer.tsx | 文化层页签：summary + 三张表 + caveat |

### 修改

| 文件 | 说明 |
| --- | --- |
| crates/app-api/src/layer_view.rs | LayerKind 追加 Culture（末尾），NAMES 六项 |
| crates/app-api/src/views/mod.rs、crates/app-api/src/workspace.rs | culture 模块接线与分发 |
| tools/dev/contracts-gen/src/main.rs | 冻结导出类型 +4（BuildingRow / CultureView / FestivalRow / WorkRow） |
| packages/contracts/src/generated/bindings.ts | 重新生成（新四型 + LayerView 联合多一项） |
| packages/contracts/src/contract.test.ts | 冻结清单同步 |
| apps/studio/src/map/MapSection.tsx | 重写为三级容器：useDeferredView、effectiveLevel 回退、面包屑、懒加载 economy/industry/culture |
| apps/studio/src/map/WorldMap.tsx | 新增 routePairs 叠线（区域对合成、条数徽章、虚线） |
| apps/studio/src/map/map.css | 约 640 行新增：面包屑、叠线、区级圈图、右侧事实栏、地点内部六块、建筑行；暗色密度改写更大幅度 |
| apps/studio/src/map/MapSection.test.tsx、apps/studio/src/map/WorldMap.test.tsx | 下钻 6 条、叠线 4 条 |
| apps/studio/src/views/client.ts、LayerViewPanel.tsx、LayerSummary.tsx、errors.ts、fixtures.ts、layers.test.tsx | 五层 → 六层；错误文案用 LAYER_NAMES 拼，不再手写 |
| apps/studio/src/pages/world/layers.ts | FACT_LAYER_LABELS 加 culture，家族 question 改成六项说法 |
| apps/studio/src/pages/WorldPage.tsx | 地图分区传入 layerClient |

## 3. 实测证据

环境：Windows，cargo 1.96.0、rustc 1.96.0、node v24.21.0、pnpm 9.15.0、python 3.14.5、ruff 0.16.3。

| 命令 | 退出码 | 关键输出 |
| --- | --- | --- |
| cargo test -p app-api | 0 | 30 个测试二进制 / **485 passed / 0 failed / 1 ignored** |
| cd packages/contracts && npx vitest run | 0 | Test Files 1 passed / **Tests 27 passed** |
| cd apps/studio && npx tsc --noEmit -p tsconfig.json | 0 | 无输出 |
| cd apps/studio && npx vitest run --reporter=dot | 0 | Test Files **75 passed** / Tests **1109 passed**（12.28 s） |
| python tools/dev/ui-class-check.py | 0 | OK (**832** css classes, **708** jsx tokens, 0 orphans, 0 dead blocks) |
| just lint | 0 | cargo fmt --all --check、clippy -D warnings、pnpm -r lint、ruff、ui-class-check 全过 |
| just check-generated | 0 | check-generated: OK |
| just check-boundaries | 0 | files_scanned=764 violations=0；ui-world-state-writes 232 UI 文件 0 命中 |
| just verify | 0 | 工作区 **189 个测试二进制 / 3,429 passed / 0 failed / 9 ignored**（JOB-0080 为 188 / 3,423，本轮 +1 二进制 +6 条 = views_culture.rs）；studio 75 文件 / 1109 passed；python **689 passed**（17.19 s） |

分项测试数（逐文件）：mapView 19、mapDrill 20、WorldMap 25（21 + 叠线 4）、RegionMap 14、LocationInterior 18、MapSection 25（19 + 下钻 6），map 目录合计 121；views 目录 2 文件 33 条。

截图（CDP 驱动 headless Edge，1440×1000，D:\WorldCreation\.tmp\preview\）：

- v15-world-light.png（修叠线后 89,090 B）、v15-region-light.png（72,003 B）、v15-location-light.png（81,474 B）
- v15-world-dark.png（88,760 B）、v15-region-dark.png（72,289 B）、v15-location-dark.png（82,027 B）
- v16-world-dark.png（88,655 B，暗色密度改写后）

**截图壳是临时的**：仓库里没有可用的 Tauri 宿主，所以建了 apps/studio/map-preview.html + map-preview.tsx（假数据：12 region / 12 location / 10 路线 / 24 beings / 3 events / 1 市场 / 2 作坊 / 4 建筑），截完即删，git status 已确认不留痕。

## 4. 行为覆盖

- **世界 → 区域 → 地点**：点格 → 右侧详情 → 「进入这一区」→ 圈图 → 点节点 → 「进入这一地点」→ 六块明细；面包屑逐级可点回，末级 aria-current="page"。
- **只在需要时读**：世界级只读 exploration；区域级仍不读 economy/industry/culture；地点级才读三层（MapSection.test 用 read 数组逐级断言）。
- **区外路线**：一端在本区的路线不画线，只在节点右上给计数与对端区名（>9 写 9+）。
- **同一对地点多条路线**：合成一条线，中点徽章写条数；混合 treaty/voyage 用实线，全 voyage 用虚线。
- **建筑的四种阶段**：planned / building / done / derelict 各有中文；认不出的阶段码印「阶段码 N」而不猜；废弃的建筑不删、只弱化（muted + 删除线）。
- **文化层三张表**：建筑（阶段/等级/第几天）、作品（门类/品第/传播/是否仍在流传）、节日（年/年内序号/到场）；summary 里「N 栋建筑（M 栋已建成）、K 件作品（L 件仍在流传）、J 场节日」。
- **四态**：每块都分开 loading / 读不出来 / 没有 / 有内容（居民块还额外区分「读不出来 ≠ 这里没人」）。

## 5. 确定性和恢复

- 本轮零 world-sim 改动，SchemaVersion 未变（仍 8），kernel-vectors 与 world-golden 未重生成，六臂基线未动。
- CultureView 的折叠窗口相对 now 计算，纯函数式读取，不写状态。
- 地图层级状态是 UI 状态：世界 id 变化或数据缺失时回退到有证据的层级，不会卡在「指向一个不存在的区域」。
- 回滚点 0d0afd9：全部改动都在工作区，未触碰任何已提交的世界状态格式。

## 6. 偏差

1. **世界图叠线一开始画在区域之下，等于看不见**：首张截图（v14-world-light.png）里图例有「已探明路线」但画面上一条线都没有——区域格子是不透明底，线被整条盖住。改为画在区域之后，并加一条 DOM 顺序断言（routes 节点必须排在最后一个区域之后）钉住这个修复，防止有人顺手把顺序换回去。
2. **暗色下密度第一档读不出**：6% 混色在暖黑底上与面板同色，砾原（2 人）与冷杉岭（0 人）看起来一样。给暗色单独写一组 9/15/23/32% 的覆盖（只改百分比，色相与顺序不变），v16-world-dark.png 复核。
3. **区级图的名字截断断言被放弃**：原计划断言「超长名字截断成 12 字」，实测 RegionMap 不截断（displayName 只 trim），改钉真实行为「名字为空时退回 id 前六位」，不为了绿灯写一个假实现。
4. **culture 层的 Rust 代码不是 rustfmt 干净的**：just lint 首跑在 cargo fmt --all --check 处红，报 views_culture.rs 的多处换行与导入排序。跑 cargo fmt --all，git status 确认只改了本轮已修改的三个 .rs 文件，没有波及别的文件，重跑 lint exit 0。
5. **临时截图壳**：为保证「到达目标页面」而建的一次性入口，截完删除，不进提交。
6. **ui-class-check 抓出 5 个孤儿类**（location-interior__title / map__route / map__routes / region-map__link / region-map__swatch--solid），补齐真实规则（改名的标题、不吃指针事件的整组、实心图例块）后归零；改名又连锁出一个 location-interior__head 孤儿，补规则后 0。

## 7. 未验证与风险

1. **没有对着真实 Tauri 宿主跑过**：本机没有可用的 studio-host 运行环境，所有截图与交互证据都来自假数据壳 + 真实组件与真实样式表。真实 IPC 链路上 world_layer_view(layer='culture') 的返回没有在界面里走通一次。
2. **文化层从未对着活世界渲染过**：culture 视图的 6 条测试用的是合成事件日志；真实世界里建筑/作品/节日的数量与分布没有观测记录。
3. **世界图叠线会穿过区域名**：线画在区域之后，视觉上必然跨过格子里的名字与读数。目前只靠 2px 线宽与约 0.9 的透明度控制干扰，没有做绕开文字的排版。
4. **区级图不显示方向**：只画线 + 条数，方向与安全在右侧事实里逐条读；跨区路线不画线，只有计数。
5. **建筑仍然没有「里面」**：模型里没有种类、没有名字、没有住户，界面如实说明；「房子里面的」这条需求在模型层面未实现，不是界面遗漏。
6. **节日序号从 0 起照实印**：界面不写「第 1 场」，读者可能先困惑一秒；这是刻意不为界面编一个模型里没有的序号。
7. **小世界（4×3）时 SVG 居中留白偏大**（沿用 JOB-0085 的观察，未改）。
8. **星图页暗色仍未复核**（JOB-0084 遗留）。

## 8. 安全与性能

- 新增读路径不写世界状态；地图只发读命令，且 active 为 false 时不发。
- 地点级新增三次按需读取（economy / industry / culture），不在地点级就不发请求；useDeferredView 的 read 回调要求 useCallback 稳定，避免每次渲染重发。
- CultureView 的折叠窗口是 12 年，行数上界由建筑/作品/节日的事实条数决定；未做分页（与既有五层视图同一水平）。
- 无新增依赖；map.css 零十六进制，颜色全部走语义令牌。

## 9. 关闭

七条验收命令全绿（cargo test -p app-api / contracts / tsc / vitest / ui-class-check / just lint / just verify），三级下钻与路线叠线在亮暗两套皮肤下各有截图为证，临时壳已删。剩余事项见 §7。
