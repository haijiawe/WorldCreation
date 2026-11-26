# JOB-0067 — 审批队列与成长日志有了面板

| 项 | 值 |
| --- | --- |
| 状态 | completed |
| 能力 | CAP-107（人机审批）与 CAP-080（成长日志）保持 `部分`；本 job 只补 UI 入口，不上调 |
| 起始 HEAD | `be1aa15` |
| 回滚点 | `be1aa15` |
| 归属 | 仅 `apps/studio/src/**`（纯 TypeScript/React），零 Rust 改动 |

## 为什么现在做

JOB-0061 给了审批队列三条命令（`approval_submit` / `approval_list` / `approval_decide`）与
`agent.sqlite` 持久化，JOB-0063 给了成长日志命令（`growth_export`）。三条审批命令与
`growth_export` 都已经注册进宿主，**但 `apps/studio/src` 里没有任何 `invoke` 调用**——
后端写完没有人按的按钮。这正是 `docs/11` §3.2「后端写完没人调用」那一类。

## 不变量（违反即回滚）

1. **入队不是批准。** 任何显示 `pending` 的行都必须同时显示「未被授予」，且 CSS 里
   只有 `approved` 才拿强调色。传输层也要拒绝：提交得到非 `pending` 的答案是错误，
   提交批准得到 `deny` 的答案也是错误。
2. **「队列是空的」与「读不出来」必须是两个互斥的分支**，各自有钉住测试，
   且任一测试在两者被合并时都会红。不许用「空的」兜住一次失败的读。
3. **不给宿主没记的东西编造字段。** `ApprovalSubmitRequest` 里**没有**申请人字段，
   `ApprovalRequestDto` 里**没有**操作员 id——面板不得凭空显示一个名字。
4. **「0 条记录」不等于「没有叙事库」。** 成长面板要区分 `no_store` / `empty_store` /
   `nothing_to_write` 三态，并各自有测试。
5. **契约类型从 `packages/contracts` 的生成物导入**，不手写线型。
6. **不伪造数字。** 分页截断要说出被藏了多少条；`total`/`pending`/`audit_total`
   不得随 `limit` 变化（它们是从行重算的）。
7. **不声称训练。** 成长导出是写文件，不是训练，也不是推进 tick；面板不得暗示推进。

## 明确的取舍

- **审批队列是独立页面（第 4 个导航项），不是世界面板里的一块。** 理由：
  `approval_list` 不接 `world_id`，行存在 `<data_dir>/agent/agent.sqlite` 里、
  比任何存档活得长，而一个正在等人放行的请求在**没有选中世界**时也必须可达。
  放进世界面板会让一个进程级的队列在没有世界的界面上不可达。
- **成长日志放在世界面板里**（传输面板之后）：它读那个世界的叙述行、写那个世界的目录，
  与世界导出是同一类「把这个世界写成文件」的动作。
- 面板保持依赖注入缝（`ApprovalClient` / `GrowthClient` + stub 实现），
  桩**抛错而不是编造**回执。

## 验收命令

```
pnpm -C apps/studio exec tsc --noEmit
pnpm -C apps/studio exec vitest run
just verify
```

## 本 job 不做什么

- 不改任何 Rust：不加字段、不加命令、不加 `details.reason`。
- 不做真实的 Tauri 端到端（本机无运行中的窗口；这是 `docs/11` 的「不派发」项）。
- 不实现审批的过期（`expire_due` 在 Rust 侧还没有命令）。
- 不把角色卡导入/导出接进世界传输面板（属另一条流程）。
