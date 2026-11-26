# JOB-0115 验收记录：保存时发现「打开之后被别处改过」

## 1. 交付身份

| 项目 | 值 |
| --- | --- |
| 工单 | JOB-0115 |
| 实现提交 | `b4340ea7193ef08a365718dcba9e7bcce415f20b` |
| 绑定提交 | 本文件所在提交 |
| 回滚点 | JOB-0114 的实现提交（见该目录 verification） |
| 作者 | 子代理 impl-conflict 落码，主理人复核与写记录 |

## 2. 交付物（7 个文件，+323 / −21）

| 文件 | 改动 |
| --- | --- |
| `crates/app-api/src/content/mod.rs` | 新原因码常量 `REASON_CONTENT_PACK_FILE_CHANGED_SINCE_OPEN` |
| `crates/app-api/src/content/documents.rs` | `write_pack_file` 加 `expected_sha256`；冲突检查；5 处旧调用点补 `None`；2 条新单测 |
| `apps/studio/src-tauri/src/lib.rs` | 命令加 `expected_sha256: Option<String>` + 透传 + 冻结断言同步 |
| `apps/studio/src/content/client.ts` | 第 16 个原因码、`WritePackFileInput.expectedSha256`、按需附 `expected_sha256` |
| `apps/studio/src/content/ContentPacksPanel.tsx` | 保存带 `editing.sha256`；冲突时 `stale: true` 并渲染「重新读取」 |
| `apps/studio/src/content/client.test.ts` | 改 1 条、加 1 条 |
| `apps/studio/src/content/ContentPacksPanel.test.tsx` | 原因码循环 15 → 16、保存断言带摘要、新增冲突用例 |

## 3. 接口

| 项 | 值 |
| --- | --- |
| Rust | `write_pack_file(data_dir, pack_id, path, content, expected_sha256: Option<&str>, correlation_id)` |
| 宿主 | `write_content_pack_file { pack_id, path, content, expected_sha256: Option<String> }` |
| TypeScript | `WritePackFileInput.expectedSha256?: string \| null` |
| 新原因码 | `pack-file-changed-since-open` |
| 冲突 details | `reason`、`pack_id`、`path`、`expected_sha256`、`actual_sha256` |

空串等同没给：避免上层把「不知道」发成一个永远对不上的摘要，否则谁都存不了。

## 4. 单测

| 位置 | 测试 | 断言 |
| --- | --- | --- |
| `documents.rs` | `writing_with_the_matching_digest_still_succeeds` | 摘要对得上照写；`file.sha256 == sha256_hex(提交字节)` 且盘上字节等于提交字节 |
| `documents.rs` | `writing_with_the_digest_from_open_is_rejected_after_someone_else_edits` | 读原文取摘要 → 用 `std::fs::write` 模拟别处改动 → 用旧摘要保存 → 断言原因码、消息含路径与「打开之后」、details 四字段、盘上仍是别处写的字节 |
| `client.test.ts` | 不给摘要时只带三个键 | 后写覆盖路径不发送多余键 |
| `client.test.ts` | 带了摘要就多一个 `expected_sha256`；空串当没给 | 参数形状 |
| `ContentPacksPanel.test.tsx` | 十六个原因码都有中文说法 | 15 → 16 |
| `ContentPacksPanel.test.tsx` | 打开后别处改过：保存整次取消、草稿留着 | 行内提示；草稿保留；点重读后 `readFile` 2 次、输入框变 `{"v":2}`、`editor-sha256` 由 DIGEST_B 变 DIGEST_A、问题框消失 |

## 5. 零重钉

| 金样 | 结果 |
| --- | --- |
| `kernel-vectors` | 8 passed（未动） |
| `world-golden` | 14 passed（未动） |
| `SchemaVersion` | 仍 17（本单不改 schema） |
| 内容包摘要 | 不变（`assets/content/**` 未动） |
| 冲突表 / 系统数 | 仍 767 / 47 |
- 未新增导出 DTO 类型，因此没有动 `contracts-gen` 与冻结名单；contracts vitest 仍 29 passed 即证。

## 6. 门禁


四条门禁全部 exit 0（与 JOB-0114 同树合跑——工作区只有一份树，两单的改动同时在）：

| 门禁 | 结果 |
| --- | --- |
| `just verify` | exit 0：**189 段 / 3,644 passed / 0 failed / 9 ignored**；contracts 29、studio 83 文件 / 1,236、python 689 in 19.39s、ui-class 909 css / 788 jsx、kernel-vectors 4,086 B / 50 向量、world-golden 234 向量 / 33 世界 |
| `just test-population` | exit 0：**9 段 / 21 passed**（baseline 45.51 + budget 29.86 + coverage 0.82 + migration 10.73 + money 1.51 + movement 1.48 + 其余 0.00） |
| `just test-replay` | exit 0：**16 + 4** |
| `just test-e2e-rebuild` | exit 0：`E2E SMOKE: PASS exe=studio-host.exe ready_in=0.66s freshness=ok exit=0` |

日志：`.tmp/verify-0114.log`、`.tmp/pop-0114.log`、`.tmp/replay-0114.log`、`.tmp/e2e-0114.log`。

## 7. 推断

- 推断：冲突检查放在拿到 `entries` 之后，能保证「检查通过才可能写盘」；没有对「检查通过但写盘失败」单独构造注入实验（那条路径由 JOB-0113 的落盘守卫兜）。
- 推断：前端只有一条保存路径，因此不会漏带摘要；如果将来加「批量保存」，需要重新审这条。

## 8. 未验证

- 没在真实 Tauri 窗口里点过冲突流程（面板单测用 mock client）。
- 没测两个窗口同时打开同一份文档的真实竞争（时间窗口很小，难以稳定复现）。
- 没测第三方编辑器「写一半」时读到不完整 JSON 的行为。

## 9. 偏差

| 项 | 现状 | 影响 |
| --- | --- | --- |
| 冲突只拒绝不合并 | 没有三方合并、没有「另存为副本」 | 用户需要自己把草稿粘回去（草稿不会丢） |
| 不给摘要仍可覆盖 | 兼容路径保留 | 脚本批量导入仍可能覆盖，这是刻意的 |
| 摘要来自「打开时」，不是「上次保存时」 | 保存成功后会刷新摘要 | 连续保存两轮需要每轮都用最新摘要，面板已这样做 |

## 10. 风险

- 前端若忘记带摘要就悄然退回旧行为（后写覆盖）。编译器管不到 TS 的可选字段，只能靠单测。
- 冲突详情里带上 `actual_sha256` 会让响应稍大，但它对排查很值。

## 11. 复核入口

```
cargo test -p app-api --lib content::documents
cargo test -p app-api --lib content::
pnpm -C apps/studio exec vitest run src/content
pnpm -C packages/contracts exec vitest run
pnpm -C apps/studio exec tsc --noEmit
```

## 12. 绑定

- 实现提交：`b4340ea7193ef08a365718dcba9e7bcce415f20b`（「JOB-0115：改文件之前先说一声「有人动过吗」」）。
- 绑定提交：本文件所在提交。
- 回滚：`git revert` 实现提交即可，零仿真影响、无需重钉任何金样。
- 一句话结论：改文件不再会不告诉人就覆盖别人的修改，而且拒绝时盘上一字节不动。
