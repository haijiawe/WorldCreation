# JOB-<ID>-<short-name> 契约模板

> 开工前复制为 `jobs/<ID>-<short-name>/contract.md`，不得留空字段。

## 1. 身份与状态

- job_id：
- 状态：draft / ready / in_progress / blocked / completed
- owner：
- 开始日期：
- 依赖 job / 外部决策：
- 是否可与其他 job 并行：yes/no；原因：
- 并行时不会触碰的其他 owned paths：

## 2. 目标

用一句话写可观察结果。

### 对应 capability

- `CAP-xxx`：
- `CAP-yyy`：

### 非目标

- 本批明确不做什么：
- 不属于本批但发现的问题记录位置：

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
（精确到目录或文件 glob）
```

### Forbidden paths（即使相关也不改）

```text
（至少列出共享契约、相邻模块、旧项目路径）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：yes/no
- 若 yes：版本号、迁移、兼容策略、需要串行的其他 job。

## 4. 输入与约束

- 必读文档：
- 相关 ADR：
- 当前数据/快照版本：
- 不可违反的不变量：
- 未决事项及采用的默认：
- 安全能力：
- 禁止引入的依赖/技术：

## 5. 设计摘要

- 模块与依赖边：
- 状态写者：
- 新命令/事件/proposal：
- 失败与降级：
- 性能规模与最坏输入：
- 回滚方案：

### 行为提取表（领域 job 必填）

不能只写“按旧代码实现”。每条行为必须揭示输入、输出、边界和新规则：

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
|  |  |  |  |

若某旧行为被有意放弃，写入非目标并说明用户影响；不得默默省略。

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：
- 边界/失败：
- 确定性/golden：
- 回放/存档：
- 权限/安全：
- UI/E2E：
- 性能（如有）：

### 验收命令（从仓库根运行）

```text
just check-generated
just check-boundaries
just lint
just test
（本批额外命令）
```

每项必须记录真实退出码；不能只写“全绿”。

### 完成定义

- 对应 CAP 有真实入口和证据。
- 无越界依赖，生成物无 diff。
- 涉及状态时 golden/replay/round-trip 通过。
- 涉及 AI 时离线和坏输出不会阻塞 tick。
- `verification.md` 已写实测/推断/未验证/偏差。
- 未完成项明确保留为后续 job，不隐藏在注释/TODO。

## 7. 风险与恢复

- 主要风险：
- 失败检测：
- 回滚步骤：
- 备份/数据恢复：
- 需要人工确认的门：

## 8. 交接

- 完成后哪些路径供下一 job 使用：
- 下一 job 入口：
- 若阻塞：blocker / evidence / unblock_condition / resume_trigger / owner_gate。
