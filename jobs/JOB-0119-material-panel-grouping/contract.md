# JOB-0119 面板分组可展开 + 物质层逐行解码校验 — 契约

## 1. 身份

- 工单：JOB-0119
- 回滚点：JOB-0117 绑定提交 `03985d55eb6bba5f7888e261b9c2b50a4738c865`
- 前置：JOB-0117 给了地点行三份分组，但分组是一句「粮仓 2 栋」，点不开。

## 2. 目标

A. 每个物质实体行带 `group_code: u16`，与分组行的键逐字相同（地块取 `parcel.kind.code()`、建筑与载具取 `work`、田块取 `crop`、畜群取 `breed`、矿脉取 `good.code()`），前端据此把「作品 3 号」与「作物 3 号」分开。
B. 地点面板与地点内部面板的分组列改成可展开按钮（`aria-expanded`），展开后逐个列出个体，点个体可查履历。
C. 前端解码器对物质层逐行校验字段（`assertMaterialRows`），其余四层仍只校验 body 顶层。

**不做**：不改后端统计口径、不加新读口、不动 schema、不新增导出类型。

## 3. 范围与所有权

**Owned**：`crates/app-api/src/state_view/material.rs`、`crates/app-api/tests/state_view.rs`、`apps/studio/src/state/client.ts`（含测试）、新建 `apps/studio/src/views/groupEntities.tsx`、`apps/studio/src/map/{MaterialPanel,LocationInterior}.tsx` 与其测试、`apps/studio/src/{state,map}/*.css`、`packages/contracts/src/generated/bindings.ts`。

**Forbidden**：`crates/world-sim/**`（仿真不动）、`assets/content/**`、schema、`baseline.json`。

## 4. 约束

1. `group_code` 必须与同名分组行使用的键一致，否则展开会是空列表。
2. 分组行仍然只出现在地点行与顶层，实体行进既有 `entities` 段。
3. 展开控件必须是可聚焦的原生按钮，不能是可点击的 `div`。
4. 物质层严格校验失败要抛出可读错误，不能静默显示空表。
5. 零重钉：schema 19、冲突集 887、kernel-vectors 与 world-golden 零 diff、导出类型数不变。

## 5. 行为提取

| 接口 | 变化 |
| --- | --- |
| `MaterialEntityRow` | 追加 `group_code` |
| `assertLayerBody` | material 层额外调 `assertMaterialRows` |
| `EntityHistoryPanel` / `onPick` | 分组展开后点个体复用同一条履历入口 |

## 6. 验收命令

- `cargo test -p app-api --test state_view`（24 passed）
- `pnpm -C apps/studio exec vitest run src/state src/map src/views`
- `pnpm -C apps/studio exec tsc --noEmit`
- `python tools/dev/ui-class-check.py`
- 四条仓库门禁

## 7. 交付物

1. `group_code` 后端字段与期望测试
2. 前端行字段表与 `assertMaterialRows`
3. `GroupEntities` 组件与两处面板接线
4. 契约生成物更新
5. 本条契约与本单 verification

## 8. 风险与回滚点

- 风险：分组码对上了但文案（`label`）与分组行不一致，展开后名字对不上号；靠单测里逐码比对缓解。
- 风险：物质层严格校验会把宿主漏字段变成整页报错，比静默显示空表更吵但更诚实。
- 回滚点：`03985d55eb6bba5f7888e261b9c2b50a4738c865`。