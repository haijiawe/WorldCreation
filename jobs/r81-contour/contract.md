# R81 契约：等高耕作 v1（`PracticeBook`，D2 深化，不升 D3）

状态：**passed**（2026-12-02，提交 `81503c1`；验收见 [`verification.md`](verification.md)）
设计格：`S6-E4` / `S7-E4`
前置：R48（USLE）、R76（坡度）、R77（坡度→`LS`）、R78（表土）、R79（改良度→`P`）、R80（E4 D3 审计）
R80 结论：整格 E4 无 D3 路径；本批只做 `P` 子机制的 D2 深化，不声称 D3。

## 1. 为什么做

R79 的 `P = 10_000 − improved_bp/2` 有三个已知问题：

1. **不看坡度**：同一 `improved_bp=10_000` 在 1% 和 25% 坡上都给 `P=0.50`；
2. **不看措施类型**：不知道这 10,000 是等高耕作、条带还是梯田；
3. **与 USDA AH-537 表 13 的包络对不上**：表 13 的等高耕作在 1–2% 是 0.60、3–8% 是 0.50、9–25% 是 0.60–0.90（R80 已记录，`jobs/r80-e4-d3-audit/compare-p-factor.txt`）。

R81 只解决第 1、2 个问题的一半：加一个**可持久化的措施类型**，先支持 `Generic`（R79 旧行为）与 `Contour`（等高耕作）；`Contour` 的满改良 `P` 按 USDA AH-537 表 13 的坡度分档。**不做条带、梯田、土壤组、田间实测校准**；这些仍是 gap。

## 2. 语义

### 2.1 状态

`WorldState` 末尾追加：

```text
parcel_practices: PracticeBook
```

`PracticeBook` 是 `BTreeMap<EntityId, ParcelPractice>`，只登记非 `Generic` 的地块；缺省读作 `Generic`。`SchemaVersion` 39→40（postcard 按字段顺序编码，旧快照一律拒绝）。

`ParcelPractice` 编码为一个 `u8`：

| code | 名称 | 含义 |
|---:|---|---|
| 0 | `generic` | R79 旧行为，`P=10,000−improved/2` |
| 1 | `contour` | 等高耕作，`P` 按坡度表插值 |

只支持 0/1；越界 code 由模拟侧在应用命令时拒绝 `INVALID_PRACTICE`（命令层只认布局与 16 字节地块标识符，不复制语义范围）。未来加条带/梯田必须另升 schema，不预留未实现代码。

### 2.2 `P` 公式

`improved_bp` 仍是 0…10,000 的“改良强度”。对 `Contour`：

```text
base_bp = contour_p_bp(slope_bp)          // 表 13 的满改良 P
P_bp  = 10_000 − (10_000 − base_bp) × improved_bp / 10_000
```

- `improved_bp=0` → `P=10,000`（没有改良）；
- `improved_bp=10,000` → `P=base_bp`；
- 中间线性，整数向下取整；结果夹到 0…10,000。

`<1%` 与 `>25%` 是表 13 的定义域外：`contour_p_bp` 返回 10,000 表示“没有表值”，
`support_practice_factor_bp_with_practice` 在这两个区间**回退到 `Generic`**，而不是把
等高耕作当成 `P=1`。回退是“这项措施不适用”，不是“玩家投入的改良度无效”；否则在默认
世界的平地上设 `contour` 会比 `Generic` 侵蚀更重，等于惩罚一个不受支持的选择。

`contour_p_bp` 的坡度分档（`slope_bp` 是百分比的万分之一，即 100 = 1%；按整数百分点分档，
1.00–2.99% 读作 1–2%，3.00–8.99% 读作 3–8%，以此类推）：

| 坡度 % | `slope_bp` | `base_bp` |
|---:|---:|---:|
| <1 | <100 | 10,000（表 13 无定义，不做） |
| 1–2 | 100–299 | 6,000 |
| 3–5 | 300–599 | 5,000 |
| 6–8 | 600–899 | 5,000 |
| 9–12 | 900–1,299 | 6,000 |
| 13–16 | 1,300–1,699 | 7,000 |
| 17–20 | 1,700–2,099 | 8,000 |
| 21–25 | 2,100–2,599 | 9,000 |
| >25 | >2,599 | 10,000（超出表定义域，不做） |

`<1%` 与 `>25%` 返回 10,000 是**有意保守**：表 13 没有给这两个区间的等高耕作值，不能外推。
调用方在这两个区间回退到 `Generic`，所以默认世界 6/7 区坡度 <1% 时 `Contour` 与 `Generic`
得到同一个 `P`；这不是 bug，是 R80 已记录的“模型坡度与表定义域不重叠”。

`Generic` 的公式与 R79 逐位相同：

```text
P_bp = 10_000 − clamp(improved_bp,0,10_000)/2
```

### 2.3 区域与地块

- `soil_system` 不再用“面积加权改良度 → 一个 P”。它按**每块耕地自己的 practice + improved_bp + 区域坡度**算出 `P`，再按 `area_bp` 加权成区域 `P`。这是非线性函数的正确聚合，不能先平均改良度再算 P。
- `region_arable_improved_bp` 保留为诊断（面积加权改良度）；新增
  `region_arable_support_practice_bp`（面积加权 `P`）与
  `region_arable_contour_area_bp`（等高耕作面积占比，0…10,000）。
- `farming_system::farming_soil_bp_at` 读该地块自己的 practice，而不是区域平均；同一区域两块地可以有不同的 `P`。
- `worldctl info.soil` 追加 `arable_practice_bp` 与 `arable_contour_area_bp`；原 `arable_improved_bp`、`support_practice_bp` 保留。

## 3. 命令

新增 `set_parcel_practice`，不改 `improve_parcel` 的 19 字节布局：

```text
[schema 1][parcel 16][practice 1]   共 18 字节，大端
```

- `COMMAND_KIND_SET_PARCEL_PRACTICE="set_parcel_practice"`，`COMMAND_KINDS` 6→7；
- `SET_PARCEL_PRACTICE_PAYLOAD_LEN=18`，`MAX_PARCEL_PRACTICE_CODE=1`；
- 解码只认长度/schema/16 字节标识符；未知地块由模拟侧拒绝 `UNKNOWN_PARCEL`，越界 code 由模拟侧拒绝 `INVALID_PRACTICE`（与 `set_censorship` 同口径，命令层不复制语义范围）；
- 接受写 `Mutation::SetParcelPractice` + `command.accepted` + 3 字节 `parcel.practice_changed`（`[schema][old][new]`）；
- `Mutation` 序数 69（R78 的 `SetSoilDepth=68` 之后），不重编号；
- app-api `PlayerCommandRequest.practice: Option<String>`，接受 `generic`/`contour`；worldctl 加 `--practice`。

`set_parcel_practice` 只改措施类型，不改 `improved_bp`；要满改良仍要另外发 `improve_parcel 10_000`。这是故意的：措施类型和改良强度是两个事实，分开可解释、可回放。

## 4. 不做什么

- 不做条带 `strip`、梯田 `terrace`、等高沟垄规格、土壤水文组、梯田造价/维护/报废。
- 不做真实田间校准；USDA 表 13 是**明确参照**，不是实测数据集。R81 仍 **D2**，不升 D3。
- 不改 `docs/15` 的 `project_level`；`S6-E4`/`S7-E4` 仍 D2。
- 不改 `improved_bp` 的 19 字节命令；旧命令日志仍可解码。
- 不把默认世界没有 `Contour` 效果解释成“措施无效”；这是坡度定义域问题，必须如实写。

## 5. 验收

### 5.1 定向测试

- `world-hydro`：`contour_p_bp` 9 个边界；`with_practice` 的 `improved=0/5,000/10,000`；`Generic` 与 R79 逐位相同；越界夹取；单调不增。
- `world-sim`：`PracticeBook` 缺省/写入/删除/未知 code；`WorldState` schema 40 往返；`SetParcelPractice` applier 接受/未知地块/越界；命令接受/拒绝/事件载荷；`soil_system` 面积加权 P（两块地不同 practice）；`farming_soil_bp_at` 读地块 practice。
- `app-api` / `worldctl`：18 字节 payload 往返、`generic`/`contour` 解析、未知名称拒绝、`--practice` 解析。
- 旧 `Generic` 世界：所有 `improved_bp` 非零的地块若未设 practice，`P` 必须与 R79 逐位相同；这是回归门禁。

### 5.2 真实世界

- 默认 28 人 seed 1 一年 8,760：`Generic` 空 `PracticeBook`，除 schema/序列化导致的 hash 变化外，alive/being/events/treasury/archive 计数与 R79 逐位相同；`info.soil` 的 `arable_practice_bp` 等于旧 `support_practice_bp`。
- 等高耕作世界：选一个**有耕地且坡度落在 1–25%** 的默认区域（先查 `ice_cap` 是否有 ARABLE 地块；若没有，用测试夹具证明机制，并在真实世界证据里写明“默认世界无此组合”）。对每块 ARABLE 发 `set_parcel_practice contour` + `improve_parcel 10_000`，跑一个世界年；`arable_contour_area_bp=10,000`、`arable_practice_bp=base_bp`、侵蚀按 `base_bp/10,000` 下降。
- `worldctl replay --to 8760` 从命令后 tick 重放，`first_divergence=null`，终态与保存逐位相同；事件/命令日志/提交者审计对账。

### 5.3 门禁

- 全量 `cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --skip a_spawned_sidecar_runs_on_its_own_console_not_on_ours --skip spawn_passes_a_model_path_with_a_space_as_one_argument --skip drop_stops_the_child_without_a_panic --test-threads=1` exit 0，实测 **207 段 / 4,210 passed / 0 failed / 9 ignored / 4 filtered**；4 filtered 中 3 条是 `model-client --test sidecar_spawn` 的当前 Windows 子进程写盘环境阻塞（证据 `sidecar-spawn-env-block.txt`），不是 R81 回归。新增测试后基线已重记到 4,210。
- `cargo fmt --all --check` 0；`cargo clippy --workspace --all-targets -- -D warnings` 0。
- `just world-golden`、`just kernel-vectors`、`just check-generated`、`just repo-map` + `check-repo-map`、`check-boundaries`、`check-assets` 全 0。
- 144 格审计 **16 PASS / 0 FAIL**，分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**。
- 六臂 `just test-population`：重钉前 112.1 秒 exit 101（7 passed / 1 failed，唯一失败为旧 hash），`node repin-baseline.mjs` 后 312.0 秒 exit 0 / 8 passed；schema 40 只换六条 hash，alive/births/deaths、逐地点、粮食、运输与 R79 逐位相同（默认 `Generic`，行为不变）。

## 6. 回滚

代码回滚到 `cfb2ee6` 即可；schema 40 快照不向后兼容是预期。R81 的所有证据在 `jobs/r81-contour/`，不放进 `.tmp` 提交。

## 7. 判定

R81 完成时写 `verification.md`：如果 `Generic` 回归逐位相同、`Contour` 表与手算一致、真实世界/回放/门禁全过，则 **passed（D2 深化）**；任何一项不成立就保持 in_progress，不写“已完成”。

**不许写**：“E4 升 D3”“等高耕作已田间校准”“P v2 全措施完成”。本批只完成 `Generic + Contour`，且 USDA 表是参照不是实测。
