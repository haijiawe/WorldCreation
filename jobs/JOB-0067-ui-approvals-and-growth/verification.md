# JOB-0067 — verification

| 判定 | completed（两个面板接通，前端门禁全绿；无真实窗口，故为 UI 层可验证的全部） |
| --- | --- |
| 起始 HEAD | `be1aa15` |
| 落地提交 | ``233598c`` |
| 规模 | 28 个文件，+4,320 / −19 |

## 1. 文件

### 1.1 新建（17 个，全部在 `apps/studio/src/{approvals,growth}`）

| 文件 | 字节 | 行 | 测试数 |
| --- | ---: | ---: | ---: |
| `approvals/client.ts` | 27,290 | 709 | — |
| `approvals/errors.ts` | 14,435 | 306 | — |
| `approvals/ApprovalsPanel.tsx` | 19,931 | 532 | — |
| `approvals/ApprovalsSubmitForm.tsx` | 4,893 | 154 | — |
| `approvals/ApprovalsError.tsx` | 2,882 | 69 | — |
| `approvals/ApprovalsPage.tsx` | 1,716 | 39 | — |
| `approvals/copy.ts` | 2,421 | 60 | — |
| `approvals/fixtures.ts` | 3,378 | 99 | — |
| `approvals/client.test.ts` | 7,642 | 223 | 13 |
| `approvals/errors.test.ts` | 5,437 | 132 | 9 |
| `approvals/ApprovalsPanel.test.tsx` | 15,107 | 383 | 16 |
| `growth/client.ts` | 10,978 | 286 | — |
| `growth/errors.ts` | 7,776 | 196 | — |
| `growth/GrowthPanel.tsx` | 12,127 | 335 | — |
| `growth/fixtures.ts` | 2,289 | 60 | — |
| `growth/client.test.ts` | 4,321 | 112 | 7 |
| `growth/GrowthPanel.test.tsx` | 9,004 | 199 | 10 |

### 1.2 改动（4 个）

| 文件 | 改动 |
| --- | --- |
| `apps/studio/src/App.tsx` | 第 4 个导航项「审批队列」、`StudioPage` 加 `'approvals'`、`approvalsClient?` 注入点 |
| `apps/studio/src/App.test.tsx` | +1 测试（共 13） |
| `apps/studio/src/pages/WorldPage.tsx` | `growthClient?` 注入点 + 传输面板之后挂 `GrowthPanel` |
| `apps/studio/src/pages/WorldPage.test.tsx` | +1 测试（共 34）、`renderWorld` 助手加 `growthClient?` |
| `apps/studio/src/styles.css` | `approvals__*` / `growth__*` 两个块（约 145 行） |

## 2. 线型与调用形状

命令全部 `rename_all = "snake_case"`；`request` 是结构体参数，因此**嵌套**传递而不是摊平：

```
invoke('approval_submit', { request: { tool, granted_at, expires_at, scope, note } })
invoke('approval_list',   { limit })
invoke('approval_decide', { request: { id, decision, at } })
invoke('approval_decide', { request: { id, decision: 'deny', at, reason } })
invoke('growth_export',   { world_id })
invoke('growth_export',   {})
```

`reason` 在批准时**省略而不是传 `null`**（宿主对批准拒绝 reason）；
`world_id` 在无世界时**省略键而不是传 `null`**（`Option<String>` 会把存在但为空读成一个真实 id）；
`limit` **总是显式给出**（省略等于沉默地采用宿主的 200，会让页大小的选择器变成谎话）。

## 3. 行为证据（择要）

- **入队不是批准**：`data-granted="false"` 落在 pending 行上，并有一条
  `approvals-row-N-not-granted` 文案；回执明写「入队不是批准」。CSS 里只有
  `[data-state='approved']` 拿强调边，pending 行是**最安静**的那一行。
- **拒绝不读成允许**：拒绝后回执说「这条请求不会被执行」并带上拒绝词。
- **空 ≠ 读不出来**：`approvals-empty` 与 `approvals-error` 是两个互斥分支，
  两个测试互相断言对方不存在。
- **成长四态**：`written` / `empty_store` / `nothing_to_write` / `no_store`，
  `no_store` 的 `reason` 是 `narrative-store-missing`，文案明说「不是导出失败」。
- **数字不伪造**：`total`/`pending`/`audit_total` 在 `limit` 变化时不动；
  备注按 **UTF-8 字节**计数并在 512 字节上限前警告；截断时说出被藏了多少行。
- **不声称训练**：挂载时零 `invoke`（有测试断言 spy 未被调用），面板常驻一行
  「不是训练 / 不推进 tick」。

## 4. 门禁

```
pnpm -C apps/studio exec tsc --noEmit        exit 0
pnpm -C apps/studio exec vitest run          36 files / 485 passed（改前 31 / 428）
just verify                                  exit 0
```

## 5. 偏差

1. **`client.ts` 709 行，超过仓库的 600 行约定。** 它是仿 `cards/client.ts`（793 行）写的
   单一线型镜像：命令名、冻结词表、请求构造、严格解码器都在一处，改 `approval.rs`
   只落一个文件。真要拆，切口是 `vocabulary.ts` + `decode.ts`，本次没做。
2. **审批面板没有真实窗口验证**：本机无运行中的 Tauri 窗口，`styles.css` 只经类名一致性与
   编译校验，pending-vs-approved 的视觉主张由 `data-*` 属性与其选择器证明，不是截图。
3. **申请人/操作员字段不存在**：DTO 里没有，面板不编。表单把唯一自由文本通道标成
   「请求说明 / 申请人」并明说这是裁决者能看到的全部。

## 6. 未验证

- 真实宿主背后的行为（全部对着 stub 测；stub 复用同一套校验，但没有一句 sqlite 真相）。
- 审批过期（Rust 侧无 `expire_due` 命令）。
- 窗口尺寸/主题下的实际排版。
- 真实 `agent.sqlite` 在并发提交下的表现。

## 7. 结论

三条审批命令与 `growth_export` 现在都有调用者，且「入队 ≠ 放行」「空 ≠ 读不出来」
这两条最容易在 UI 上被抹平的语义，各自有会在被抹平时变红的测试。
CAP-107 与 CAP-080 的状态**不上调**：面板存在不等于审批链端到端可用——
真实模型 turn、过期与并发仍缺。
