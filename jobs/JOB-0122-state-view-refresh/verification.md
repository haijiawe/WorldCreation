# JOB-0122 验收：五层面板自动刷新

## 已实测

| 检查 | 命令 | 结果 |
| --- | --- | --- |
| 后端视图测试 | `cargo test -p app-api --test state_view` | 26 passed / 0 failed |
| 前端两条相关用例 | `pnpm -C apps/studio exec vitest run src/state/StateViewPanel.test.tsx src/state/client.test.ts` | 69 passed（24 + 45） |
| 类型检查 | `pnpm -C apps/studio exec tsc --noEmit` | exit 0 |
| 生成物新鲜度 | `contracts-gen` 输出与 `packages/contracts/src/generated/bindings.ts` 逐行比对 | 一致（只多 `WorldStateViewDto.revision`） |
| 门禁 | `just verify` | exit 0（studio 83 文件 / 1,265 条、python 689、contracts 29） |
| 端到端 | `just test-e2e-rebuild` | PASS `ready_in=0.43s` |

## 未验证

* 没有真实运行时验证：轮询只在假定时器 + 桩客户端下测过，没在真 Tauri 窗口里看着数字自己变。
* `running` 默认 true 且目前没有页面传 false：宿主今天没有后台 runner，世界只靠 `advance_world`
  离散推进，「有世界可看」就等于在跑。将来真有后台推进，由页面在暂停时传 false。

## 偏差

* 版本戳读口复用既有 `projection_query` 的 `world_overview` 投影，而不是新加一条 `Command`。
  原因：`crates/app-api/src/workspace.rs` 当时是 JOB-0121 的改动面，且新命令会牵动契约登记；
  长期正确解就是那条新命令，届时 `client.stamp()` 内部换实现即可，面板不用改。
* 解码器把 `revision` 当**必填**（像 tick 一样），缺了报契约不一致——否则「读不到版本」会被
  误判成「还是第 0 版」。代价是所有 mock/传输都得提供它（桩已给默认 `0`）。

## 剩余风险

* 一次只刷新当前页签那一层，其余四层切到才读；世界推进快于 3 秒时界面最多滞后一个间隔。
* 检查失败只改那行小字，不清屏——旧数据可能比真实世界旧，界面上没有「数据已过期多久」的钟。

## 绑定

| 项 | 值 |
| --- | --- |
| 实现提交 | `f8463eb038a3da1ddc989f4d50a19cdbedf9083e`（JOB-0122：五层面板自己刷新，界面上写明这不是推流） |
| 回滚点 | `5de4abbcb89e77f9b71cf5e2e2dbdef94d44e284`（交接说明提交，本单之前） |
| 内容 | 11 个文件，+713 / −14 |
| 金样 | 无（不动 schema、不动 `crates/world-sim/**`） |

回滚办法：`git revert f8463eb`。回滚后 `WorldStateViewDto` 少了 `revision`，前端解码器会把它当必需字段
而报契约不一致——所以 revert 要连 `apps/studio/src/state/client.ts` 的解码一起回，不能只回后端。
