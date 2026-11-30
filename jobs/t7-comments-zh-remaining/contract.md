# T7 英文注释转中文：剩余 13,282 行（分片并行）

## 1. 身份与状态

- job_id：t7-comments-zh-remaining
- 状态：completed
- owner：lead（派子代理执行分片，lead 统一核验与提交）
- 开始日期：2026-11-27
- 依赖 job / 外部决策：接续 `t5-comments-zh-sim`（world-sim 八个事实层模块）与 T6（app-api 部分模块）；口径沿用 `jobs/comments-zh-board.md`
- 是否可与其他 job 并行：yes；只改注释，不动行为

## 2. 目标

把 `crates/*/src` 与 `apps/*/src` 下剩余的英文注释译为中文，代码行为零变化。

### 非目标

- 不改测试断言消息、数字、needle 字符串、锚点表、ASCII 状态机图与示例代码块。
- 不改任何非注释行；不改 `docs/**`（本批只回填看板与 verification）。

## 3. 范围与所有权

### 扫描结果（本批起点实测，2026-11-27）

| 位置 | 剩余行 | 其中真散文 |
| --- | --- | --- |
| `crates/world-sim` | 7,691 | 6,904 |
| `apps/studio` | 2,884 | 2,765 |
| `crates/app-api` | 943 | 825 |
| `crates/world-gen` | 546 | — |
| `crates/agent-runtime` | 543 | — |
| 其余 10 个小 crate | 166 | — |
| **合计** | **13,282** | **11,844** |

分片计划见 `.tmp/t7-shards.json`：**39 个分片**，每片 ≤1,000 行、≤14 文件（T4b 的教训）。

## 4. 输入与约束

- 必读：`AGENTS.md` §5（注释语言）、`jobs/comments-zh-board.md`（既有译法与保留清单）
- 当前数据/快照版本：`SchemaVersion` 25、`GeneratorVersion` 4（本批不改）
- 不可违反的不变量：注释不承载语义，改动后编译与测试结果必须与改前一致

## 5. 设计摘要

- 改写方式：按精确行号替换单行注释（不合并、不拆行），保证增删对称
- 行尾：仓库为 LF（`core.autocrlf=true`），写入后必须保持 LF，禁止被改写成 CRLF
- 回滚方案：`git checkout -- <file>` 即可回到改前

## 6. 测试与验收

### 核验脚本（本批工具，在仓库根运行）

```text
powershell -File .tmp/t7-verify.ps1  -ShardName <分片名>   # 剥注释后代码必须逐字一致
powershell -File .tmp/t7-remain.ps1  -ShardName <分片名>   # 该片剩余英文注释行数
```

### 完成定义

- 每个分片：`t7-verify.ps1` 输出 `BAD=0` 且退出码 0。
- 每个分片改动后 `cargo check`（Rust）或 `pnpm -C apps/studio typecheck`（前端）通过。
- diff 只含注释行；增删行数对称。
- 看板 `jobs/comments-zh-board.md` 与 `verification.md` 回填实测数。

## 7. 风险与恢复

- 主要风险：把多行英文注释合并成更少行（T5 曾返工 14 处）、CRLF 污染（T4b 的 `apply.ps1` 缺陷）、子代理并发过多被上游终止（T5 记录：并发 6/4 必崩，单开正常）。
- 对策：每批并行不超过 3 个子代理；每片独立核验后再提交。
