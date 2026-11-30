# T5 英文注释转中文：world-sim 八个事实层模块

## 1. 身份与状态

- job_id：t5-comments-zh-sim
- 状态：completed
- owner：lead
- 开始日期：2026-11-27
- 依赖 job / 外部决策：无
- 是否可与其他 job 并行：yes；只改注释，不动行为
- 并行时不会触碰的其他 owned paths：`crates/app-api/**`、`apps/**`、`docs/**`

## 2. 目标

把 `crates/world-sim/src/` 下 8 个模块残留的英文注释翻成中文，代码行为与格式零变化。

### 非目标

- 不改测试断言消息、数字、needle 字符串、锚点表、ASCII 状态机图与示例代码块。
- 不改 `crates/world-sim` 之外的任何 crate。

## 3. 范围与所有权

### Owned paths

```text
crates/world-sim/src/session.rs
crates/world-sim/src/state.rs
crates/world-sim/src/religion.rs
crates/world-sim/src/culture.rs
crates/world-sim/src/cognition.rs
crates/world-sim/src/life.rs
crates/world-sim/src/underworld.rs
crates/world-sim/src/sports.rs
jobs/t5-comments-zh-sim/**
```

### Forbidden paths

```text
crates/app-api/**、crates/world-domain/**、crates/world-store/**、crates/world-gen/**、crates/model-client/**、crates/agent-runtime/**
apps/**、services/**、tools/**、docs/**、justfile、Cargo.toml、Cargo.lock
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no

## 4. 输入与约束

- 必读文档：`AGENTS.md`（§5 注释语言）、`jobs/t4b-comments-zh-gen/verification.md`（上一批口径）
- 当前数据/快照版本：`SchemaVersion` 25、`GeneratorVersion` 4（本批不改）
- 不可违反的不变量：注释不承载语义，改动后 `world-sim` 编译与测试结果必须与改前一致

## 5. 设计摘要

- 模块与依赖边：不变
- 状态写者：不变
- 回滚方案：`git checkout -- crates/world-sim/src/` 即可回到改前

## 6. 测试与验收

### 验收命令（从仓库根运行）

```text
cargo check -p world-sim --all-targets
cargo test -p world-sim
cargo fmt -p world-sim --check   （若该 crate 原本就不 fmt 干净，记录基线差异）
```

### 完成定义

- 8 个文件的英文散文注释清零（符号引用、图、代码示例除外，逐条登记）。
- diff 只含注释行。
- `verification.md` 写实测/偏差。

## 7. 风险与恢复

- 主要风险：误改到代码行、误翻术语破坏文档链接。
- 失败检测：`git diff` 中非注释行出现即失败；`cargo test -p world-sim` 与基线比对。
- 回滚步骤：`git checkout -- <file>`。
