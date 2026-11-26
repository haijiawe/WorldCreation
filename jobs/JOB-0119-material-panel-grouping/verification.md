# JOB-0119 面板分组可展开 + 物质层逐行解码校验 — 验收记录

## 1. 交付身份

- 工单：JOB-0119
- 实现提交：`0f2f803091092fdcc37b42f8e4e75519e6bfe527`
- 绑定提交：紧接着的下一笔提交「JOB-0119：把验收记录绑定到 0f2f803」，只改验收记录与文档，不改代码
- 回滚点：`03985d55eb6bba5f7888e261b9c2b50a4738c865`

## 2. 交付物

| # | 位置 | 内容 |
| --- | --- | --- |
| 1 | `crates/app-api/src/state_view/material.rs` | `MaterialEntityRow` 追加 `group_code: u16` |
| 2 | `crates/app-api/tests/state_view.rs` | 六类实体逐行核对分组码（24 passed） |
| 3 | `apps/studio/src/state/client.ts` | `integer` 字段类型、`requireField`、10 张行字段表、`MATERIAL_TABLES`、`assertMaterialRows` |
| 4 | `apps/studio/src/views/groupEntities.tsx` | 新建 `GroupEntities` 与 `entitiesOfGroup`，原生按钮 + `aria-expanded` |
| 5 | `apps/studio/src/map/MaterialPanel.tsx` | 地点行分组列改成可展开 |
| 6 | `apps/studio/src/map/LocationInterior.tsx` | 三张表的分组列改成可展开并接履历 |
| 7 | `apps/studio/src/{state,map}/*.css` | 展开区与个体列表样式 |
| 8 | `packages/contracts/src/generated/bindings.ts` | 只多一个字段，导出类型数不变 |

## 3. `group_code` 的六类来源（实测逐个核对）

| 实体 | 取值 | 举例 |
| --- | --- | --- |
| 地块 | `parcel.kind.code()` | 0 城市 / 1 耕地 / 2 牧场 / 3 林地 / 4 矿地 / 5 水面 |
| 建筑 | `structure.work` | 作品号 |
| 田块 | `field.crop` | 作物号 |
| 畜群 | `herd.breed` | 品种号 |
| 矿脉 | `deposit.good.code()` | 货号（当前只有矿石） |
| 载具 | `vehicle.work` | 作品号 |

## 4. 前端行为

- 只有 `layer === material` 时调 `assertMaterialRows`；其余四层仍是 `assertLayerBody` 的浅校验。
- 分组行渲染成 `button[aria-expanded]`，展开后按 `group_code` 过滤实体行。
- 点个体复用 `onPick` → `historyFor` → `EntityHistoryPanel`，与 JOB-0109 同一条入口。

## 5. 单测

| 位置 | 数量 | 覆盖 |
| --- | --- | --- |
| `crates/app-api/tests/state_view.rs` | 24（+1） | 每个实体行的 `group_code` 与同名分组行一致 |
| `apps/studio/src/state/client.test.ts` | +5 | `integer` 字段、缺字段报错、物质层严格校验 |
| `apps/studio/src/map/MaterialPanel.test.tsx` | +6 | 展开收起、空分组、点个体 |
| `apps/studio/src/map/LocationInterior.test.tsx` | +7 | 三张表的展开与个体 |

## 6. 零重钉

| 项 | 值 |
| --- | --- |
| `SchemaVersion` | 19（未动） |
| 冲突集 | 887（未动） |
| kernel-vectors | 50 向量零 diff |
| world-golden | 234 向量零 diff |
| 导出类型数 | 不变 |
| `baseline.json` | 未动 |

## 7. 门禁

四条门禁同树合跑（与 JOB-0118），全部 exit 0：`just verify` 189 段 / **3,657 passed** / 9 ignored（contracts 29、studio 83 文件 / **1,257 条**、python 689、ui-class 919 css / 798 jsx、kernel-vectors 4,086 B / 50 向量、world-golden 234 向量）；`just test-population` 9 段 / 21 passed；`just test-replay` 2 段 / 20 passed；`just test-e2e-rebuild` `ready_in=0.73s`。

## 8. 推断 / 未验证 / 偏差 / 风险

**推断**：分组码与分组行键一致就能正确分桶（单测只覆盖夹具里的六类，不等于任意内容包都成立）。

**未验证**：真实 GUI 里没点过展开；包里的自定义作品/作物编号很大时展开列表的长度与性能没测；窄屏下展开后是否溢出没看图。

**偏差**：只到「种类 + 分组码」两层，没有排序与筛选；展开是行内清单不是抽屉；其余四层仍浅校验。

**风险**：物质层严格校验把宿主漏字段变成整页报错（更吵但更诚实）；分组码若与后端分组行键再次分叉，展开会是空列表且只有单测能抓住。

## 9. 复核入口

- 后端：`crates/app-api/src/state_view/material.rs` 的 `MaterialEntityRow` 与 `entities` 构造处
- 前端解码：`apps/studio/src/state/client.ts` 的 `assertMaterialRows`
- 组件：`apps/studio/src/views/groupEntities.tsx`
- 门禁：`cargo test -p app-api --test state_view`、`pnpm -C apps/studio exec vitest run`、`python tools/dev/ui-class-check.py`