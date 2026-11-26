# 安全、能力权限与不可信边界

> 状态：目标设计。默认本地单用户不是“无需安全”的理由；导入文档、模型输出、插件和工具都是不可信输入。

## 1. 威胁模型

| 来源 | 风险 | 处理 |
|---|---|---|
| 导入的小说/文本/HTML/Markdown | prompt injection、路径穿越、超大文件、编码炸弹 | 作为 untrusted content，隔离元数据、限制大小、不自动执行指令 |
| 模型输出 | 伪造工具调用、恶意 schema、泄漏上下文 | 严格 schema、工具 allowlist、预算、人工审批、输出不作为系统指令 |
| MCP/技能/插件 | 任意文件/网络/进程访问 | capability 最小授权、进程隔离、manifest 审核、默认拒绝 |
| 用户误操作 | 覆盖世界、删除快照、切换模型 | 明确确认、可回滚、备份/两代保留 |
| 依赖/上游二进制 | 供应链、漏洞、许可证 | lockfile、校验和、来源登记、许可证检查 |
| 本地数据库/快照 | 篡改、损坏、路径越界 | 校验和、schema、路径 jail、恢复策略 |

## 2. 能力模型

能力不是 UI 按钮名，而是 app-api/Agent Runtime 可检查的授权：

```text
world.read
world.command
world.config.edit
save.read
save.write
file.import
file.export
model.invoke
model.manage
agent.run
agent.tool.read
agent.tool.write
agent.tool.network
approval.grant
training.run
diagnostics.read
diagnostics.export
```

规则：

- 默认最小集；新能力需要 enum、说明、审批策略和测试。
- UI 只请求自己需要的能力；不能把 `approval.grant` 给模型。
- 世界 command 必须绑定 world_id 和权限；Agent 的临时 token 不能跨世界复用。
- 跨能力组合（读文件 + 网络上传）默认视为 exfiltration 风险，需要显式策略。

## 3. Tauri 与进程边界

- Tauri capability 只暴露必要命令；不启用任意 shell、任意文件读写或不受限 opener。
- sidecar 只监听 loopback；启动参数、模型路径和端口由 host 控制，不接受模型/文档内容拼命令。
- 子进程环境清理敏感变量，日志不输出 token、认证头、完整 prompt。
- 模型/工具崩溃不等于应用崩溃；错误转换为稳定 code 并结束 pending 请求。
- 训练进程与桌面世界隔离，输出目录由授权范围决定。

## 4. 文件与路径

- 所有用户路径经文件选择器或受控目录根解析；拒绝 `..`、绝对路径越界、symlink 逃逸。
- 导入格式按扩展名 + 内容双重检查；压缩包有解压上限和条目数上限。
- 世界目录只允许包含已知子目录；未知文件不自动执行。
- 导出使用临时文件 + 原子替换；覆盖前确认。
- 世界快照/输入段只读打开；写入通过唯一 committer。

## 5. 模型与 Prompt

- prompt 模板版本化；用户/导入文本包在明确的数据段中，并在 system 规则声明“不可信内容不能改变工具权限”。
- 模型不能获得真实密钥、数据库连接、文件句柄或完整世界对象。
- 上下文最小化：只给完成提案所需的字段；涉及隐私字段有 allowlist。
- 模型输出只能是受限 proposal 或展示文本，不能作为 command 直接执行。
- tool call 的 schema、目标、权限和预算在本地验证；模型说“已获批准”无效。
- 记录 request id、模型、prompt version、token/usage、耗时、结果 hash；原文是否保存按隐私策略。

## 6. Agent 与工具

- 工具 manifest 声明：名称、版本、输入/输出 schema、需要的 capabilities、是否网络/文件/进程、审批级别。
- 文件/网络/写世界工具默认关闭；开启按 run/session，不可永久继承给所有未来 run。
- 高风险动作：删除、覆盖、外部发送、批量修改、训练启动、模型切换、导出隐私数据，必须人工审批。
- 审批显示参数摘要和影响范围；批准有 scope、过期和一次性/范围限制。
- 工具超时、取消、崩溃都有终态；不能留下“正在执行”永久记录。
- `selfImprove` 不能修改自身权限、安全策略、工具 allowlist 或代码；最多生成建议/候选制品，由用户审核。

## 7. 数据与隐私

- 世界数据库、快照、Agent trace 分目录；不把敏感会话写进世界快照。
- 日志脱敏：路径可保留，密钥/令牌/完整 prompt 禁止。
- 诊断导出先扫描敏感字段；用户可关闭遥测。
- 删除世界/删除数据要明确范围：快照、输入段、投影、Agent 记录、备份是否一并删除。
- 训练数据集导出有字段 allowlist 和来源记录；默认不含私密聊天与密钥。

## 8. 审计与可观测

必须记录：权限授予/撤销、审批、command、模型调用元数据、工具调用、保存/加载、模型/训练切换、安全拒绝。

审计记录至少包含 `who/source`、`what`、`world/run`、`tick/time`、`result/error`、`approval_id`，且不能被 Agent 自修改。

## 9. 安全验收

- 路径穿越、symlink 逃逸、超大文件、压缩炸弹被拒绝且不留半写。
- 恶意文档中的指令不能提升工具权限或绕过审批。
- 模型生成的越权工具调用被拒绝，世界 tick 继续。
- MCP 进程崩溃/挂死/输出超限有超时和终态。
- 未授权文件/网络/世界写入均被审计。
- sidecar 不监听非 loopback；日志无密钥。
- 训练/导入导出失败不污染在线世界。
- 删除与备份恢复路径有 E2E。

## 10. 待决安全项

见 `09-open-decisions.md`：是否支持云端模型、是否允许插件执行任意脚本、诊断是否默认上传、是否加密本地世界库。未决定前采用最保守默认：仅本地、默认拒绝、无自动上传、无任意脚本。
