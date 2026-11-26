# JOB-0074 —— 右侧常驻的 Agent 栏

| 项目 | 内容 |
| --- | --- |
| Job | JOB-0074 |
| 状态 | completed |
| 能力 | CAP-080 仍为 partial（本 job 补的是 UI 缺口，不是能力闭环） |
| 归属 | `apps/studio`（纯前端） |
| 起始提交 | `30de944` |
| 回滚点 | `30de944` —— 前端改动全部在 `apps/studio/src` 下，回滚不影响任何 Rust 侧契约 |

## 1. 背景与目的

用户 m21278 的原话是「前端UI没有做好其实，也没有计划做各种UI场景，还少了个agent窗口呢，右边固定agent窗口吧」。
在此之前，审批队列只活在「审批队列」页签里，切到世界页就看不见了：队列既不绑世界、也不绑页签，
用户在别处操作时无从知道有没有待裁决的请求。

这个 job 只做一件事：把「Agent 现在是什么状态、有几条待裁决」变成常驻可见、可就地裁决的一栏。

## 2. 拥有的路径

```
apps/studio/src/agent/AgentDock.tsx        新增
apps/studio/src/agent/AgentDock.test.tsx   新增
apps/studio/src/App.tsx                    接线（挂载点）
apps/studio/src/App.test.tsx               既有测试补替身
apps/studio/src/styles.css                 布局与栏样式
```

## 3. 禁止

- 不得为这一栏新增任何宿主命令。栏只调用已经注册的 `approval_submit` / `approval_list` / `approval_decide` / `ai_status` / `set_ai_enabled`。
- 不得伪造聊天或「正在思考」。`agent-runtime` 里没有任何模型回路，写出一个假的对话框等于给用户一个骗人的界面。
- 不得改 `packages/contracts` 的生成物，也不得手写 DTO：类型只从 `packages/contracts` 与 `apps/studio/src/*/client.ts` 取。
- 不得放宽 `App.test.tsx` 里既有的 `expect(invokeMock).not.toHaveBeenCalled()` 断言来换取绿灯。

## 4. 不可违反的不变量

1. **常驻**：栏挂在页面三元之外，切换页签不得卸载它（否则队列状态每次都从头读一遍）。
2. **只报事实**：栏里出现的每个数字都来自一次真实 IPC 读；读失败要显示原因词，不能显示 0。
3. **「空队列」与「读不出来」必须长得不一样**（`agent-dock-queue-empty` 与 `agent-dock-error` 两个 testid 不可合并）。
4. **驳回必须带闭集原因**，批准不得携带原因字段。
5. **写动作失败要显示 `details.reason`**，不是只显示一句「失败」。
6. **不轮询**：挂载读一次、每个写动作后重读、用户点刷新再读；定时器是 flake 工厂。
7. **不越权**：入队的回执只能说「已入队」，不能说「已批准」——队列授权 ≠ 放行。

## 5. 冻结项

- 撤销/审批的 ErrorCode 仍是十元闭集，本 job 不新增。
- `DOCK_PENDING_ROWS = 3`、`ApprovalClient` 接口签名、`ApprovalsSubmitForm` 的受控 props 均不改。
- Rust 侧一行不动。

## 6. 验收命令

```
pnpm -C apps/studio exec tsc --noEmit
pnpm -C apps/studio exec vitest run
pnpm -C apps/studio build
cargo test --manifest-path apps/studio/src-tauri/Cargo.toml
just verify
```

## 7. 不属于本 job

- 真正的 agent 对话（宿主没有该命令，`agent-runtime` 没有模型回路）。
- 审批过期（`expire_due` 没有对应命令）。
- 世界推进（`advance` 尚未上 IPC，世界只能读）。
- 既有英文注释的中文转换（需单开 job 分批）。
