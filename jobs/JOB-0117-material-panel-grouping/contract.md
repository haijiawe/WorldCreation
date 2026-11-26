# JOB-0117 契约：地点面板按地点分组，窄屏下也别挤成一团

## 1. 身份

- 工单：JOB-0117（补 JOB-0107 留的两处界面缺口：`docs/11` §22.3 与 §22.5）。
- 触发 22.3：物质层的 `structure_groups` / `field_groups` / `herd_groups` 三份明细的 key 只有 work/crop/breed，没有地点。于是「这个镇子里有什么建筑」读出来的是**全世界**按种类聚合的数。数不算错，但它回答的不是点开这个地点时想问的问题。
- 触发 22.5：物质层与地图面板在窄屏下每格塞十几项计数，拥挤且没有实测过。
- 回滚点：JOB-0115 的绑定提交（待填）。

## 2. 目标

- **A 地点行带自己的分组。** `LocationMaterialRow` 增加三份只统计该地点的分组明细（建筑、田块、畜群），顶层三份仍是全量。
- **B 界面各读各的。** 地点面板读地点自己的分组，总览页读顶层分组。
- **C 不新增导出类型。** 复用既有的 `StructureWorkRow` / `FieldCropRow` / `HerdBreedRow`，因此不动 `contracts-gen` 与冻结名单。
- **D 窄屏可读。** 窄屏下把每格压成更少列、更小字号与间距，长中文标签可换行，**不隐藏任何计数**。
- **E 不留孤儿样式。** `python tools/dev/ui-class-check.py` 必须 OK。

## 3. 范围与所有权

### Owned

- `crates/app-api/src/state_view/material.rs`：地点行增加三份分组，排序与边界口径沿用现有（code 升序、孤儿不进地点行）。
- `crates/app-api/tests/state_view.rs`：夹具与断言跟进。
- `apps/studio/src/state/client.ts`：`EMPTY_STATE_VIEWS` 与 `REQUIRED_BODY_FIELDS` 补新字段。
- `apps/studio/src/state/material/MaterialPanel.tsx`、`apps/studio/src/map/LocationInterior.tsx` 与两份测试。
- `apps/studio/src/state/state.css`、`apps/studio/src/map/map.css`：窄屏媒体查询。

### Forbidden

- 不碰 `crates/world-sim/**`、`assets/content/**`、仓库根 `tests/**`、`docs/**`、`jobs/**`（本目录除外）。
- 不升 schema、不改冲突表、不重钉任何金样（本单零重钉）。
- 不新增导出 DTO 类型（否则要动契约三处）。

## 4. 输入与约束

- 数据形状：`LocationMaterialRow` 现有 14~16 个计数字段，新增三份 Vec 分组。
- 排序：分组按 code 升序（建筑按 work 的 code、田块按 crop 的 code、畜群按 breed 的 code），与顶层一致。
- 边界：指向不存在地点的记录不进任何地点行，但仍进顶层与全局合计（沿用 JOB-0107 口径）。
- 窄屏：断点沿用仓里已有的媒体查询习惯；不引入新的 CSS 命名体系。

## 5. 行为提取

| 情形 | 旧行为 | 新行为 |
| --- | --- | --- |
| 点开某地点看建筑 | 全世界按 work 聚合 | 只统计该地点 |
| 总览页看建筑分布 | 全世界按 work 聚合 | 不变 |
| 孤儿记录 | 进明细与合计 | 进顶层与合计，不进地点行（不变） |
| 窄屏宽度 < 900px | 多列挤压 | 压成两列或一列，字号与间距缩小，标签可换行 |

## 6. 验收命令

```
cargo test -p app-api --test state_view
cargo test -p app-api
pnpm -C apps/studio exec vitest run
pnpm -C apps/studio exec tsc --noEmit
python tools/dev/ui-class-check.py
pnpm -C packages/contracts exec vitest run
```

## 7. 交付物

- 后端 2 个文件、前端 6 个文件（含三份测试与两份样式）。
- 本目录 `contract.md` 与 `verification.md`。

## 8. 风险与回滚

- 风险：地点行变大（每行多三份数组），地点多时响应显著变大。缓解：分组只统计该地点，天然比顶层小得多。
- 风险：窄屏媒体查询可能压坏桌面布局。缓解：断点隔离，桌面端规则不变。
- 回滚：`git revert` 实现提交即可，零仿真影响，无需重钉。
