# JOB-0084 验收记录：审批面板分块、删重复按钮、四页间距归阶

| 项 | 值 |
| --- | --- |
| 提交 | fb89631 |
| 规模 | 15 个文件，+427 / −153（15 files changed, 427 insertions(+), 153 deletions(-)） |
| 起始 HEAD | ec85141 |
| 回滚点 | ec85141 |
| 环境 | Windows，Node 24.21.0，Vite 8.3.8，Vitest，Edge headless（CDP 截图） |

## 1 结果

审批面板从「一屏连排」拆成四块，读失败时不再出现两颗同名按钮，四份页面样式表的间距收进现有台阶。studio 的 tsc / vitest / ui-class-check 三条命令全绿；Rust 侧一行未改，cargo 门禁未运行（理由见 §7 第 6 条）。

## 2 变更清单

| 文件 | 改动 |
| --- | --- |
| apps/studio/src/approvals/ApprovalsPanel.tsx | 四块骨架：`approvals-block-read`（h2 读取与分页 + 每页条数 + 重新读取队列 + 总量 + loading + 读失败错误卡）、`approvals-block-decide`（h2 裁决 + `approvals-decide-params` + 队列/审计两区，仅 ready 时渲染）、表单块；错误态下不渲染工具栏的重读按钮 |
| apps/studio/src/approvals/ApprovalsFilters.tsx | 加 `apx__block` 与 h2 `.apx__block-title`「筛选」；去掉 dashed 边框盒子 |
| apps/studio/src/approvals/ApprovalsSubmitForm.tsx | h3 加 `.apx__block-title`，沿用 `.approvals__form` 自带的上边框（不叠第二层线） |
| apps/studio/src/approvals/approvals.css | 新增 `.apx__block`（flex column、gap 10、padding-top 14、border-top 1px soft）与 `.apx__block-title`（muted、--text-2xs、600、letter-spacing .12em）；`.apx__toolbar`/`.apx__params` 去掉各自的盒子边框与内衬（它们已经是块的一部分） |
| apps/studio/src/approvals/ApprovalsPage.test.tsx | :34 断言改为「没有 h2 叫『审批队列』」；新增「分块」两条：六个标题按前缀存在 + compareDocumentPosition 钉顺序；读失败时无参数表 |
| apps/studio/src/universe/universe.css | 11 行间距归阶 |
| apps/studio/src/views/layers.css | 10 行间距归阶 |
| apps/studio/src/narrative/narrative.css | 9 行间距归阶 |
| apps/studio/src/ai/ai.css | 6 行间距归阶 |
| apps/studio/src/styles.css | :1668 `padding: var(--space-3) var(--space-3) var(--space-3)` 折叠成单值 |

## 3 实测证据

### 3.1 类型检查

```
$ cd apps/studio && npx tsc --noEmit -p tsconfig.json
TSC EXIT=0
```

（本批中途红过一次：用文本切片搬「裁决」块时先把参数块的 `</section>` 切掉、又把内部 ready 三元表达式单独留下，导致 JSX 嵌套错乱。改完重跑为 0。）

### 3.2 单元测试

```
$ cd apps/studio && npx vitest run --reporter=dot
Tests  986 passed (986)
Duration  12.11s
```

JOB-0083 收口时为 984 条，本批 +2（分块顺序、读失败无参数表）。

### 3.3 UI 类卫生

```
$ python tools/dev/ui-class-check.py
ui-class-check: OK (692 css classes, 583 jsx tokens, 0 orphans, 0 dead blocks)
EXIT=0
```

JOB-0083 为 690 / 581，本批 +2 类 / +2 token（`.apx__block`、`.apx__block-title`）。

### 3.4 截图（CDP，vite dev 127.0.0.1:5199）

- `.tmp/preview/v12-approvals-light.png`（120,799 B，1440×900）
- `.tmp/preview/v12-approvals-dark.png`（119,572 B）
- `.tmp/preview/v12-media-light.png`（126,602 B）

观察：亮暗两套皮肤下审批页都读成「规则段 → 读取与分页（含错误卡）→ 筛选」；块标题是静音小字，不与 h1 争第一眼；错误态下「裁决」块整块不出现。

### 3.5 间距归阶的实测行数

```
src/universe/universe.css: 11 行
src/views/layers.css: 10 行
src/narrative/narrative.css: 9 行
src/ai/ai.css: 6 行
```

重复令牌对（`var(--space-3) var(--space-3)`）折叠 3 处：universe.css:261、layers.css:198、narrative.css:60；另有 styles.css:1668 的三连折叠。

## 4 行为覆盖

| 行为 | 覆盖方式 |
| --- | --- |
| 四块存在且顺序为 读 → 筛 → 决（参数）→ 队列 → 表单 | ApprovalsPage.test.tsx「分块」第 1 条，compareDocumentPosition 逐对断言 |
| 读失败时「裁决」块整块不渲染 | 「分块」第 2 条断言 `approvals-decide-params` 为 null |
| 页面只有一个「审批队列」标题 | :34 改后的断言（没有 h2 叫审批队列 + 四字只出现一次） |
| 面板单独使用时仍自带 h2（titled 默认 true） | :42 原用例保留 |
| 错误态只有一颗重读按钮 | 人工截图核对 + :93 断言错误卡在 read 块内 |

## 5 确定性和恢复

- 改动纯前端样式与 JSX 结构，无新增依赖、无随机、无时间依赖。
- 回滚点 ec85141：`git reset --hard ec85141` 即可回到分块之前。
- 间距只换令牌不换数值档（14→space-3 会落到 12px，见 §6），渲染结果在 2px 内变化。

## 6 偏差

1. 间距归阶把 14px 落到 `--space-3`（12px）：layers.css:198 `padding: 12px 14px` → `var(--space-3)`。这是刻意的，台阶上没有 14px 档，JOB-0083 已用同一约定处理 world.css。
2. narrative.css:36 的 `padding: 4px 6px` 只把 4px 换成 `var(--space-1)`，6px 保留原值——6px 不在台阶上，硬改成 4 或 8 都是另一种「散写」。
3. 自造缺陷并已修：第一次收敛脚本合并 `margin: 10px 0 0` 这类值时把 `var()` 写丢，universe.css 与 layers.css 各出现一处 `margin: --space-3 0 0;`；已改回并用 grep 复查「不在 `var()` 里的 `--space-N`」为 0 处。
4. 原断言 `queryAllByRole('heading', { level: 2 })` 长度为 0 被块标题打破：改写为「没有 h2 叫『审批队列』」。这不是改弱——原来钉的是「页面别重复标题」，不是「页面不许有 h2」。

## 7 未验证与风险

1. **同一张审批表单有两个入口**：`agent/AgentDock.tsx:486` 与审批页都挂 `ApprovalsSubmitForm`，两份独立草稿。窄栏里填一半、切到审批页看不到。本批未改（属 IA 决策，需要先定「谁是唯一入口」）。
2. 星图页暗色未真正复核：`v12-universe-dark.png` 的 probe 打印 `theme=light`，说明那次截图实际截到亮色。
3. 只剩 1000px 窄宽未重截；本批只截了 1440×900。
4. 没有 `studio-host.exe`，真实 Tauri 宿主下的审批交互（键盘 j/k 裁决、真实队列）未跑；截图里的队列与参数表都是真实宿主缺失时的错误态。
5. `src/transfer/transfer.css:17` 的 22px、`:140` 的 7px 未归阶（不在本批作用域）。
6. Rust 门禁未运行：本批 `.rs` 一行未改，cargo 全量没有任何输入变化。
7. 块标题用 `--text-2xs` + `.12em`：中文在 12px 下字距拉伸会让「读取与分页」略散，已截图为证可读，但比英文更依赖字重 600。

## 8 安全与性能

- 无网络、无存储、无权限变更；只改 DOM 结构与 CSS。
- 渲染节点数略增（4 个 section + 4 个 h2），无性能影响；vitest 总时长 12.11s 与上一批 10.35s 同量级。
- 错误态少渲染一颗按钮与一张参数表，反而更轻。

## 9 关闭

三条验收命令全绿（tsc 0 / vitest 986 / ui-class-check 692·583·0·0），截图证据在 `.tmp/preview/v12-*`，偏差与风险已逐条记录。本 job 关闭。
