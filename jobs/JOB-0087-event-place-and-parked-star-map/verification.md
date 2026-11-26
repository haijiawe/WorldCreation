# JOB-0087 验收记录：事件带地点与星图搁置

| 项目 | 值 |
| --- | --- |
| 提交 | 923b569 |
| 规模 | 33 个文件，+810 / −140（33 files changed, 810 insertions(+), 140 deletions(-)） |
| 起始 HEAD | 363f1fa |
| 日期 | 2026-11-22 |

## 1. 结果

完成。两个交付面各自可验证：

1. **事件自己带地点**：`EventEnvelope` 追加 `place: Option<EntityId>`，由内核在事件提交那一刻从世界状态读出并随事件落盘；`SchemaVersion` 8 → 9、`SUPPORTED_SCHEMA_VERSIONS` `[8]` → `[9]`；`EventRow` 增 `place_id` / `place_name`，事件流与「此刻」都印地点，没有地点写「与地点无关」；地图把「与地点无关」与「地点不在这页地理」分开计数。
2. **星图从主导航搁置**：`PAGES` 标 `parked`，导航 / roving tabindex / 方向键首尾 / 折叠宽度全部只认 `NAV_PAGES`；页面、测试与投影接口原样保留，重新启用只删一行。

## 2. 变更清单

### 新增

| 文件 | 说明 |
| --- | --- |
| jobs/JOB-0087-event-place-and-parked-star-map/contract.md | 本批契约 |
| jobs/JOB-0087-event-place-and-parked-star-map/verification.md | 本文件 |

### 修改

| 文件 | 说明 |
| --- | --- |
| crates/world-domain/src/envelope.rs | `EventEnvelope` / `EventEnvelopeWire` 加 `place: Option<EntityId>`；`with_place` builder 与 `place()` 读口；62 个 `new` 调用点不动 |
| crates/world-domain/src/version.rs | `CURRENT` 8 → 9，文档补一条「9 — JOB-0087: EventEnvelope 追加 place」 |
| crates/world-domain/tests/envelope_contract.rs | 事件 wire 形状加 `"place":null`、字段数 10 → 11，并显式钉「没地点写 null 不省略键」 |
| crates/world-sim/src/event.rs | `place_of(state, subject)` 三条规则 + `append` 里 `.with_place(place)`；唯一写入口 |
| crates/world-sim/tests/events.rs | 五条：地点 / 活人 / 区域 / 无位置 subject / 写入时冻结 |
| crates/world-store/src/snapshot.rs | `SUPPORTED_SCHEMA_VERSIONS` `[8]` → `[9]`；「未知版本」用例改用 10 并写明为何不能再写死当前版本 |
| crates/world-store/tests/{saves_sqlite.rs,snapshot_container.rs} | 两处「将来的版本」从 `CURRENT + 1` 派生，不再写死 9 |
| crates/app-api/src/projection.rs | `EventRow` 加 `place_id` / `place_name`；`event_row(state, event)` 与 `place_name(state, id)`（先地点后区域，查不到退回 base32） |
| crates/app-api/src/materialise.rs | `REALISTIC_EARTH_SEED_ONE_STATE_HASH` 重钉（place 进 Narrative 导致 postcard 摘要变化） |
| crates/app-api/tests/projection.rs | `event_feed_reports_the_place_the_envelope_recorded`：四行覆盖 location / region / None / 查不到 |
| packages/contracts/src/generated/bindings.ts | 生成器重新产出，`EventRow` 两个新字段 |
| apps/studio/src/App.tsx | `parked` 字段 + `NAV_PAGES`，四处导航相关改读 `NAV_PAGES` |
| apps/studio/src/App.test.tsx、shell.a11y.test.tsx | 断言搁置清单、四条星图用例改「直接打开」、`nav-universe` 为 null |
| apps/studio/src/map/MapSection.tsx | `attributeEvents` 三参（去掉 beings）、`placeless` 与 `unplaced` 分开、地点级事件按 `place_id` 筛、caveat 重写 |
| apps/studio/src/map/{MapSection,LocationInterior}.test.tsx | 六条 `attributeEvents` 重写 + 两种「不在图上」分开计数 |
| apps/studio/src/pages/world/{EventFeedPanel.tsx,WorldPulse.tsx} | 行内印「地点 X」/「与地点无关」 |
| apps/studio/src/pages/{WorldPage.test.tsx,world/worldIa.test.tsx} | 夹具补字段 + 五条地点断言 |
| apps/studio/src/projection/client.ts、client.test.ts | `readNullableId` 解码 `place_id`，只校验形状不判类型 |
| apps/studio/src/ai/rejections.test.ts | 夹具补 `place_id` / `place_name` |
| tests/kernel-vectors/golden/kernel-vectors.txt | 44 向量重生成（只动两条 envelope 的版本与 blake3） |
| tests/population/baseline.json | 六臂 state_hash 重钉，job 改 JOB-0087，reason 补「place 只进信封」 |
| docs/05-domain-runtime-contracts.md | §6.3 加 place 与三条规则；§9.2 版本表补 5→6/6→7/7→8/8→9 |
| docs/07-studio-ui-and-projection.md | §3.2 星图搁置；§5 归属改「记录不是推断」并新增一条 |
| docs/03-implementation-plan.md | JOB-0087 两行 |
| README.md | JOB-0087 叙述段 |

## 3. 实测证据

| 命令 | 退出码 | 关键输出 |
| --- | --- | --- |
| cargo test -p world-domain -p app-api | 0 | 全部 ok（world-domain 含 envelope_contract 5 条；app-api projection 20 条） |
| cargo test -p world-sim | 0 | 全绿；`--test events` 8 passed（+5） |
| cargo test -p world-store | 0 | 89 + 13 + 17 + 2 passed / 0 failed |
| just generate | 0 | contracts-gen 写 bindings.ts + index.ts，diff `15 +++++++++++++++` |
| just kernel-vectors-update | 0 | 44 vectors，diff 只有 4 行（两条 envelope 的 schema_version 8→9 与对应 blake3） |
| just world-golden-update | 0 | **文件无变化**（234 vectors / 33 世界） |
| just test-population | 0 | 51.0 s wall；六臂哈希重钉后全绿，计数器逐项未变 |
| cd apps/studio && npx tsc --noEmit -p tsconfig.json | 0 | 无输出 |
| cd apps/studio && npx vitest run --reporter=dot | 0 | Test Files **75 passed** / Tests **1,113 passed**（11.61 s） |
| python tools/dev/ui-class-check.py | 0 | OK (**832** css classes, **708** jsx tokens, 0 orphans, 0 dead blocks) |
| just lint | 0 | fmt check / clippy -D warnings / pnpm -r lint / ruff / ui-class-check 全过 |
| just verify | 0 | 工作区 **189 测试段 / 3,435 passed / 0 failed / 9 ignored**；contracts 27；studio 75/1,113；python **689 passed** |
| just test-replay | 0 | world-simsession_persistence 与 worldctl golden 均 ok |
| just test-fault-injection | 0 | window-1/2/3 全 PASS，`result=PASS windows=3/3` |
| just test-e2e | 2 → 0 | 首次 `missing-artifact`（本机无宿主可执行文件）；`just test-e2e-rebuild` 重建后 **PASS**：`ready_in=0.45s`、`freshness=ok`、`list_worlds` 往返一次、干净退出 |

分项（studio，逐文件）：`map/MapSection.test.tsx` 与 `MapSection` 相关 +4、`pages/world/worldIa.test.tsx` +2、`pages/WorldPage.test.tsx` +3、`projection/client.test.ts` +2；`App.test.tsx` 与 `shell.a11y.test.tsx` 改写既有用例（不增总数）。

截图（CDP 驱动 headless Edge；`D:\WorldCreation\.tmp\preview\`）：

- `v14-event-place-light.png`（900×900）、`v14-event-place-dark.png`（900×900）：事件流三行分别显示「地点 渡口」「地点 与地点无关」「地点 河谷上游」。
- `v14-nav-light.png`、`v14-nav-dark.png`（1440×900）：主导航四个页签（世界 / 媒体 / 审批队列 / 应用信息），星图不在其中。
- 事件流截图用一个一次性预览壳（`apps/studio/preview-event.html` + `preview-event.tsx`，真实组件 + 真实样式表 + 三条假行），截完删除，`git status` 确认无残留。

## 4. 行为覆盖

- **place 的三条规则**：关于地点的事件带它自己；关于活人的带他当时所在的地点；关于区域的带该区域；派系/物种等无位置 subject 记 `None`。
- **冻结在写入那刻**：先 append 一条关于某人的事件，再用 `SetBeingLocation` 把人搬走——旧事件仍指向原地，新事件指向新地（`the_place_is_frozen_at_write_time`）。
- **wire 形状**：`place` 与 `caused_by` 一样是显式 tag，无地点写 `null` 不省略键；字段数 11。
- **读模型**：`place_name` 先查地点再查区域，都查不到退回 base32（不编名字）。
- **界面**：事件流与「此刻」逐行印地点；无地点写「与地点无关」；地图把 `placeless` 与 `unplaced` 分开计数、分开写文案。
- **星图搁置**：`PAGES` 仍含 universe（代码保留），`NAV_PAGES` 四项；`nav-universe` 不在 DOM；直接 `initialPage="universe"` 仍能渲染页面。

## 5. 确定性和恢复

- `place` 由内核从状态读出，不引入时钟、随机数或读侧推算；同一世界同一起点推进两次，事件的地点逐条相同（事件本身逐位相同）。
- 六臂 `state_hash` 变化的原因已钉在 `baseline.json` 的 reason 里：place 进 `Narrative.events` 使 postcard 布局变化，**计数器逐项未变**（695/18/323、863/71/208、846/51/205、888/9/121、885/37/152、824/5/181）。
- `world-golden` 零变化是「行为没动」的正面证据；`kernel-vectors` 只动两条 envelope 是「布局变了」的正面证据。
- 回滚点 `363f1fa`：全部改动在工作区；`SchemaVersion` 升到 9 之后，旧的 v8 快照按既有政策被拒绝（无迁移器）。

## 6. 偏差

1. **`EventEnvelope::new` 不加参数，走 `with_place` builder**：62 个构造点只有个位数关心地点，给 `new` 加参数会让其余全部各写一个 `None`。代价是「忘了写 place」不会编译报错，靠「唯一写入口在 `event::append`」这条约定兜住。
2. **契约里不加 `place_kind`**：`place_id` 是 Location 还是 Region 拿地理数据查即可（两类 id 位模式不相交），不在契约里再造一套词汇；代价是客户端必须持有地理表才能分类。
3. **`just test-e2e` 首跑 exit 2（missing-artifact）**：本机没有现成的宿主可执行文件（`apps/studio/src-tauri/target` 与仓库根 `target` 下都没有），不是本批引入的回归。按 justfile 的说明走 `just test-e2e-rebuild` 重建，重建后 PASS（`ready_in=0.45s`、`freshness=ok`、一次真实 `list_worlds` 往返、干净退出）；重建产物不入库。
4. **`world-store` 两处「将来的版本」写死 9**：升到 9 之后这两条变成「拒绝自己刚写的快照」而变红。修法不是把 9 改成 10（下次升版本还会红），而是从 `SUPPORTED_SCHEMA_VERSIONS` 派生 `+1`，并在注释里写清这条约定。
5. **事件归属去掉 beings 第四参**：`attributeEvents(events, regions, locations)` 不再需要活人表——地点是事件自己记的。原先「人走了归属就变」的行为随之消失，测试改成钉「subject 是谁不影响归属」。
6. **临时截图壳**：事件流在真实宿主里读不到世界，所以用一次性预览壳渲染真实组件；截完删除，不进提交。

## 7. 未验证与风险

1. **没有对着真实 Tauri 宿主跑过**：地点字段与星图搁置的证据来自真实组件 + 假数据壳 / 真实 dev server，没有在活世界上走一遍完整 IPC。
2. **v8 世界读不了**：没有迁移器，这是既有政策（精确匹配 `SUPPORTED_SCHEMA_VERSIONS`）。仓库里没有需要迁移的用户世界，但外部若有 v8 存档会直接 `VersionUnsupported`。
3. **`place` 只解析一层**：事件记的是 Location 或 Region 的 id；跨星球（不止一个 `primary_planet` 切片）时，地图只能把它们计入「不在这页地理里」。
4. **`place_name` 是现在的名字**：地点目前不改名，所以成立；若将来支持改名，要改成「事发时的名字」，届时需要快照化名字而不是每次现查。
5. **星图搁置后仍有代码维护成本**：`universe/` 与 `UniverseMapClient` 仍在编译与测试里，只是不可达；若长期不用，会出现「测试绿但没人用」的腐化。
6. **`test-e2e` 需要先有宿主产物**：本机首次跑是 `missing-artifact`，重建后才 PASS。也就是说这条门禁在干净检出上必须先 `just test-e2e-rebuild`，`just test-e2e` 会按设计 exit 2 而不是假装通过。
7. **`world-store/README.md` 里的 `SUPPORTED_SCHEMA_VERSIONS = &[1]` 早已过期**（本批未改，属于历史遗留文档漂移）。

## 8. 安全与性能

- 每个事件多一个 `Option<EntityId>`（编码上最多 17 字节），信封体积几乎不变；`place_of` 是三次查表，无分配、无 IO。
- 读侧不再为每条事件扫活人表，地图的事件归属从 O(事件 × 活人) 降为 O(事件)。
- 无新增依赖；无新增 IPC 命令；UI 侧没有新的轮询或订阅。

## 9. 关闭

全部验收命令 exit 0（`test-e2e` 先按设计报 `missing-artifact`，`just test-e2e-rebuild` 重建后 PASS）；地点与星图搁置在亮暗两套皮肤下各有截图为证；临时截图壳已删。剩余事项见 §7。
