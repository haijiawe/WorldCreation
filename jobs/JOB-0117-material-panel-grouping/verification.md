# JOB-0117 地点面板按地点分组 + 窄屏密度：验收记录

## 1. 交付物

| 项 | 文件 | 说明 |
| --- | --- | --- |
| 地点行分组 | `crates/app-api/src/state_view/material.rs` | `LocationMaterialRow` 追加 `structure_groups` / `field_groups` / `herd_groups` |
| 三份 helper | 同上 | `structure_rows` / `field_rows` / `herd_rows`，地点行与顶层共用 |
| 孤儿口径 | 同上 | 地点行 `remove(&location.id)`，孤儿仍进顶层与合计 |
| 地点面板 | `apps/studio/src/map/LocationInterior.tsx` | 三块改读 `materialRow` 行内分组，标题去掉「（全世界）」 |
| 物质页 | `apps/studio/src/state/material/MaterialPanel.tsx` | 地点行新增「本地点分组」列 + `localGroupsText` |
| 窄屏 | `apps/studio/src/state/state.css`、`apps/studio/src/map/map.css` | `@media (max-width: 900px)` 各一处 |
| 契约 | `packages/contracts/src/generated/bindings.ts` | 重生成 +15 行，未新增导出类型 |
| 测试 | `crates/app-api/tests/state_view.rs` | 23 passed（含分组断言） |

## 2. 口径

1. 三份分组只统计本地点，按 code 升序（`structure` 按 work、`field` 按 crop、`herd` 按 breed）。
2. 地点行只对该地点真实存在的记录出行；孤儿记录（指向不存在地点）不进任何地点行。
3. 但孤儿仍进顶层明细与十三个合计——所以「地点行相加」不等于「合计」，这是刻意的（否则合计会随地点消失而缩水）。
4. 复用既有行类型，没有新增导出 DTO，所以 `FROZEN_EXPORTED_TYPES` 一行没动。

## 3. 单测

后端 `cargo test -p app-api --test state_view` 23 passed：新增的地点分组断言覆盖「只看本地点」「按 code 升序」「孤儿不进行但进合计」。前端 studio vitest 83 文件 / 1,239 条全绿，其中 `MaterialPanel.test.tsx` 与 `LocationInterior.test.tsx` 覆盖分组文案与空态。

## 4. 零重钉

| 金样 | 值 | 变化 |
| --- | --- | --- |
| 冲突表 | 767 | 未动 |
| 注册表 | 47 | 未动 |
| schema | 19 | 未动（本单不碰状态） |
| 物化哈希 | d8688a06… | 未动 |
| kernel-vectors | 4,086 B / 50 | 未动 |
| world-golden | 234 / 33 | 零 diff |
| 导出类型 | 108 | 未动，contracts 仍 29 passed |
| 六组基线 | — | 未动 |

## 5. 四条门禁

| 门禁 | 结果 |
| --- | --- |
| `just verify` | exit 0：189 段 / 3,652 passed / 0 failed / 9 ignored；contracts 29、studio 83 文件 / 1,239 条、python 689 in 20.83s、ui-class 909 css / 788 jsx（0 orphans / 0 dead）、kernel-vectors 4,086 B / 50 向量零 diff、world-golden 234 向量 / 33 世界零 diff |
| `just test-population` | exit 0：9 段 / 21 passed（baseline 28.95 s、budget 19.44 s、coverage 0.80 s、migration 7.89 s、money 1.39 s、movement 1.39 s） |
| `just test-replay` | exit 0 |
| `just test-e2e-rebuild` | exit 0 |

第一次 `just verify` 倒在 `cargo fmt --check`（新增的出发校验测试有三处该折的行），`cargo fmt --all` 后重跑即绿。

## 6. 推断、未验证与偏差

**推断**：

1. 「窄屏不会隐藏计数」——只按 CSS 读出来的，没有真实视口截图。
2. 行内字段缺失时界面显示「宿主没有提供本地点分组」——由 `assertLayerBody` 的浅校验推出来。

**未验证**：

1. 真实 WebView 在 900px 以下逐像素表现（docs/11 §29.1）。
2. 地点很多（几百个）时行内分组的内存与渲染开销。
3. 宿主漏给行内分组时前端的实际表现（没有专门的坏数据测试）。

**偏差**：

1. 窄屏只按 CSS 推过，没在真实视口看过（§29.1）。
2. 行内字段不参与前端解码校验（§29.2）。
3. 分组只到种类不到个体（§29.3）。

## 7. 复核入口

- `cargo test -p app-api --test state_view`
- `pnpm -C apps/studio exec vitest run src/state/material src/map`
- `pnpm -C apps/studio exec tsc --noEmit`
- `python tools/dev/ui-class-check.py`

## 8. 绑定

实现提交：`417f8db8a977d452f879e369fb2e89393e26905b`

绑定提交：本文件所在的那一笔。回滚点 `3270dd49fa013e7f94717ded7d45599ee1472a30`。
