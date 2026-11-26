# JOB-0115 契约：保存时发现「打开之后被别处改过」

## 1. 身份

- 工单：JOB-0115（补 JOB-0113 留的三个缺口里最危险的一个：静默覆盖）。
- 触发：`docs/11` §26.2 写着「打开编辑区时不记录 sha256，保存时也不比对：如果同一份文档在外部编辑器里改过、或者另一个窗口也开着，后保存的会静默覆盖先保存的」。改文件不告诉人就覆盖，是数据丢失级的问题，不是体验问题。
- 回滚点：JOB-0114 的实现提交（待填）。

## 2. 目标

- **A 带版本保存。** 写入口接受可选的「打开时的 sha256」；给了就必须与盘上当前摘要一致，否则拒绝。
- **B 拒绝时盘上一字节不动。** 冲突检查放在任何写盘动作之前。
- **C 不给摘要仍可保存。** 维持「后写覆盖」，供脚本与批量导入使用；这是兼容路径，不是默认路径。
- **D 空串等同没给。** 避免上层把「不知道」发成一个永远对不上的摘要，那会让谁都存不了。
- **E 界面能恢复。** 收到冲突时保留草稿、显示提示，并给「重新读取」把文本与摘要一起刷新。

## 3. 范围与所有权

### Owned

- `crates/app-api/src/content/documents.rs`：`write_pack_file` 加 `expected_sha256: Option<&str>`。
- `crates/app-api/src/content/mod.rs`：新原因码 `REASON_CONTENT_PACK_FILE_CHANGED_SINCE_OPEN`。
- `apps/studio/src-tauri/src/lib.rs`：命令加 `expected_sha256: Option<String>` 并透传。
- `apps/studio/src/content/{client.ts,ContentPacksPanel.tsx}` 与两份测试：第 16 个原因码、`WritePackFileInput.expectedSha256`、冲突提示与「重新读取」。

### Forbidden

- 不动 `crates/world-sim/**`、`crates/world-content/**`、`assets/content/**`、`tests/`、`docs/`、`jobs/`。
- 不升 schema、不新增导出 DTO 类型（因此不动 contracts-gen 与冻结名单）。
- 不做「三方合并」或「另存为副本」：冲突只拒绝，恢复靠重新读取。

## 4. 输入与约束

- 参数：`expected_sha256: Option<&str>`（Rust）、`Option<String>`（Tauri）、`expectedSha256?: string | null`（TS）。
- 原因码：`pack-file-changed-since-open`。
- 冲突响应的 `details` 四个字段：`reason`、`pack_id`、`path`、`expected_sha256`、`actual_sha256`。
- 检查位置：拿到 `entries` 之后，体积/JSON/落盘之前。
- 确定性：不涉及抽签，纯字符串比对。

## 5. 行为提取

| 情形 | 旧行为 | 新行为 |
| --- | --- | --- |
| 不给摘要 | 直接写 | 直接写（不变） |
| 给的摘要与盘上一致 | 不检查 | 写，并回读返回新摘要 |
| 给的摘要是空串 | — | 当作没给 |
| 给的摘要与盘上不一致 | 静默覆盖 | 报 `pack-file-changed-since-open`，盘上一字节不动 |
| 界面收到冲突 | — | 保留草稿、行内提示、给「重新读取」 |

## 6. 验收命令

```
cargo test -p app-api --lib content::documents
pnpm -C apps/studio exec vitest run src/content
pnpm -C packages/contracts exec vitest run
pnpm -C apps/studio exec tsc --noEmit
just verify
```

## 7. 交付物

- 后端 3 个文件、宿主 1 个、前端 4 个（含两份测试）。
- 后端新增 2 条单测、前端改 1 加 1、面板原因码循环 15 → 16 并新增冲突用例。
- 本目录 `contract.md` 与 `verification.md`。

## 8. 风险与回滚

- 风险：旧调用点忘记补 `Option` 参数会编译失败（已由编译器兜住，5 处调用点全部显式写 `None`）。
- 风险：前端忘记带摘要会悄悄退回「后写覆盖」。缓解：`WritePackFileInput` 的字段是显式的，面板保存路径只有一处。
- 回滚：`git revert` 实现提交即可，零仿真影响，不需要重钉任何金样。
