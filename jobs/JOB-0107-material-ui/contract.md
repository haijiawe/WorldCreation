# JOB-0107 契约：物质层界面

## 1. 身份

| 项 | 值 |
| --- | --- |
| 工单 | JOB-0107 |
| 名称 | 物质层界面（物资页、地图物质图层、器物履历） |
| 阶段 | 物质层第十段（docs/12 阶段表最后一项） |
| 依赖 | JOB-0096…0104（地、房、田、畜、车、矿都已进状态）、JOB-0105（内容包入口，物资页要读目录来源） |
| 回滚点 | JOB-0105 的绑定提交 |

## 2. 目标

- A. 物资页：把 28 种货的目录（名称、类别、基准价、每吨价、营养、保质期、单位质量）摆到界面上，并标出「质量未知不是免费」。
- B. 地图物质图层：在每个 region 上显示地块/建筑/田块/畜群/矿脉/载具的计数，让「这一带有什么」看得见。
- C. 地点内部面板：`LocationInterior` 现在只列建筑名字，改成按作品种类分组（住房/粮仓/工坊/磨坊/畜栏/车/船/飞机），并显示田块与畜群。
- D. 器物履历：选中一个地块或建筑时能看到它的属地、面积、存量、维护状态（只读，不做编辑）。

## 3. 范围与所有权

### Owned

- 后端 `crates/app-api/src/state_view/material.rs`（新建）：`MaterialView` 与 `deaths` 无关，只读 `WorldState.material`。
- 后端 `crates/app-api/src/state_view/mod.rs`：`StateLayerKind` 增加 `Material`，`NAMES` 同步。
- 契约三处名单 + 重新生成 `packages/contracts/src/generated`。
- 前端 `apps/studio/src/state/client.ts`：`STATE_LAYERS` 与 `STATE_LAYER_LABELS` 加一层；新增 `MaterialPanel`。
- 前端 `apps/studio/src/map/WorldMap.tsx` / `MapSection.tsx` / `map.css`：物质图层的渲染与图例。
- 前端 `apps/studio/src/map/LocationInterior.tsx`：按作品种类分组，附田块与畜群。
- 测试：`apps/studio` 现有 79 文件 1,166 条必须继续通过；新增面板与图层的测试各一条。

### Forbidden

- 不做编辑：界面只读，改数据仍然只能走 IPC 变异（JOB-0106 的编辑器负责写）。
- 不做实时推流：仍然靠 `world_state_view` 拉一次快照，与既有面板一致。
- 不动 `SchemaVersion`、不动 `assets/content/`：本单只加投影与组件，金样必须零 diff。

## 4. 输入与约束

1. 投影只读状态，不写状态；`state_view` 的既有规矩是「一个 view 一个 IPC 返回」。
2. 新增 `StateLayerKind` 变体必须同步 `NAMES`、契约冻结名单与前端 `STATE_LAYERS`，否则 `pnpm -r lint` 与 vitest 会红。
3. 地图渲染必须走既有 SVG 组件与 `map.css` 的类名体系，`python tools/dev/ui-class-check.py` 必须仍然 0 orphans / 0 dead blocks。
4. 所有新文案用中文。

## 5. 行为提取

| 场景 | 期望 |
| --- | --- |
| 打开物资页 | 28 行货，按类别分组，每行有基准价与每吨价 |
| 某种货 `mass_kg_per_unit == 0` | 每吨价显示「质量未知」，不显示 0 元 |
| 切到地图物质图层 | 每个 region 显示地块/建筑/田块/畜群/矿脉/载具计数 |
| 世界里没有任何物质实体 | 图层显示 0 而不是空白或报错 |
| 点开一个地点 | 建筑按种类分组，田块与畜群单独列出 |

## 6. 验收命令

```
just verify
just test-population
just test-replay
just test-e2e-rebuild
```

本单不动世界逻辑，所以四条门禁应当**零重钉**：kernel-vectors、world-golden、物化哈希、六组基线全部逐字节不变。

## 7. 交付物

- 代码：上表 Owned 全部文件。
- 单测：后端投影 2 条、前端组件 2 条。
- 文档：`docs/12` 阶段表、`docs/03` 设计行与门禁行、`docs/06` CAP、`docs/11` 剩余缺口、`README` 段落。
- 本目录 `contract.md` 与 `verification.md`。

## 8. 风险与回滚

- 风险：新增 `StateLayerKind` 变体让契约冻结表变长，若漏改一处，`pnpm -r lint` 直接失败（不会静默）。
- 风险：地图图层数据量大时渲染变慢；真实世界的物质实体数以千计，按 region 聚合后只有几十行，可接受。
- 回滚：`git revert` 即可；本单不产生任何状态格式变化。