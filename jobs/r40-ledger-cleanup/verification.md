# R40 验收：R12/R13 收口复核、文档基线与六臂重钉

- 日期：2026-11-30
- 状态：**passed**
- 代码改动：**无**（`crates/**` 零改动；只改 `tests/population/baseline.json` 与四份文档）
- schema：**33**（不变）、`GeneratorVersion` 4（不变）
- 契约：[`contract.md`](contract.md)

## 1. 本批做了什么

| 项 | 结果 |
|---|---|
| 六臂重钉 | 先实测、逐位核对计数，只换 6 条 `state_hash`；`just test-population` **173.1 秒 exit 0** |
| R13 遗留项（debug 一年） | debug 8,760 tick **148.96 秒**，`state_hash=5ddcfcc0…` 与 R38 release 逐位一致，28 alive / 28 being |
| R12 收口复核 | 三条 partial 理由逐条找到承接者，`docs/13` 状态 `partial`→`passed`，剩余缺口转 `OPEN-44` |
| R13 收口复核 | `docs/13` 状态 `partial`→`passed`，OPEN-43 引用 R14 |
| `docs/14` 顶部 | R0–R39 已收口、schema 33、206 段 / 4,004 passed |
| `docs/16` | 队列表补 R33–R40；`just test-population` 从「跑它会红」改回「173.1 秒 exit 0」 |

## 2. 六臂重钉

### 2.1 重钉前为什么红

R35 给 `CityReference` 末尾追加 `utc_offset_minutes`（schema 31→32）、R38 给 `Physical` 末尾追加 `celestial`（schema 32→33）。两次都改快照字节，但都没复跑六臂，所以 `tests/population/baseline.json` 里的 6 条 `state_hash` 还是 R29–R31 时代的值。

第一次跑（`.tmp/r40-test-population-1.txt`，92.0 秒）结果：

- `the_market_only_arms_still_produce_their_recorded_hashes` **失败**（6 条哈希都不匹配，预期内）
- `every_arm_stays_inside_the_committed_baseline_bands` **通过**

也就是说：**只有哈希变了，band 里的每一个计数都没变**。这正是重钉的前提条件，不是「跑红了就改基线」。

### 2.2 计数逐位核对（重钉的依据）

| 项 | 实测 | 与 R18 基线 |
|---|---|---|
| `alive/births/deaths` | `trade_off` 746/0/254；其余五臂 988/0/12 | 逐位一致 |
| `deaths_by_location` | 六臂完全一致（14 地点分布） | 逐位一致 |
| `grain_by_location` | 六臂各自在 band 内 | 一致 |
| `transport`（shipped/delivered/burned/levy） | trade_off 0/0/0/0；trade_on 36138/32389/3749/789；movement_on 36518/32941/3577/681；world_live 31052/28187/2865/50；forage_only 30456/27412/3044/50；nature_live 34712/31402/3310/813 | 一致 |

### 2.3 重钉内容

`jobs/r40-ledger-cleanup/repin-baseline.mjs` 只做三件事：

1. 把首次红输出复制为 `test-population-before-repin.txt`（证据留档）；
2. 改 6 条 `state_hash`；
3. 在 `reason` 与 `measured_from` 末尾追加一段 R40 说明，并把 `job` 字段改为 `r40-ledger-cleanup`。

**`bands`、`tolerance`、`transport`、`grain` 的锚点值一个数都没动**，可用 `git diff tests/population/baseline.json` 逐行核对。

| arm | 旧 `state_hash` | 新 `state_hash` | 计数 |
|---|---|---|---|
| trade_off | `968d8fc4…` | `94cc8440…` | 746/0/254 |
| trade_on | `e0b9ee69…` | `fa2c9fff…` | 988/0/12 |
| movement_on | `f465d32f…` | `2805b8cc…` | 988/0/12 |
| world_live | `c3a76527…` | `24b79453…` | 988/0/12 |
| forage_only | `fa0ebe85…` | `40095935…` | 988/0/12 |
| nature_live | `43babede…` | `f65b7fd8…` | 988/0/12 |

重钉后复跑：**173.1 秒，exit 0**（`.tmp/r40-test-population-2.txt`，末尾 `test-population: 173.1 s wall, exit 0`）。

## 3. R13 遗留项：debug 一年实测

R13 的 `verification.md` §8 记着「**未验证**：debug 8,640 tick 墙钟」。本批补跑：

```text
cargo run -q -p worldctl --bin worldctl -- new --world-dir .tmp/r40-debug-year2 \
  --seed 1 --archetype realistic_earth --beings 28
  → world_id cd2a6558… / world_name 类地世界 / tick 0 / state_hash 1b952df4…
cargo run -q -p worldctl --bin worldctl -- tick --world-dir .tmp/r40-debug-year2 --ticks 8760
  → 148.96 秒
  → tick 8760 / state_hash 5ddcfcc0…
  → 28 alive / 28 being / 14 location / 7 city / treasury 1758
  → events 4,069 / archive 8,674 条 / 789,080 字节 / payload 475,386 字节
  → species_count 128 / health 全零（active 0、disease_deaths 0）
```

对照 R38 的 release 读数（`jobs/r38-celestial/verification.md` §2）：同 `state_hash=5ddcfcc0…`、同 28 alive / 28 being、同 events 4,069、同 payload 475,386 字节、同 treasury 1758。

**这条比「补一个墙钟」更有价值**：debug 与 release 产出**逐位相同**的 `state_hash`，说明这 8,760 tick 的路径没有依赖构建模式的浮点差异或未定义行为——直接支撑「同一构建、同一初始快照、同一输入 → 同一快照哈希」这条红线。

## 4. 偏差：`--name` 会改世界

本批第一次跑用了 `--name r40debug`，得到 `world_id=7c04c158…`、初始 `state_hash` 不是 `1b952df4…`、一年后 **27 alive** / `09ad77bb…`。去掉 `--name`（默认 `类地世界`）后逐位对上 R38。

原因是 `world_name` 参与 `world_id` 派生，而 `world_id` 进入 RNG 分流；名字不同 → 孩子不同。这不是 bug，但**任何「与 R38 对照」的实测都不能带自定义 `--name`**，否则对不上。第一次的失败读数留在 `.tmp/r40-debug-year/`，只作偏差证据，不进基线。

## 5. R12 收口复核（依据）

`jobs/r12-population-real-rates/verification.md` §7/§9 列的 partial 理由，逐条核对承接者：

| R12 当时的理由 | 承接者 | 现状 |
|---|---|---|
| 8,640 tick release 91.85 秒，超 `<60 秒` | R13 会话日裁剪 → 24.47 秒；R19 365 天默认年 8,760 tick → 23.22 秒 | 已达成 |
| 5 个死亡中第 5 条未逐条归因 | R13 读完整 `narrative-archive.bin`：5 死全部 `system:33` 探险死，人口率死亡 0 | 已归因 |
| 无分年龄生育/生命表/家庭户/迁移 | R25 ASFR 形状、R26/R27 户与家庭 v1、R29 疾病/孕产妇/婴儿 | 形状已补；**真实生命表与多年校准仍缺 → `OPEN-44`** |

所以 R12 按「人口口径与一年回放」收口为 passed。**不代表人口现实率全部做完**：真实生命表、家庭户迁移、多年人口校准仍是 `OPEN-44`，`S6-E7` 仍 D2，`CAP-050` 仍「部分」。

## 6. R13 收口复核（依据）

R13 的 partial 理由两条：

| 理由 | 承接者 | 现状 |
|---|---|---|
| 12×720 分块与 one-shot 人口不一致（8 alive vs 24 alive） | R14 归档折叠镜像 | 同 `state_hash=d3be17a4…`、档案 `mismatches=0`，OPEN-43 已关闭 |
| 探险死亡 5/28 远高于现实量级 | R15 关闭默认自动下探 | 默认年 0 条 `dungeon_delved` |
| debug 8,760 tick 未复测 | **本批** | 148.96 秒、`5ddcfcc0…`（§3） |

R13 按「默认年性能」收口为 passed。`CAP-032`/`S6-E5` 仍 D1（物种/生态，不在 R13 范围）。

## 7. 文档改动

| 文件 | 改动 |
|---|---|
| `docs/13-world-engine-core-rewrite.md` | R12 段：状态 `partial`→`passed（R12 范围；R40 收口复核）` + 追加「收口复核（R40）」；R13 段同；历史正文未动 |
| `docs/14-execution-spec-v2.md` | 顶部状态行：R0–R39 已收口、R32 待恢复（R45）；新增「当前基线」行（schema 33 / 206 段 / 4,004 passed） |
| `docs/16-remaining-work-queue.md` | 标题日期改 2026-11-30；R32 行改「待恢复」；新增 R33–R39、R40 两行；`just test-population` 改回「173.1 秒 exit 0」 |
| `docs/06-feature-matrix.md` | `CAP-050` 单元格追加 R40 段，说明 R12/R13 已收口、CAP-050 仍「部分」的原因只剩 OPEN-44 |
| `AGENTS.md` | §0 追一句 R40 |

## 8. 门禁

| 命令 | 结果 |
|---|---|
| `just test-population` | **exit 0**，173.1 秒（重钉后） |
| `cargo fmt --all -- --check` | **exit 0** |
| `cargo clippy --workspace --all-targets -- -D warnings` | **exit 0** |
| `cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` | **exit 0**，381.2 秒，**206 段 / 4,004 passed / 0 failed / 9 ignored / 1 filtered**（R38 后是 205 段 / 4,002；R39 新增 `rain_distribution_replay.rs` 一个测试文件、2 条测试，本批没有新增测试） |
| `just check-generated` | **exit 0**（`contracts-gen: OK`） |
| `just check-repo-map` | **exit 0**（159 行，与生成器字节一致） |
| `just check-boundaries` | **exit 0**（354 个 `.rs`、0 IO 站点；257 个 UI 源文件、0 直接写世界） |

## 9. 未验证 / 剩余风险

- **未验证**：六臂之外的 1000 人档（R32 的 `7a32aff3…` 是 schema 31，本批没重跑）；`just verify` 全套（ruff 环境问题，见 AGENTS.md §4.1）。
- **剩余风险**：`--name` 影响世界的现象只在 R40 记录，没有专门的契约约束；将来做「可复现实验」批次时应把 `world_name` 纳入实验配置的必填项。
- **不改变**：`S6-E7` 仍 D2、`CAP-050` 仍「部分」、OPEN-44 仍开着。
