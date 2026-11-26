# JOB-0087：让事件真的带地点，并把星图从主导航里搁置

- 状态：已完成（收口记录见同目录 verification.md）
- 能力判定：不推进能力账本。事件契约（CAP-021）多了一个字段、SchemaVersion 8 → 9，事件地点是**已有事实的补记**，不是新能力；星图（CAP-016）不是新增也不是删减，是把入口从导航里摘下来，页面与投影接口原样保留
- 起始 HEAD：363f1fa
- 回滚点：363f1fa

## 本 job 解决的 4 件事

| # | 问题 | 处理 |
| --- | --- | --- |
| 1 | JOB-0085/0086 的地图与事件页都得按 subject 的**当前**所在地倒推事件发生在哪：「人走了，昨天在渡口的事就记到今天这座城」 | `EventEnvelope` 追加 `place: Option<EntityId>`：内核在事件**写入那一刻**从世界状态读出地点并永久写进信封，读侧不再推算。升 `SchemaVersion` 8 → 9（postcard 是定位编码，加字段必须升版本，否则旧字节会静默错位） |
| 2 | 事件读模型没有地点，前端只能拿着 subject 去查地理表，查到什么算什么 | `EventRow` 增 `place_id` / `place_name`（都可以为 null），事件页「此刻」与「事件」两个分区都把它印出来，没有地点就写「与地点无关」 |
| 3 | 地图的「本区事件」把「与地点无关」和「地点不在本页」混成一个「未定位」 | 两种分开计数、分开写文案：`placeless`（信封里 place 是 None）与 `unplaced`（地点不在这页地理里，比如发生在别的星球切片） |
| 4 | 星图在导航里占一格，但它现在没有独立用途（选星球应该在世界/地图上下文里选） | `PAGES` 里标 `parked: true`，导航、roving tabindex、方向键首尾全部只认 `NAV_PAGES`；页面代码、测试与投影接口都保留，重新启用只需删掉那一行 |

## 不可违反的不变量

1. `place` 只有一个写入口：`world-sim/src/event.rs` 的 `event::append`。系统不许各自把位置传下来，读侧不许倒推——倒推会把「当时在渡口」写成「现在在渡口」。
2. 规则是三条，只按 subject 的 kind 分：`Location` ⇒ 它自己；`Being` ⇒ 它此刻所在的 location；`Region` ⇒ 该 region。其余 subject（派系、物种、整场战争）一律 `None`，不许为了「有值」去猜。
3. 62 个 `EventEnvelope::new` 调用点一个都不改：place 走 `with_place` builder，绝大多数构造点不关心地点。
4. 契约里不加 `place_kind`：`place_id` 是 Location 还是 Region，拿它去地理数据里查即可（两类 id 位模式不相交），不在契约里再造一套词汇。
5. 空 / 与地点无关 / 不在这页地理三件事分开写；「未知」这个词不许用来掩盖「这条事实本来就不落在某个位置上」。
6. 星图是**搁置**不是删除：`PAGES` 保留条目，导航侧改读 `NAV_PAGES`。凡是按页签下标算的东西（roving tabindex、方向键首尾、折叠宽度）都必须跟着 `NAV_PAGES` 走，否则 End 键会把焦点送到不存在的按钮上。
7. 版本升高后旧快照一律拒绝（`SUPPORTED_SCHEMA_VERSIONS` 精确匹配、无迁移器，这是既有政策）；`SUPPORTED_SCHEMA_VERSIONS` 必须同批从 `[8]` 改 `[9]`，不改就会出现「自己存下来的快照自己读不了」。
8. 金样与基线只允许两种变化：与版本号/布局直接相关的字节，以及由它引起的摘要。`world-golden` 本轮**零变化**（33 世界的行为没动）；`kernel-vectors` 只动两条 envelope 的 `schema_version` 与对应 blake3；六臂基线六个 state_hash 全动而计数器逐项相同。
9. 不许改弱任何断言。版本号、字段数量、wire 形状的钉法都跟着改，但改的是「新的正确形状」，不是「不再检查」。
10. 注释与文档中文；提交说明中文。

## 不属于本 job

- 事件的**区域**级历史追溯、跨星球地点解析（`place` 只记 id，解析留给读侧）。
- 星图的重新设计（将来「在地图上选星球」是另一件事，本 job 只把入口摘下）。
- `place` 参与任何玩法判定：本轮它只供展示，六臂计数器逐项相同即证据。
- 快照迁移器（v8 → v9）：既有政策是拒绝旧版本，不写迁移。
- 星图暗色外观复核、真实 Tauri 宿主里对着活世界跑一遍（见 verification §7）。

## 验收命令

    cargo test -p world-domain -p world-sim -p world-store -p app-api
    cd packages/contracts && npx vitest run
    cd apps/studio && npx tsc --noEmit -p tsconfig.json
    cd apps/studio && npx vitest run --reporter=dot
    cd . && python tools/dev/ui-class-check.py
    cd . && just lint
    cd . && just test-population
    cd . && just verify

## 写作用域

crates/world-domain/src/{envelope.rs,version.rs}、crates/world-domain/tests/envelope_contract.rs、crates/world-sim/src/event.rs、crates/world-sim/tests/events.rs、crates/world-store/src/snapshot.rs、crates/app-api/src/{projection.rs,materialise.rs}、crates/app-api/tests/projection.rs、packages/contracts/src/generated/bindings.ts、apps/studio/src/{App.tsx,App.test.tsx,shell.a11y.test.tsx}、apps/studio/src/projection/{client.ts,client.test.ts}、apps/studio/src/map/{MapSection.tsx,MapSection.test.tsx,LocationInterior.test.tsx}、apps/studio/src/pages/{WorldPage.test.tsx,world/EventFeedPanel.tsx,world/WorldPulse.tsx,world/worldIa.test.tsx}、apps/studio/src/ai/rejections.test.ts、tests/kernel-vectors/golden/kernel-vectors.txt、tests/population/baseline.json、jobs/JOB-0087-*/、docs/03、docs/05、docs/07、README.md。

## 完成定义

上述验收命令全绿（`just verify` 含 test-replay / faults / population / e2e）；事件地点与星图搁置在黑白两套皮肤下都有截图或量测为证；两份文档与 README 记录；提交后按惯例单独提交一次绑定。
