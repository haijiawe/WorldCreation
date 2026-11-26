# JOB-0084：审批面板分块、删掉重复按钮、把四页间距收进台阶

- 状态：已完成（收口记录见同目录 verification.md）
- 能力判定：不推进能力账本。这是信息架构与版式收敛，不新增、不放宽任何能力
- 起始 HEAD：ec85141
- 回滚点：ec85141

## 本 job 解决的 4 件事

| # | 问题 | 处理 |
| --- | --- | --- |
| 1 | 审批面板一屏混排：规则段、每页条数、重新读取、总量统计、裁决参数、队列、审计、表单连成一片，读者不知道先看哪 | 拆成四块，每块一个静音小标题（h2 .apx__block-title）+ 一条上边框：读取与分页 / 筛选 / 裁决 / 提交一条审批请求 |
| 2 | 裁决参数（tick、驳回理由、三行 hint）排在它所裁决的队列之前；loading / 读失败错误卡夹在参数与队列之间 | 参数与队列同属「裁决」块，参数在下、队列在上不成立，改为块内参数在前也只是局部；关键是整块只在 ready 时渲染，读失败时不再画一张没有行可裁决的参数表；loading 与读失败紧贴「重新读取队列」 |
| 3 | 读失败时同屏出现两颗一模一样的「重新读取队列」按钮（工具栏一颗、错误卡一颗） | 错误态下不再渲染工具栏那颗，只有错误卡自带的重试 |
| 4 | universe / layers / narrative / ai 四份页面样式表里间距散写（10px、12px、14px、8px、4px、18px 混排），与 JOB-0083 收过的 world.css 不一致 | 按 4→space-1 / 8→space-2 / 10·12·14→space-3 / 16·18→space-4 / 20→space-5 / 24→space-6 / 28→space-7 / 32→space-8 归阶；≤6px 的发丝级间距不动；minmax 已在 JOB-0083 改 rem，本批不再动 |

## 不可违反的不变量

1. 四块的分界只靠「静音小标题 + 一条上边框」，不许给块加阴影、加卡片底、加圆角边框（那会变成卡中卡）。
2. 块标题是 <h2 className="apx__block-title">，不是 h1；页面已有 h1「审批队列」与副标题，面板不许再画第二份（titled={false} 语义保留）。
3. 「裁决」块只在 view.status === 'ready' 时渲染：没有行可裁决时不许画参数表。
4. 读失败的错误卡必须留在「读取与分页」块里，不许搬回页面中间。
5. 间距只许换成现有令牌，不许新增间距档；不许改变 1/2/3/6px 这一级发丝值。
6. 不许改弱任何断言。原 ApprovalsPage.test.tsx:34 断言「页面上 h2 数量为 0」，本批把块标题引入 h2 后改为「没有 h2 叫『审批队列』」+ 保留「审批队列四字只出现一次」，钉的仍是「页面不重复标题」这个意图。
7. 不碰 Rust、不碰投影协议、不碰 Tauri 宿主；不碰 transfer.css（22px / 7px 两处散数留待下批）。
8. 注释与文档中文。

## 不属于本 job

- AgentDock 与审批页同时挂载 ApprovalsSubmitForm 造成的「同一张表单两个入口、两份草稿」（见 verification §7 第 1 条）。
- 星图页暗色外观未真正复核（见 verification §7 第 4 条）。
- transfer.css 的 22px / 7px。
- 状态四页（economy / civilization / geography / state）的散数（本来就没有）。
- 任何 Rust 侧、投影协议侧的事。

## 验收命令

```
cd apps/studio && npx tsc --noEmit -p tsconfig.json
cd apps/studio && npx vitest run --reporter=dot
cd . && python tools/dev/ui-class-check.py
```

## 写作用域

apps/studio/src/approvals/**（只有 .tsx 与 .css）、apps/studio/src/{universe,views,narrative,ai}/*.css、apps/studio/src/styles.css（只折叠一处重复令牌）、jobs/JOB-0084-*/、docs/03、docs/07、README.md。

## 完成定义

三条验收命令全绿；亮暗两套皮肤下审批页截图为证；两份文档与 README 记录；提交后按惯例单独提交一次绑定。
