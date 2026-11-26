# repo-onboarding 契约

| 项 | 值 |
| --- | --- |
| 批次 | repo-onboarding（协作基础设施：git 初始化 + 上手文档重建） |
| 状态 | in_progress |
| owner | repo-onboarding（由 lead 派发） |
| 开始日期 | 2026-12-01 |
| 依赖 | 无；与 R9 二阶段并行，但本批不碰源码，不抢 Rust 编译锁 |
| CAP | 无新增 CAP；本批不改任何能力状态 |
| 设计格 | 无 |

## 1. 目标

给仓库装上版本控制，并把两份已经过期到会误导人的上手文档改成「现在为真」的版本，让人和 agent 都能接手开发。

## 2. 允许修改的路径

```text
.git/**              （git init 产生）
.gitignore           （补 .ruff_cache/ 等本地缓存）
HANDOVER.md          （重写）
README.md            （只在顶部插入一节，不改其他部分）
jobs/repo-onboarding/contract.md
jobs/repo-onboarding/verification.md
```

## 3. 明确不改的路径

```text
crates/**            ← R9 二阶段正在改 world-sim / app-api
apps/**, packages/**
services/**
tests/**
docs/**              ← 除 README 与 HANDOVER 之外的一切文档
justfile
```

## 4. 硬约束

1. 不许 `git add` 任何大于 10 MB 的单文件；提交前用 `git status --short` 与 `git ls-files` 核对。
2. 不许改源码。
3. `HANDOVER.md` 每条事实都要能从代码或文档核实；核不了的写「无记录」，不猜。
4. `README.md` 只加不改：原有 1061 行必须逐字节不变（用 SHA256 比对）。
5. 注释与文档一律中文。
6. 每完成一件事就更新 `verification.md`。

## 5. 限制

- 最多修改 5 个文件（上限，不含 `.git/**`）。
- 本 brief 第 1 次运行（上限 3 次）。
- **不跑 `just verify`**：会与 R9 二阶段抢 Rust 编译锁。

## 6. 验收命令

```powershell
git status --short | Measure-Object -Line
git ls-files | Measure-Object -Line
git count-objects -vH
```

## 7. 完成定义

- `.git` 存在，`main` 分支上有首次提交。
- 仓库跟踪文件数落在 1,500–2,500，仓库体积 < 200 MB，无 > 10 MB 单文件。
- `HANDOVER.md` ≤ 120 行，无 `D:\WorldCreation` 引用，无具体提交哈希。
- `README.md` 顶部有「新人从这里开始」，其余内容逐字节未变。
- `verification.md` 分离已实测 / 推断 / 未验证 / 偏差 / 剩余风险。

## 8. 回滚

删掉 `.git` 即回到初始化前；三份文档的改动可用 `.tmp/` 之外的手工备份回退——本批改动前的原文已记在 `verification.md` 的哈希与行数里。
