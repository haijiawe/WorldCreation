# JOB-0079 契约：界面信息架构重构与视觉打磨

## 判定

- 状态：**completed**
- 能力：CAP-080 仍为 **partial**（本轮只改界面，未补 reflection 回合与 quality 判定）
- 回滚点：`b445f0d`（JOB-0078 绑定提交）
- 起始工作树：干净

## 这一批要解决的事

用户的原话是「UI 没有设计好，也没有计划做各种 UI 场景」「现在的 UI 也要打磨」。JOB-0078 把「现状」四层搬上界面之后，问题从「缺面板」变成了「面板堆在一起」：世界页 12 个平铺页签、两套各自的层切换器、首屏看不出世界在发生什么。

由三个单元并行处理，主理人做集成、验收与决断：

| 单元 | 写作用域 | 交付 |
| --- | --- | --- |
| `ui-designer` | `apps/studio/src/theme/**`、`apps/studio/src/styles.css` | 设计令牌与表格/卡片/密度规范、`apps/studio/docs/视觉规范.md` |
| `ux-architect` | `apps/studio/src/pages/**`、`apps/studio/docs/**` | 六分区信息架构、家族切换器、首屏判词、`apps/studio/docs/world-page-ia.md` |
| `ui-visual-auditor` | **只读**，只写 `.tmp/ui-audit/**` | 12 条问题 + 116 张截图 + 可复跑脚本 |

## 不可违反的不变量

1. **界面不许编数据**。后端没给的字段不显示、不推断、不补算。缺能力一律在界面上写明「未接入」。
2. **不许降低既有断言强度**。测试要改只能是行为变了（改断言并说明），不能为了让门禁绿而放宽或删除。
3. **令牌单一来源**是 `apps/studio/src/theme/tokens.css`，全仓只许有一处 `:root`。
4. **每个新类名必须有样式**，或明确判定为语义钩子并在代码里说明。`just lint` 里的 `ui-class-check` 是这条的执行者。
5. **写作用域不重叠**。三个单元各自只碰自己目录；接缝（跨目录的那一行）由主理人写。
6. **页签全部常驻挂载**（切分区只切 `hidden`），所以新增面板必然多一次 `invoke`。测试必须注入替身，不许放宽 `not.toHaveBeenCalled()`。
7. **不许新增 npm 依赖**。
8. **注释与文档一律中文**（用户 2026-11-21 立的规则）。

## 不属于本 job

- 修 `market_system` 的凭空造币（另开一单，会动人口曲线与六臂基线）。
- 把营养级从生成器带到 `SpeciesRecord`（另开一单，要重生成 33 个世界金样）。
- 任何 Rust 侧改动、任何 IPC 契约改动。
- 代号签名（用户明确跳过）。

## 验收命令

```bash
pnpm -C apps/studio exec tsc --noEmit
pnpm -C apps/studio exec vitest run
python tools/dev/ui-class-check.py
pnpm -C apps/studio build
just test-e2e-rebuild
just verify
```

## 回滚

`git revert` 本 job 的两个提交即可回到 `b445f0d`。前端产物（`apps/studio/dist`）不在版本库内，回滚后需重新 `pnpm -C apps/studio build`。
