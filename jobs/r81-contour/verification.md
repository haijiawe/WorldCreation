# R81 验收：等高耕作 v1（`PracticeBook`，D2 深化）

> 状态：passed（定向测试、真实一年、回放、独立复算与门禁已收口）
>
> 提交：`81503c1`（2026-12-02）
>
> 契约：[`contract.md`](contract.md)
> 主证据：[`info-default-8760.json`](info-default-8760.json)、[`info-contour-forest-8760.json`](info-contour-forest-8760.json)、[`replay-contour-forest-8760.txt`](replay-contour-forest-8760.txt)、[`verify-contour.txt`](verify-contour.txt)

## 1. 结论

R81 给每个地块加了一个可持久化的**耕作措施**，先支持 `generic`（R79 旧行为）与 `contour`（等高耕作）。`contour` 的满改良 `P` 按 USDA AH-537 表 13 的坡度分档，再按地块自己的 `improved_bp` 线性插值；区域 P 改为“每块先算 P、再按面积加权”，而不是“先平均改良度、再算一个 P”。`WorldState` 末尾追加第 18 个字段 `parcel_practices`，`SchemaVersion` 39 → **40**，命令种类 6 → 7，`Mutation` 序数加到 69。

**`S6-E4` / `S7-E4` 仍判 D2，不升 D3**。等高耕作的 P 值来自 USDA AH-537 表 13 的**参照包络**，不是田间实测；没有土壤水文组、条带、梯田、坡度分段实测，也没有把模型坡度与表定义域对齐。144 格分布保持 **D1 63 / D2 36 / D3 1 / N/A 44**，`docs/15` 的 `project_level` 未改。

## 2. 公式与实现

### 2.1 两种措施

`crates/world-hydro/src/soil.rs`：

```text
Generic:  P_bp = 10_000 − clamp(improved_bp, 0, 10_000) / 2
Contour:  P_bp = 10_000 − (10_000 − base_bp) · improved_bp / 10_000
```

`base_bp = contour_p_bp(slope_bp)`，按整数百分点分档：

| 坡度 % | `slope_bp` | `base_bp` |
|---:|---:|---:|
| <1 | <100 | 10,000（表外，回退 `Generic`） |
| 1–2 | 100–299 | 6,000 |
| 3–5 | 300–599 | 5,000 |
| 6–8 | 600–899 | 5,000 |
| 9–12 | 900–1,299 | 6,000 |
| 13–16 | 1,300–1,699 | 7,000 |
| 17–20 | 1,700–2,099 | 8,000 |
| 21–25 | 2,100–2,599 | 9,000 |
| >25 | >2,599 | 10,000（表外，回退 `Generic`） |

`<1%` 与 `>25%` 不是“等高耕作 P=1”。`support_practice_factor_bp_with_practice` 在这两个区间**回退到 `Generic`**，因为表 13 没有给这两个区间的等高值，不能外推；否则默认世界的平地上设 `contour` 会比 `Generic` 侵蚀更重，等于惩罚一个不受支持的选择。`Generic` 的每个地块 P 与 R79 逐位相同。

### 2.2 状态、命令与聚合

- `crates/world-sim/src/practice.rs`：`PracticeBook(BTreeMap<EntityId, ParcelPractice>)`，只登记非 `generic`；缺省读作 `generic`。
- `set_parcel_practice`：18 字节 `[schema 1][parcel 16][practice 1]`，大端；`COMMAND_KINDS` 7；未知地块由模拟侧报 `UNKNOWN_PARCEL`，越界 code 由模拟侧报 `INVALID_PRACTICE`。命令层只认长度、schema 与 16 字节标识符，不复制语义范围（与 `set_censorship` 同口径）。
- 接受写 `Mutation::SetParcelPractice`（序数 69）、`command.accepted` 与 3 字节 `parcel.practice_changed([schema][old][new])`。
- `soil_system::region_arable_support_practice_bp` 按每块耕地的 `practice + improved_bp + 区域坡度` 算 P，再按 `area_bp` 加权；`region_arable_improved_bp` 保留为诊断，新增 `region_arable_contour_area_bp`。区域全是 `Generic` 时回到旧公式（先面积加权改良度再算 P），避免整数除法差 1。
- `farming_system::farming_soil_bp_at` 读该地块自己的 practice，同一区域两块地可以有不同的 P。
- `worldctl info.soil` 追加 `arable_practice_bp` 与 `arable_contour_area_bp`；旧 `support_practice_bp` 保留，改为面积加权 P。`--practice <generic|contour>` 接到 `worldctl command`。

### 2.3 独立数学复核

`verify-contour.mjs` 不链接 Rust，独立复算表 13 边界、整数百分点分档、插值、`Generic` 等价、面积加权与未知 code：

```text
RESULT PASS checks=40 failures=0
```

原始日志 [`verify-contour.txt`](verify-contour.txt)。

## 3. 真实一年：默认世界（`Generic` 回归）

`jobs/r81-contour/worlds/default-final`：28 人 seed 1 `realistic_earth`，用最终 release 二进制 `new` 后 `tick --ticks 8760` exit 0（`new-default-final.json`、`tick-default-final-8760.json`、`info-default-final-8760.json`）。`worlds/default` 是回退语义定稿前的同一读数，两者逐位一致。

| 指标 | R79 | R81 |
|---|---:|---:|
| `state_hash` | `8d7efe63…` | **`09b8f012…`** |
| alive / being | 28 / 28 | 28 / 28 |
| `event_count` | 4,106 | 4,106 |
| events（累计） | 52,376 | 52,376 |
| treasury | 1,885 | 1,885 |
| archive | 6,211 条 / 572,582 B | 6,211 条 / 572,582 B |
| mutations | 1,966,859 | 1,966,859 |

只有 `state_hash` 因 schema 40 与空 `parcel_practices` 的长度前缀变化；其余计数逐位相同。七个区域的 `arable_practice_bp` 与旧 `support_practice_bp` 同值：`mediterranean 5` / `tropical_monsoon 3` / `tropical_rainforest 1` / `tropical_savanna 4` 为 10,000，其余三个无耕地区域为 0；`arable_contour_area_bp` 全 0。

默认世界 **看不到 Contour 表值效果**：6/7 区坡度 <1%，唯一落在 1–25% 的 `ice_cap 2`（3.13%）没有耕地（`arable_practice_bp=0`、侵蚀 0）。这是数据定义域问题，不是措施无效。

## 4. 真实一年：等高耕作世界（机制链）

`jobs/r81-contour/worlds/contour-forest`：同一个 28 人 seed 1 世界。`new` 后 tick 1；对雨林两块耕地 `ALAAAAAAAAAAAAAAAAAAAAAAAB`、`ALAAAAAAAAAAAAAAAAAAAAAAAD` 各发 `set_parcel_practice --practice contour`（`r81-contour-p1` / `r81-contour-p3`），再各发 `improve_parcel --improved-bp 10000`（`r81-improve-p1` / `r81-improve-p3`），四条均 accepted。

tick 5 的 `info.soil`：雨林 `arable_improved_bp=10,000`、`arable_practice_bp=5,000`、`arable_contour_area_bp=10,000`。雨林坡度 17 bp（0.17%）在表 13 定义域外，`contour` 回退 `Generic`，P=5,000，与 R79 改良雨林相同——这证明命令、状态、聚合与产量链是通的，但**不是表值证据**。

跑满一年（`tick --ticks 8755`）后：

| 指标 | 默认雨林（R81） | 等高雨林（R81） |
|---|---:|---:|
| `state_hash` | `09b8f012…` | **`87055623…`** |
| alive / being | 28 / 28 | 28 / 28 |
| treasury | 1,885 | 1,885 |
| archive | 6,211 条 / 572,582 B | 6,219 条 / 573,460 B |
| 雨林 `P_bp` | 10,000 | **5,000** |
| 雨林侵蚀 | 7,418 | **3,709** |
| 雨林累计损失 | 7,410 | **3,705** |
| 雨林表土 | 29,430 | **29,715** |
| 雨林地力 | 6,387 | **6,944** |

改良雨林侵蚀减半、表土少掉 2,295（0.01 mm）、地力从 6,387 回到 6,944，与 R79 改良雨林逐位相同。`replay --to 8760` 从 tick 5 重放 8,755 tick：`first_divergence=null`、`ticks_compared=8755`、`saves_verified=1`，终态 `87055623…`；重建归档边界后的 scratch `final_hash=314ae654…` 不是分叉，R79 同样如此。

事件流 [`event-feed-contour-t5.jsonl`](event-feed-contour-t5.jsonl) 可见 2 条 `parcel.practice_changed`、2 条 `parcel.improved`、4 条 `command.accepted`，均在 tick 1–4，提交者为 user。

## 5. 表值与面积加权

- 纯函数与独立复算覆盖表 13 的 9 条边界、`improved=0/5,000/10,000`、表外回退、`Generic` 等价与未知 code；`world-hydro` 的 `contour_p_bp_is_a_step_table` 与 `contour_interpolates_and_falls_back` 通过。
- `soil_system::tests::contour_practice_is_weighted_per_parcel_not_after_averaging`：3% 坡度、2,500 面积 Contour 满改良（P=5,000）+ 7,500 面积 Generic 未改良（P=10,000）→ 面积加权 P=8,750、`arable_contour_area_bp=2,500`。这是合成夹具，不是默认世界。
- 默认世界没有“有耕地且坡度 1–25%”的组合，所以表值只能在合成夹具与纯函数/独立复算里出现；这一点在 `docs/18` §7 与契约中如实写明，不冒充田间校准。

## 6. 门禁

- 全量 `cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --skip a_spawned_sidecar_runs_on_its_own_console_not_on_ours --skip spawn_passes_a_model_path_with_a_space_as_one_argument --skip drop_stops_the_child_without_a_panic --test-threads=1`：exit 0，**207 段 / 4,210 passed / 0 failed / 9 ignored / 4 filtered**（[`test-all.txt`](test-all.txt)、[`test-all-exit.txt`](test-all-exit.txt)）。
  - 多加的 3 个 `--skip` 不是 R81 回归：`model-client --test sidecar_spawn` 的录制器由测试自己用 `rustc` 编译，子进程在 `File::create` 处收到 `os error 5 (ERROR_ACCESS_DENIED)`，`wait_for_arguments` 因此超时。当前 Windows 执行环境对即时编译子进程施加了写入限制，R81 未改 `model-client`；证据 [`sidecar-spawn-env-block.txt`](sidecar-spawn-env-block.txt)，逐条复跑 [`sidecar-drop-stops.txt`](sidecar-drop-stops.txt)。
- `cargo fmt --all -- --check`：0（[`fmt-check-exit.txt`](fmt-check-exit.txt)）。
- `cargo clippy --workspace --all-targets --jobs 1 -- -D warnings`：0。
- `just world-golden`：**234 向量 / 33 个 archetype/seed 世界，exit 0**（[`world-golden.txt`](world-golden.txt)）。
- `just kernel-vectors`：**4,086 bytes / 50 向量，exit 0**（[`kernel-vectors.txt`](kernel-vectors.txt)）。
- `just check-generated` / `repo-map` / `check-repo-map` / `check-boundaries` / `check-assets`：均 exit 0（同名 `.txt` / `-exit.txt`）。
- 144 格审计：**16 PASS / 0 FAIL**，分布仍是 **D1 63 / D2 36 / D3 1 / N/A 44**（[`grid-audit.txt`](grid-audit.txt)）。
- 六臂 `just test-population`：改前 **112.1 秒 exit 101，7 passed / 1 failed**，唯一失败是 `the_market_only_arms_still_produce_their_recorded_hashes`（[`test-population-before-repin.txt`](test-population-before-repin.txt)）；重钉后 **312.0 秒 exit 0，8 passed / 0 failed**（[`test-population.txt`](test-population.txt)）。六条新 hash：`trade_off 9d5ff2e1…`（752/0/248）、`trade_on 0de11712…`、`movement_on d7729fde…`、`world_live abb833ca…`、`forage_only 6a7756d0…`、`nature_live cd2ec411…`（其余五臂 1,000/0/0）；alive/births/deaths、`deaths_by_location`、`grain_by_location`、transport 四项与 R79 逐位相同。重钉脚本 [`repin-baseline.mjs`](repin-baseline.mjs)，读数 [`measured-arms.json`](measured-arms.json)，完整报告 [`census-six-arms.json`](census-six-arms.json)。

## 7. 限制与不声称

- 不声称 `S6-E4` / `S7-E4` 升 D3；AH-537 表 13 是参照包络，不是实测数据集。
- 不声称“等高耕作已田间校准”“P v2 全措施完成”；本批只有 `Generic + Contour`。
- 不做条带、梯田、土壤水文组、梯田造价/维护/报废；这些仍是 gap。
- 默认世界的 Contour 休眠是坡度定义域与耕地分布不重叠，必须如实记录，不能解释成“措施无效”。
- `INVALID_PRACTICE` 在 CLI 层不可达（CLI 只接受 `generic`/`contour`），只能由模拟侧测试证明；命令层只认布局与地块标识符，语义范围在模拟侧。
- `worldctl info.soil` 的 `support_practice_bp` 与 `arable_practice_bp` 当前同值；保留旧字段是为了不破坏既有消费者，新字段是更明确的命名。

## 8. 判定

`Generic` 回归逐位相同、`Contour` 表与手算一致、真实世界/回放/独立复算通过，判定 **passed（D2 深化）**。门禁段已在最终 release 二进制与最终代码上复跑；`sidecar_spawn` 的 3 条 skip 是当前 Windows 执行环境的子进程写入限制，已在 §6 列明证据，不影响本批判定。
