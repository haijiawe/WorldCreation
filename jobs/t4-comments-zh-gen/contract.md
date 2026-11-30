# T4 英文注释转中文：第四批（model-client + world-gen）

## 1. 身份与状态

- job_id：t4-comments-zh-gen
- 状态：in_progress
- owner：t4-comments-zh-gen
- 开始日期：2026-11-28
- 依赖 job / 外部决策：无；R9 正在改 world-sim/app-api（禁区，不碰）
- 是否可与其他 job 并行：yes；只改本 job 边界内的注释
- 并行时不会触碰的其他 owned paths：R9 的 crates/world-sim/**、crates/app-api/**

## 2. 目标

把 model-client 与 world-gen 两个 crate 的纯英文注释翻成中文，代码行为零变化。

### 非目标

- 不改 crate 之外的任何文件；不改测试断言消息、数字、needle 字符串、锚点表。

## 3. 范围与所有权

### Owned paths

```text
crates/model-client/**/*.rs
crates/world-gen/**/*.rs
jobs/t4-comments-zh-gen/contract.md
jobs/t4-comments-zh-gen/verification.md
```

### Forbidden paths

```text
crates/world-sim/**, crates/app-api/**, crates/world-store/**, crates/world-domain/**, crates/agent-runtime/**, tools/**, tests/**, apps/**, services/**, docs/**, justfile
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no

## 4. 输入与约束

- 必读文档：AGENTS.md §5；docs/13 §7（R7b catalog 守卫）；docs/14
- 不可违反的不变量：`world-gen/tests/catalog.rs` 的超越函数 needle、78 点锚点表一个字不改
- 硬约束：只改注释；每改完一个 crate 跑一次 cargo check；改动前备份到 .tmp/；独立 CARGO_TARGET_DIR

## 5. 测试与验收

```text
cargo check -p model-client
cargo check -p world-gen
cargo test  -p model-client
cargo test  -p world-gen
cargo fmt --all --check
cargo clippy -p model-client -p world-gen --all-targets -- -D warnings
```

## 6. 限制

- 本次运行最多修改 71 个文件（两个 crate 的全部 .rs）。
- 本 brief 第 1 次运行（上限 3 次）。

## 7. 回滚

从 `.tmp/t4-comments-zh-gen/` 恢复，不用 git checkout（会冲掉 R9 并行改动）。
