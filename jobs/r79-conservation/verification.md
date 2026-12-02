# R79 验收：水土保持 v1 —— 改良度进 USLE 的 P 因子

> 状态：passed（数学、默认/改良一年、回放、六臂与门禁已收口）
>
> 契约：[`contract.md`](contract.md)
> 主证据：[`info-default-8760.json`](info-default-8760.json)、
> [`info-improved-8760.json`](info-improved-8760.json)、
> [`replay-improved.txt`](replay-improved.txt)、
> [`verify-conservation.txt`](verify-conservation.txt)、
> [`test-population.txt`](test-population.txt)

## 1. 结论

R79 把 `Parcel.improved_bp` 从“登记了但没人写、没人读”的字段，接成一条完整的
水土保持闭环：玩家用 `improve_parcel` 写入 0…10,000 的改良度，区域按耕地面积
加权得到 USLE 的 `P` 因子，`SoilSystem` 用它折减年侵蚀；田块收成读**该地块
自己的**改良度，得到“当年侵蚀更轻 + 表土掉得更慢”两条收益。

**不新增世界状态，`SchemaVersion` 仍 39。** 默认世界所有地块 `improved_bp=0`，
所以 `P=1`，R78 的 `state_hash`、六臂 hash 与全部默认读数逐位不变。

**`S6-E4` / `S7-E4` 保持 D2，不升 D3。** `P=10,000 → 0.50` 是模型假设（接近
RUSLE 梯田/等高耕作的量级），没有田间水土保持实测，也没有 `P<0.5` 的档位。
144 格整格分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**。

## 2. 公式与实现

### 2.1 命令

`crates/world-domain/src/command.rs`：

```text
COMMAND_KIND_IMPROVE_PARCEL = "improve_parcel"
IMPROVE_PARCEL_PAYLOAD_LEN  = 19
布局：[schema 1][parcel 16][improved_bp 2]，大端
```

`crates/world-sim/src/command.rs` 解码后查地块：不存在返回 `UNKNOWN_PARCEL`；
接受时写 `Mutation::ImproveParcel`、`command.accepted` 与 5 字节
`parcel.improved` 事实（`[schema][old u16][new u16]`，大端）。命令幂等、重放、
提交者审计沿用现有管道：同一个 `command_id` 第二次提交由 `WorldSession` 的
裁决台账返回第一次的 `ACCEPTED`，不会二次落地（`DUPLICATE_COMMAND` 兜底路径见
`crates/world-sim/tests/command_replay.rs`）。`app-api` 的 `PlayerCommandRequest`
与 `worldctl command` 都加了 `parcel` / `improved-bp` 入口，越界在 API 层先拒绝。

### 2.2 P 因子

`crates/world-hydro/src/soil.rs`：

```text
P_bp = 10_000 − clamp(improved_bp, 0, 10_000) / 2
```

0 → 10,000（P=1）、5,000 → 7,500（P=0.75）、10,000 → 5,000（P=0.50）。
`A = R · K · LS · C · (P_bp/10_000)`；旧函数保留 `practice=10_000` 兼容路径，
`P=1` 时与 R78 逐位相同。

### 2.3 区域加权与田块地力

`SoilBook` 仍是每区域一个厚度，所以 `SoilSystem` 先算**耕地面积加权**改良度：

```text
weighted_improved_bp = Σ(area_bp × improved_bp) / Σ(area_bp)   只统计 ARABLE
```

`farming_system::farming_soil_bp_at` 改为接收地块 id，读该地块自己的
`improved_bp`，再乘表土厚度因子。区域 `P` 只影响“这个区域一年掉多少土”，
田块地力只影响“这块地当季收多少”，两者不互相冒充。

### 2.4 独立数学复核

[`verify-conservation.mjs`](verify-conservation.mjs) 不链接 Rust，按契约重算
P 映射、面积加权、USLE、表土损失与地力：

```text
RESULT PASS checks=21 pass=21 fail=0
```

原始日志 [`verify-conservation.txt`](verify-conservation.txt)。其中雨林
`R(2,400)=13,294`、`A(P=1)=7,418`、`A(P=0.75)=5,563`、`A(P=0.50)=3,709`，
`A/13` 得 570 / 285 个 0.01 mm，与真实世界逐位对上。

## 3. 默认一年（G4）

`.tmp/r79/small-year-seed1`：28 人 seed 1 `realistic_earth`，
`worldctl tick --ticks 8760` exit 0。

| 指标 | R78 | R79 默认 |
|---|---:|---:|
| `state_hash` | `8d7efe63…` | **`8d7efe63d9baec72866aa8ea8747e4691d46ee156e2af4ac7344a14ad66326be`** |
| alive / being | 28 / 28 | 28 / 28 |
| events | 4,106 | 4,106 |
| treasury | 1,885 | 1,885 |
| archive | 6,211 条 / 572,582 B | 6,211 条 / 572,582 B |
| mutations | 1,966,859 | 1,966,859 |

`info.soil` 七个区域 `arable_improved_bp` 全 0、`support_practice_bp` 全
10,000。雨林读数：`erosion_t_per_ha_x100=7,418`、
`topsoil_loss_t_per_ha_x100=7,410`、`topsoil_mm_x100=29,430`、
`farming_soil_bp=6,387`，与 R78 逐字段相同。

## 4. 改良一年（G5）

`.tmp/r79/improved-forest-seed1`：同 seed 新世界。tick 0 后地块还没被
`LandSystem` 创立，先 `tick --ticks 1` 到 tick 1（`state_hash=0655bed7…`）。
雨林区两块耕地：`AL…AB`（parcel 1）与 `AL…AD`（parcel 3）。

- 命令 1：`improve_parcel --parcel AL…AB --improved-bp 10000`，accepted，
  tick 2，`state_hash=a57f0b18…`。此时加权 `arable_improved_bp=5,000`、
  `P=7,500`、侵蚀 `5,563`（=7,418×0.75 向下取整）、田块地力 `6,666`。
  只改一块得到 5,000 而不是 10,000，证明区域按面积加权。
- 命令 2：对 `AL…AD` 同样写 10,000，accepted，tick 3，
  `state_hash=0ab67b1a…`。此时 `arable_improved_bp=10,000`、`P=5,000`、
  侵蚀 `3,709`（=7,418/2 向下取整）、田块地力 `6,944`。
- 再 `tick --ticks 8757` 到 8,760：
  `state_hash=6068f47c7c75f1e2e9e126164313f0c70cabac6e043430ee9e03a46a81f82227`。

| 指标 | 默认 | 改良 |
|---|---:|---:|
| alive / being | 28 / 28 | 28 / 28 |
| events | 4,106 | 4,106 |
| treasury | 1,885 | 1,885 |
| archive | 6,211 条 / 572,582 B | **6,215 条 / 573,022 B** |
| mutations | 1,966,859 | 1,965,966 |
| 雨林年侵蚀 `A` | 7,418 | **3,709** |
| 雨林累计损失 | 7,410 | **3,705** |
| 雨林表土深度 | 29,430 | **29,715** |
| 雨林 `farming_soil_bp` | 6,387 | **6,944** |

一年少损失 285 个 0.01 mm（2.85 mm，正好是默认 5.70 mm 的一半）；
累计损失从 7,410 降到 3,705（0.01 t/ha）；地力从 6,387 升到 6,944 bp。
`harvest_grams` 对 `soil_bp` 单调（`… × soil / 10_000`），所以同田块收成不低于
默认；本批没有单独打印克数，只以地力与纯函数单调性作证。归档多 4 条 = 2 条
`command.accepted` + 2 条 `parcel.improved`；命令日志 2 条、提交者审计 3 条
（两条命令与本地操作者）。

## 5. 回放（G3/G5）

`worldctl replay --world-dir .tmp/r79/improved-forest-seed1 --to 8760`，exit 0。
原始输出 [`replay-improved.txt`](replay-improved.txt)：

```json
{"baseline_generation":"4","baseline_tick":"3","final_hash":"b61ae70fda6985b9e670ddef8580fb4efad2bc2121890d784c9e43faf6d2aa4d","final_revision":"8760","first_divergence":null,"kind":"replay","oldest_baseline_tick":"2","saves_verified":[{"generation":"4","state_hash":"0ab67b1a40eff6a362f9bbd6a46f19c521454762899fc7599bc82f6378f357b2","tick":"3"},{"generation":"5","state_hash":"6068f47c7c75f1e2e9e126164313f0c70cabac6e043430ee9e03a46a81f82227","tick":"8760"}],"state_hash":"6068f47c7c75f1e2e9e126164313f0c70cabac6e043430ee9e03a46a81f82227","target_tick":"8760","ticks_compared":8757,"world_id":"cd2a6558ef097276249197751a22a9d7"}
```

判定看 `first_divergence=null`、`ticks_compared=8,757`、终态
`state_hash=6068f47c…` 与保存世界逐位相同。`baseline_tick=3` 是发完两条
命令后的快照；`oldest_baseline_tick=2` 先验证 gen4→gen5，再把 trace baseline
挪到 tick 3。`final_hash=b61ae70f…` 是回放结束重建归档边界后的 scratch 终值，
不是分叉；stderr 的 `reconstructed the archive boundary at tick 8760 (6215
durable events)` 记录的就是这次重建。

## 6. 六臂（G6）

`just test-population` **187.0 秒 exit 0 / 8 passed / 0 failed**
（[`test-population.txt`](test-population.txt)）。六条 hash 与 R78 逐位相同：

| 臂 | alive / births / deaths | `state_hash` |
|---|---|---|
| `trade_off` | 752 / 0 / 248 | `3a7f11126cbb8131ff5872d92b322057a07a129dde3150b3b480306db613a9f6` |
| `trade_on` | 1,000 / 0 / 0 | `7c8e960cef240c57daf03042eebbcadb068c4e66dcd497a373acb5b493619054` |
| `movement_on` | 1,000 / 0 / 0 | `6b0d32f5015689b931d66901c6ffab1cc67b544e97924c1a8aea1976cdc5e4b9` |
| `world_live` | 1,000 / 0 / 0 | `a0110639470d12ad8572853687146297d3875054120df06376a638725887a2c0` |
| `forage_only` | 1,000 / 0 / 0 | `629429355f35e7fc49f5a0bf603bd57db11973928807fbc8a9c54dcfe330b707` |
| `nature_live` | 1,000 / 0 / 0 | `23efd61f3fd1c0e5dfd05a4916a25d62a8e3a756d7b0413e781aa9a4735d1766` |

六臂 1,000 tick 只有 41 个世界日，没跨年边界；`P=1` 时 `SoilSystem` 与 R78
完全相同，所以 hash 不动是预期结果，不是重钉 baseline。

## 7. 门禁（G7）

| 门禁 | 结果 | 日志 |
|---|---|---|
| `cargo check --workspace --all-targets` | exit 0（首次因根导出缺失失败，补后通过） | [`check.txt`](check.txt) |
| 定向 `cargo test -p world-domain -p world-hydro -p world-sim -p app-api -p worldctl --lib` | 1,602 passed / 0 failed，exit 0 | [`test-targeted.txt`](test-targeted.txt) |
| `cargo clippy --workspace --all-targets -- -D warnings` | exit 0 / 10.39s（`large_enum_variant` 用 `Box<PlayerCommandRequest>` 修掉） | [`clippy.txt`](clippy.txt) |
| `cargo test` 全量 | **207 段 / 4,202 passed / 0 failed / 9 ignored / 1 filtered，exit 0** | [`test-all.txt`](test-all.txt)、[`test-all-exit.txt`](test-all-exit.txt) |
| `cargo fmt --all --check` | exit 0 | [`fmt-check.txt`](fmt-check.txt) |
| `just world-golden` | exit 0 / 234 向量 / 33 世界 | [`world-golden.txt`](world-golden.txt) |
| `just kernel-vectors` | exit 0 / 4,086 B / 50 向量 | [`kernel-vectors.txt`](kernel-vectors.txt) |
| `just check-generated` | exit 0 / `OK` | [`check-generated.txt`](check-generated.txt) |
| `just repo-map` + `just check-repo-map` | exit 0 / 162 行 | [`repo-map.txt`](repo-map.txt)、[`check-repo-map.txt`](check-repo-map.txt) |
| `just check-boundaries` | exit 0 | [`check-boundaries.txt`](check-boundaries.txt) |
| `just check-assets` | exit 0 | [`check-assets.txt`](check-assets.txt) |
| 144 格审计 | **16 PASS / 0 FAIL**，`D1 63 / D2 36 / D3 1 / N/A 44` | [`grid-audit.txt`](grid-audit.txt) |

## 8. 判定与边界

`S6-E4` / `S7-E4` 仍是 D2：

- 已有可复算的 USLE `P` 因子、面积加权、真实一年、回放与六臂；
- `P=10,000 → 0.50` 是模型假设，没有田间水土保持实测，也没有 `P<0.5` 档；
- 不做梯田/等高耕作/防风林实体、造价、维护与报废；
- 不做轮作、休耕、连作障碍、土壤有机质/风化；
- 不做每地块独立表土厚度，`SoilBook` 仍是每区域一个厚度；
- 不把 `improved_bp` 说成实测，也不声称区域加权等于每块地被单独侵蚀。

因此本批把 gap 从“没有水土保持措施（P=1）”收窄到“有可设置的改良度、面积
加权 P 因子与田块地力收益，但改良度—P 的映射与 0.50 下限是模型假设，缺田间
实测”。144 格整格分布不变。
