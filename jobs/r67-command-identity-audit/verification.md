# R67 验收：命令身份、认证与提交者审计

状态：**passed（R67 范围；`S6-E12`/`S7-E12` 仍 D2，不升 D3）**。日期：2026-11-30。

## 1. 交付范围

- 用户目录：`<world>/access/users.json`（`schema_version=1`、`users[{name,role,token_blake3}]`），token 只存 BLAKE3 摘要。
- 认证：`WORLD_ACCESS_USER` + `WORLD_ACCESS_TOKEN`。文件不存在时保持 R63 兼容（`local` + `WORLD_ACCESS_ROLE`）；文件存在时缺凭据、未知用户、错 token、坏 JSON、不支持的版本一律 `PERMISSION_DENIED`，不回退进程角色。
- 管理入口：`worldctl access --action init|add|list`；已有用户时 `add` 只允许已认证 operator，空目录才允许进程级 operator 引导。
- 审计：`<world>/inputs/commands.actors`（magic `WCACTOR\0`、version 1、逐条 `len(u32 LE)+postcard(CommandActorRecord)`），字段 `command_id/user/role/authenticated/accepted/code/kind/issued_at_tick`；按 `command_id` 去重、先写者为准，拒绝也记，截断/坏记录/重复 id 严格报错。
- 入口门禁：`worldctl tick/save/command`、`Workspace::advance_world` 与 `Workspace::submit_player_command` 按世界身份复核；`worldctl new` 仍用进程级角色（新世界还没有用户目录）。
- 只读观测：`worldctl info.command_actors`（`exists/bytes/records/users/last/status/error`）与 `info.access`（`users_file_exists/user_count/status/error`）。

不改：`WorldState`、`SchemaVersion=38`、快照格式、`Fingerprint`、RNG、tick 语义、`CommandEnvelope` postcard 布局、`commands.wcin` 与 `commands.decisions` 的 v1 记录格式、`world-sim` 裁决规则。用户身份不进入世界状态或 `command.accepted` 事件。

## 2. 定向测试（实测）

完整输出：`jobs/r67-command-identity-audit/targeted-tests.txt`，四组均 exit 0。

| 命令 | 结果 |
|---|---|
| `cargo test -p world-store actor_log` | 3 passed，exit 0（round-trip/去重、inspect 用户与最后一条、截断报错） |
| `cargo test -p app-api access` | 7 passed，exit 0（角色解析、`can_write`、缺文件兼容、token 认证/错 token/缺凭据/未知用户失败关闭、add 幂等且不存明文、非法名字/短 token、坏 JSON） |
| `cargo test -p app-api command` | 6 passed，exit 0（含 `authenticated_submission_writes_one_actor_record_per_attempt`：alice 接受/拒绝与 bob observer 各 1 条） |
| `cargo test -p worldctl` | lib 49 passed、census 6 passed、cli 16 passed、golden 4 passed，全 exit 0（含 `access_parses_management_actions`） |
| `cargo check --manifest-path apps/studio/src-tauri/Cargo.toml` | exit 0（`studio-host` 编译） |

## 3. 真实 CLI 端到端（实测）

世界 `.tmp/r67-e2e`，3 人、seed 1、`realistic_earth`，world_id `cd2a6558ef097276249197751a22a9d7`；用户 alice operator、bob observer。全部 23 份日志在 `jobs/r67-command-identity-audit/e2e/`。

| 场景 | 证据 | 结果 |
|---|---|---|
| `new` + `access init` + `add alice` + `add bob`（alice 认证） | `01`–`05`、`27` | 2 用户；用户对象字段只有 `name,role,token_blake3`，摘要 64 hex，无明文 `token` 键，add 输出不回显 token |
| alice `tick --ticks 1` | `06`–`07` | exit 0；tick 1，`state_hash=2ad46acebede3b5ed8d1042bfa2db1b0a0b551397ea82ed9ce7795484c8f6143`，12 市场 |
| bob `tick` / `save` | `08`–`09` | exit 1 `PERMISSION_DENIED`；hash 仍 `2ad46ace…`，tick 仍 1 |
| bob `command`（`set_market_tax` 900） | `10`、`12` | exit 1；`user bob (observer) is not allowed to submit a player command`；**写入 1 条 actor**（`records=1`、`users=[bob]`、`last.code=PERMISSION_DENIED`）；hash 不变 |
| 无凭据 / 错 token | `11`、`21` | exit 1；缺 `WORLD_ACCESS_USER` / 凭据不匹配 |
| alice `command set_market_tax`（900） | `13`–`14` | exit 0，`ACCEPTED`；tick 2，hash `d12d678cdafa964234d87360a8c8fcdb3ab7e7cd52fcd919d7de5f774d7077a8`；actor 2 条、`command_log.records=1`、91 字节、treasury 50 |
| 同 id 重试 | `15`–`16` | exit 0，`commands_applied=0`；tick 3，hash `068c77bd5718855b8758d3b933a10fe55320ebea2a3a502d1ac5fd2cf7dcede3`；actor 仍 2 条、命令日志仍 1 条 |
| `replay --to 3` | `17` | exit 0，`first_divergence=null`，`ticks_compared=1`，两代 save `d12d678c…` / `068c77bd…` |
| alice `order_being` 指向不存在 being | `22`–`23` | exit 1 `UNKNOWN_BEING`；tick 3、hash `068c77bd…` 不变；actor 3 条（bob 拒绝 / alice 接受 / alice 领域拒绝），`command_log` 仍 1 条 |
| 已有用户后无凭据 `access add` / bob `access add` | `18`–`20` | 均 exit 1；最终仍 alice+bob 2 用户 |

最终 `info.command_actors`：`bytes=221`、`records=3`、`users=[alice,bob]`、`last={user:alice,role:operator,accepted:false,code:UNKNOWN_BEING,kind:order_being}`。

**身份不改变世界状态**：另建无 `access/users.json` 的 3 人 seed 1 对照世界 `.tmp/r67-control`（`24`–`26`），用进程级默认 operator `tick 1` 得到 `state_hash=2ad46ace…`，与 alice 认证路径逐位一致；`info.access.status=missing`、`command_actors.exists=false`。

## 4. 全量门禁（实测）

| 检查 | 结果 |
|---|---|
| `cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1` | **207 段 / 4,148 passed / 9 ignored / 1 filtered**，exit 0（`test-all.txt`；R66 为 4,138，R67 新增 `actor_log` 3、`access` 净增 5、`command` 1、`worldctl` parser 1） |
| `cargo clippy --workspace --all-targets -- -D warnings` | exit 0（`jobs/r67-command-identity-audit/clippy.txt`） |
| `cargo fmt --all --check` | exit 0 |
| `git diff --check` | exit 0 |
| `just check-generated` | exit 0（`GENERATED_EXIT=0`） |
| `just check-boundaries` | exit 0，890 文件 / 0 violations（`BOUNDARIES_EXIT=0`） |
| `just check-repo-map` | exit 0，161 行字节一致（`REPOMAP_EXIT=0`） |
| `just check-assets` | exit 0，15 json / 117,280 字节校验（`ASSETS_EXIT=0`） |
| `node jobs/grid-audit-v2/verify-grid-audit.mjs` | **16 PASS / 0 FAIL**，573 处 `文件:行` 指针；分布 D1 63 / D2 36 / D3 1 / N/A 44 |

## 5. 六臂（实测）

`just test-population`：**200.6 秒 exit 0**（`test-population.txt`，release，`tests/population/run.ps1`）。六臂 alive/births/deaths、逐地点死亡、粮食与运输全部与 R66 逐位相同，六条 `state_hash` 全部不变：

- `trade_off`：**746 / 0 / 254**，`e5729176af81fdaa8a15fee9abb2b7114fd9fd7537d7b9b980dce52aabc0bcbc`
- `trade_on`：**988 / 0 / 12**，`ec4eaf579be457df9eb76256dd0832b6b006287d6499fa1410ee1808593c5c24`
- `movement_on`：**988 / 0 / 12**，`014663d3c740e509e8f789916a12bfca67b7fbdbc793731bb25fcff2e962cff2`
- `world_live`：**988 / 0 / 12**，`eb9f7123ffc89d06ae2e891eaba20d4107dcc05005b700ab2bcdda87c8016910`
- `forage_only`：**988 / 0 / 12**，`a606e5c062aeba9906a93ddde9ee09c2b2a4e42af4fca5e79e085f47bde2b035`
- `nature_live`：**988 / 0 / 12**，`9abc1b6d8c36166655f4178b21a34a3200e23a07bd747fc44113e030b4c569f3`

`trade_off` 的前沿死亡仍 249→7、tundra 70→3；最大聚落占比与 band 宽度一条未改。身份只影响入口授权与旁证，不进入 `WorldState` 或 RNG，因此六臂逐位不变。

## 6. 文档回填

已改：`docs/05` §6.1、`docs/06` CAP-122、`docs/09` OPEN-48（关闭 v2 + 剩余边界）、`docs/13` R67 段与“不许声称”、`docs/15` 的 `S6-E12`/`S7-E12` 证据指针（等级不变）、`docs/16`、`docs/18` R67 追记、`AGENTS.md`、`README.md`、`HANDOVER.md`。

## 7. 实测 / 推断 / 未验证

**实测**：上述定向测试、e2e 23 份日志、对照世界、全量/六臂与静态门禁的退出码和读数。

**推断**：R67 只改输入旁证、身份解析与入口门禁，不改 `world-sim` 裁决或 `WorldState`，所以除命令路径外的世界哈希应与 R66 一致；六臂会验证这一点。

**未验证**：没有在 1000 人世界或 Studio 真窗口里重新走一遍双用户流程；Studio 只做到 `cargo check`。没有并发写同一审计文件的压力测试；没有 token 轮换/吊销/过期、每用户配额、审计导出 UI、OAuth/SSO/网络多租户。没有把 `access/users.json` 或 `commands.actors` 放进世界状态或 `command.accepted` 事件。

## 8. 偏差与剩余风险

- R67 的用户目录只保护本机世界目录；能改 `users.json` 的人本来就能改世界文件，不是生产级安全边界。
- `worldctl access add --token` 把 token 放在命令行参数里，会进入 shell 历史/进程参数；R67 没有做 stdin、文件描述符或交互式隐藏输入。token 只存 BLAKE3 摘要，但发放瞬间的暴露面仍在。
- `worldctl command` 对 observer 会先只读打开世界再写审计；`tick/save` 在打开前拒绝，所以不会为这两类失败留下 actor 记录。
- `access init` 会创建空用户目录；之后任何写操作在添加用户前都会认证失败，这是有意的失败关闭。
- 审计按 `command_id` 去重，同一 id 的第二次尝试不会新增记录；要看“重试次数”需要外层日志。
- 审计写失败时调用方得到 `INTERNAL`、不会得到 `ACCEPTED`；但已通过裁决的命令可能已进入当前会话队列，本批没有回滚队列。该路径没有做真实故障注入（同一文件系统随后 `save` 通常也会失败），列入剩余风险。
- `worldctl new` 仍只按进程级角色；新世界没有用户目录，这一点与 R63 一致。
- `inputs/commands.actors` 没有分段、轮转或记录上限；每次追加都要先读全文件去重，命令量很大时是 O(n) I/O。R67 只做 v1，长跑审计容量列入后续项。
- 六臂如出现任何计数或哈希变化，必须先解释是否由命令路径引起，不得改弱断言。

## 9. 回滚

删除 `<world>/access/users.json` 与 `<world>/inputs/commands.actors` 即回到 R66 的进程级角色；世界状态、快照与命令日志不受影响。代码回滚移除 `world-store::actor_log`、`app-api::access` 的身份解析与 `worldctl` 三个入口的门禁调用。
