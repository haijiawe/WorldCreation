# R67 契约：命令身份、认证与提交者审计

## 0. 批次

- 批次目录：`jobs/r67-command-identity-audit/`
- 上游：R63（进程级 `WORLD_ACCESS_ROLE`）、R62（日志分段与顺序）、R66（全量 4,138）
- 设计格：`S6-E12` / `S7-E12`（交互/玩法，命令闭环）
- CAP：`CAP-122`（玩家命令与交互闭环）
- OPEN：`OPEN-48` 的“多人/认证/每用户角色/审计谁提交了什么”
- 目标：把 OPEN-48 从“只有一个进程级角色”推进到**本地用户目录 + token 认证 + 每用户角色 + 提交者审计 v1**
- D 级：**不升 D3**。这是软件工程证据，不是真实世界校准；`S6-E12`/`S7-E12` 保持 D2。

## 1. 允许修改

- `crates/world-store/src/actor_log.rs`（新增）
- `crates/world-store/src/lib.rs`
- `crates/world-store/src/layout.rs`
- `crates/app-api/src/access.rs`
- `crates/app-api/src/command.rs`
- `crates/app-api/src/workspace.rs`
- `crates/app-api/src/lib.rs`
- `tools/dev/worldctl/src/cli.rs`
- `tools/dev/worldctl/src/commands.rs`
- `docs/05-domain-runtime-contracts.md` §6.1
- `docs/06-feature-matrix.md` CAP-122
- `docs/09-open-decisions.md` OPEN-48
- `docs/13-world-engine-core-rewrite.md` R67 段
- `docs/14-execution-spec-v2.md` 测试基线
- `docs/15-144-grid-audit.csv` 的 `S6-E12`/`S7-E12` 证据指针（等级不变）
- `docs/16-remaining-work-queue.md`
- `docs/18-d3-feasibility.md` 仅在需要说明 D3 边界时追加
- `AGENTS.md`、`README.md`、`HANDOVER.md`
- 本批次目录

## 2. 明确不改

- `WorldState`、`SchemaVersion`（仍 38）、快照格式、`Fingerprint`、RNG、tick 语义。
- `CommandEnvelope` 的 postcard 布局与 `inputs/commands.wcin` 的 v1 记录格式。
- `inputs/commands.decisions` 的 v1 记录格式。
- `world-sim` 的命令裁决规则；身份只决定“谁能提交”，不改变“提交后如何裁决”。
- 不引入网络服务、OAuth、中心化用户数据库或 UI 登录页。
- 不把本地 token 认证说成生产级多租户安全。

## 3. 方案

### 3.1 用户目录

`<world>/access/users.json`：

```json
{
  "schema_version": 1,
  "users": [
    {"name": "alice", "role": "operator", "token_blake3": "<64 hex>"}
  ]
}
```

- 只存 token 的 BLAKE3 摘要，不存明文 token。
- 角色只有 `observer` / `operator`，复用 R63 的 `Role`。
- 文件不存在时保持 R63 兼容：`WORLD_ACCESS_USER`（缺省 `local`）+ `WORLD_ACCESS_ROLE`（缺省 operator）。
- 文件存在时必须提供 `WORLD_ACCESS_USER` 与 `WORLD_ACCESS_TOKEN`；未知用户、错 token、坏文件一律失败关闭。
- `worldctl access --action init|add|list` 管理目录；`add` 接收 `--token`，只输出用户与摘要，不回显 token。

### 3.2 审计

`<world>/inputs/commands.actors`：

```text
magic("WCACTOR\0") | version(u16) | 逐条：len(u32) + postcard(CommandActorRecord)
```

- 每条记录：`command_id`、`user`、`role`、`authenticated`、`accepted`、`code`、`kind`、`issued_at_tick`。
- 按 `command_id` 去重；先写者为准。
- 不进入世界状态、不参与 `state_hash`；是输入旁证，不是世界事实。
- 拒绝命令也记：审计要回答“谁尝试了什么”，不只“谁成功改了什么”。
- `worldctl info.command_actors` 报存在性、字节数、记录数、不同用户数与最后一条。

### 3.3 入口

- `worldctl command` / `tick` / `save`：先解析世界身份并检查 `can_write`；observer 在打开/推进前被拒绝。
- `worldctl new`：沿用进程级 `WORLD_ACCESS_ROLE`（世界尚未有用户目录）。
- Studio `player_command`：从世界目录解析身份；`advance_world` 在推进前复核身份，并写本批新裁决的审计。
- 公开库入口 `submit_player_command` 保留无文件时的兼容路径；需要认证的调用方走 `submit_player_command_authenticated`。

## 4. 验收

- 单测：用户文件 round-trip、错 token、未知用户、坏文件、observer 拒绝、审计 round-trip/去重/截断。
- 定向：`cargo test -p world-store actor_log`、`cargo test -p app-api access`、`cargo test -p app-api command`。
- 真实 CLI：两个用户（operator/observer）对同一世界；observer 被拒、operator 成功；`commands.actors` 同时记录拒绝与接受；`info.command_actors` 读数正确；世界 hash 与无认证基线逐位一致。
- 全量：`cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1`。
- 六臂：`just test-population`，六条 hash 必须不变。
- clippy/fmt/generated/boundaries/repo-map/assets/diff-check。

## 5. 回滚

删除新增的用户目录与审计文件即可回到 R66 的进程级角色；世界状态、快照和命令日志不受影响。代码回滚只需移除 `actor_log`、身份解析与三个入口的调用。
