# JOB-0075 —— 把界面铺开，并让世界能被推进

| 项目 | 内容 |
| --- | --- |
| Job | JOB-0075 |
| 状态 | completed |
| 能力 | 无单一 CAP 闭环；这一批补的是**界面缺口**与**推进通路**（CAP-080 的 UI 缺口、CAP-044 的「世界只能读」缺口） |
| 归属 | `apps/studio`（界面）+ `crates/app-api`（推进命令） |
| 起始提交 | `c60e86f` |
| 回滚点 | `c60e86f` —— 界面改动全在 `apps/studio/src` 下；推进命令是新增的，回滚不影响任何既有契约 |

## 1. 背景与目的

用户 m21863 的原话是「/dev-god-copy 那你上子代理，先把这些搞了吧，代码签名不用搞了，我还没有开发完，
然后就是UI没有设计好，让子代理去给各种东西做全UI，各种界面，或者是场景啥的」。

在此之前，十一个页面/面板里只有世界页与审批页有像样的信息层级，其余是「能读到数」但「看不出重点」的清单；
也没有任何地方能推进世界——`worldctl` 能 tick，界面不能。

这一批由八个并行单元加一次集成完成：七个纯前端单元各占一个目录，一个 Rust 单元做推进命令，
最后由主理人接线（外壳 → 世界页 → 推进控件）并验收。

## 2. 拥有的路径

```
apps/studio/src/theme/**            新增（ui-shell：令牌、通用小部件、顶栏）
apps/studio/src/pages/**            重写（ui-world：世界页三层结构 + 页签）
apps/studio/src/views/**            扩充（ui-layers：五层视图的判定阶梯与空态）
apps/studio/src/cards/**            扩充（ui-cards-growth：卡片抽屉）
apps/studio/src/growth/**           扩充（ui-cards-growth：样本流）
apps/studio/src/narrative/**        扩充（ui-narrative-universe：编年与排序说明）
apps/studio/src/universe/**         扩充（ui-narrative-universe：派生星图）
apps/studio/src/approvals/**        重写（ui-approvals-agent：三区 + 键盘漫游 + 筛子）
apps/studio/src/agent/**            扩充（ui-approvals-agent：常驻栏）
apps/studio/src/ai/**               扩充（ui-approvals-agent：六根仪表条）
apps/studio/src/diagnostics/**      扩充（ui-ops：指标摘要与动作日志）
apps/studio/src/models/**           扩充（ui-ops：下载停滞检测）
apps/studio/src/transfer/**         扩充（ui-ops：卡片导出/导入接线）
crates/app-api/src/advance.rs       新增（advance-ipc：推进命令）
crates/app-api/tests/advance.rs     新增
apps/studio/src/advance/**          新增（前端传输、错误解释、控件）
apps/studio/src/App.tsx             接线（推进槽位、顶栏数据来源、页面表）
apps/studio/src/App.test.tsx        接线断言
apps/studio/src/pages/WorldPage.tsx 接线（把选中世界交给推进槽位）
```

## 3. 禁止

- 不得新增 npm 依赖，也不得引入 CSS 框架：样式全部手写在各自目录的 `.css` 里。
- 不得改 `packages/contracts/**` 的生成物，也不得手写 DTO 冒充契约类型。
- 不得伪造数据。三处已被证伪的界面想法必须保持诚实：事件 `kind` 被 DTO 故意丢弃（叙事面板不显示类型）、
  星图没有世界坐标（只写「派生布局」）、`import_fate_chart` 与 `delete_character_card` 不存在（按钮禁用并给手工做法）。
- 不得降低任何既有断言的强度来换绿灯。`App.test.tsx` 里 `expect(invokeMock).not.toHaveBeenCalled()` 一律用补替身解决。
- 不得新增 `ErrorCode` 成员（十元闭集），新语义走 `INVALID_ARGUMENT` + `details.reason`。

## 4. 不可违反的不变量

1. **令牌单一来源**：颜色、间距、圆角只来自 `apps/studio/src/theme/tokens.css`；各单元自己的 CSS 不得再定义 `:root`。
2. **数字只来自真实读数**：顶栏、世界条、仪表条上的每个数都必须是某次 IPC 或某次推进报告给的；读不到就显示「—」「未选择世界」「AI 未接入」，不显示 0。
3. **推进是唯一写命令**：`advance_world` 之外不得有第二条写世界的宿主命令；`ADVANCE_MAX_TICKS = 1000`、0 与超限在开会话之前就被拒。
4. **超时不假装成功**：推进到期就返回**真实的部分报告**（`from_tick`/`to_tick` 是实际跑到的位置），不跳过 tick 去追截止时间。
5. **推进后用新 tick 重读**：推进成功会让整页重挂载，避免顶栏显示新 tick 而面板仍展示旧 tick 的事实。
6. **槽位按选中世界求值**：推进槽位是渲染函数而非现成节点；选中的世界只有世界页知道，外壳的 `worldId` 只是「偏好」。
7. **既有的诚实禁用不得被「做全」掉**：命盘导入、卡片删除、事件类型三处继续保持禁用/不显示，并给出原因与替代做法。

## 5. 不属于本 job

- 代码签名（用户 m21863 明确说「不用搞了，我还没有开发完」）。
- CAP-044 的模型侧缺口（无市场地点仍到不了、无钱包货币、120 g 运力未在新路网下重测）——它要改 `world-sim`，
  会动 `SchemaVersion` 与 33 个世界金样、六臂基线，必须单独一轮。
- CAP-096（图像/TTS）——需要 `model-client` 新增生成客户端与资产 URL，不是界面工作。
- CAP-117（通知/邮件）——`docs/06` 已登记为「决定不实现」，除非用户另行确认。
- 真实模型往返、真 IPC 端到端、跨平台确定性：环境受限，见 `docs/11` §3.6。

## 6. 验收命令

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --no-fail-fast
cargo clippy --manifest-path apps/studio/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path apps/studio/src-tauri/Cargo.toml
pnpm -C apps/studio exec tsc --noEmit
pnpm -C apps/studio exec vitest run
just verify
just test-replay
just test-fault-injection
just test-population
just test-e2e-rebuild && just test-e2e
```
