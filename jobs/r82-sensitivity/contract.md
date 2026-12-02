# R82 契约：敏感度工具 v1（土壤侵蚀链，OPEN-49 首个工具，E15 仍 D1）

状态：**passed**（2026-12-02，提交 `db46851`；实现、独立复算与全量门禁见 [`verification.md`](verification.md)）
设计格：`S6-E15` / `S7-E15`（横切：验证/校准/不确定性）
前置：R48（土壤剖面与 USLE）、R76（坡度）、R77（`LS`）、R78（表土）、R79（`P`）、R80（E4 无 D3）、R81（等高耕作）
本批性质：**只读分析工具 + 独立复算**；不改 `WorldState`、不改 `SchemaVersion`、不改 `state_hash`、不改六臂基线、不改 144 格等级。

## 1. 为什么做

`docs/09` 的 **OPEN-49** 写明：全仓没有误差预算、参数敏感度扫描、误差传播链与不确定度报表。R80 判定 E4 无 D3 路径后，R81 又给 `P` 加了 USDA AH-537 表 13 这一层参照——这些数字到底有多“咬”结果，目前只能靠单点读数猜。

R82 先交付**第一个可复算的敏感度工具**：对 `A = R · K · LS · C · P` 这条已经出货的土壤侵蚀链做 one-at-a-time（OAT）扰动，给出：

1. 每个参数 ±10% 时年侵蚀量、侵蚀后地力、耕地地力的变化；
2. 归一化弹性系数（无量纲），并按绝对值排序；
3. 当前侵蚀率下，表土从 300 mm 降到 200 mm / 50 mm 各需多少年；
4. 同一套结果的人类可读表与 CSV，供独立脚本复算。

它回答的是“这个数字有多准”的第一层：**模型内部参数敏感度**。它不回答真实世界误差，也没有跨尺度误差传播或置信区间，所以 **E15 仍是 D1，不升 D2/D3**；OPEN-49 只从“完全没有工具”收窄为“有一个链条的 OAT 工具”。

## 2. 语义

### 2.1 通用 OAT 引擎

新增 `world_hydro::sensitivity`，核心是一个与领域无关的纯函数：

```text
one_at_a_time(parameters, delta_bp, model) -> SensitivityReport
```

- `parameters: &[Parameter]`：每个参数有稳定名字与基准整数值；
- `delta_bp`：对称扰动幅度，`1_000` = ±10%；夹到 `0…10_000`；
- `model: Fn(&[i64]) -> i64`：按参数向量算一个标量输出；
- 对每个参数单独把基准值乘以 `(10_000 ± delta_bp) / 10_000`，其余参数保持基准；参数值夹到 `>= 0`；
- 输出 `SensitivityRow`：基准值、低/高值、低/高输出、弹性系数；
- 弹性系数定义为

```text
E = (Δ输出 / 基准输出) / (Δ参数 / 基准参数)
```

对称扰动下 `Δ参数/基准参数 = delta_bp / 10_000`，所以

```text
E_bp = (高输出 − 低输出) × 10_000 × 10_000 / (2 × 基准输出 × delta_bp)
```

以基点表示（`10_000` = 1.0）。基准输出为 0、参数基准值为 0、`delta_bp=0` 或输出跨度为 0 时，弹性系数写 `None`，不制造 `0/0`。

参数可以带 `(min, max)` 界；基准值与扰动值都夹进界内。参数在界上被夹住时（例如 `P=10,000` 再往上扰动），用**未夹住的一侧做单边弹性**：

```text
E_bp = (基准输出 − 低输出) × 10_000 × 10_000 / (基准输出 × delta_bp)
```

否则对称差分只反映能动的一侧，会把 `P` 的弹性系数错误地减半。`one_at_a_time` 是 `(0, i64::MAX)` 的无上界特例；土壤链用 `one_at_a_time_bounded` 把 `C`、`P` 夹在 `0…10_000`。

这是**一阶局部敏感度**，不是全局方差分解，也不是置信区间；结果依赖基准点，必须与基准点一起读。

### 2.2 土壤链预设

新增 `erosion_sensitivity(input)`，只读 `SoilProfile` 与 R77/R78/R79/R81 的纯函数：

- 参数五个：`R`（年降雨侵蚀力）、`K`（可蚀性 ×1e4）、`LS`（坡度坡长 ×1e4）、`C`（未覆盖度 = `10_000 − cover_bp`）、`P`（水土保持因子 ×1e4）；
- 基准 `R = rain_erosivity(profile.annual_precip_mm)`；
- 基准 `K = profile.erodibility_k_x1e4`；
- 基准 `LS = slope_length_factor_bp(slope_bp)`；
- 基准 `C = 10_000 − clamp(cover_bp, 0, 10_000)`；
- 基准 `P` 由调用方传入（`10_000` = 不设措施；`contour` 由 R81 的表 13 与 `improved_bp` 算出）；
- 输出 `A = R·K·LS·C·P`，单位 `0.01 t/(ha·yr)`，与 R77/R81 的整数公式**逐位一致**；
- 侵蚀后地力 `fertility_after_loss_bp(profile, A)`：`penalty = min(4_000, A/5)`，`fertility × (10_000 − penalty) / 10_000`，把 R48/R77 的折减逻辑抽成可复用纯函数，旧包装保持逐位不变；
- 耕地地力再乘 `topsoil_depth_factor_bp(topsoil_mm_x100)`；
- 表土年损失 `annual_topsoil_loss_mm_x100(A)`；
- 阈值年数：从当前厚度到 200 mm / 50 mm，按 `ceil((当前 − 目标) / 年损失)`；已经低于目标返回 `Some(0)`；年损失为 0 返回 `None`（不是“无限年”的假数）。

`climate_code` 表外返回 `None`，与 `profile_for_climate` 同口径；不猜一个默认土壤。

### 2.3 输出

`ErosionSensitivityReport` 至少含：

```text
climate_code, slope_bp, cover_bp, practice_bp, improved_bp,
base_loss_x100, base_fertility_bp, base_farming_soil_bp,
annual_topsoil_loss_mm_x100, years_to_shallow, years_to_minimum,
rows[5] { parameter, base_value, low_value, high_value,
          low_loss_x100, high_loss_x100, loss_elasticity_bp,
          low_fertility_bp, high_fertility_bp, fertility_elasticity_bp }
```

`rows` 的顺序固定为 `R, K, LS, C, P`；CLI 可以按 `|弹性|` 排序展示，但 CSV 保留固定顺序，方便复算。

## 3. CLI

在 `crates/world-hydro/src/bin/hydroctl.rs` 增加子命令：

```text
hydroctl sensitivity [选项]
```

选项：

| 选项 | 默认 | 含义 |
|---|---|---|
| `--climate CODE` | 全部 15 档 | 单档详细输出；省略时打印 15 档汇总表 |
| `--slope-bp BP` | `300` | 坡度，`300` = 3.00% |
| `--cover-bp BP` | `8000` | 地面覆盖度，`8000` = 耕地 `C=0.20` |
| `--practice generic\|contour` | `generic` | 措施类型 |
| `--improved-bp BP` | `0` | 改良强度，仅 `contour` 有意义 |
| `--topsoil-mm-x100 N` | `30000` | 当前表土厚度，`30000` = 300.00 mm |
| `--delta-bp BP` | `1000` | 扰动幅度，`1000` = ±10% |
| `--format table\|csv` | `table` | 表格或 CSV |

- 无 `--climate` 且 `--format csv`：输出 15 档 × 5 参数的明细 CSV，每行带 `climate_code`，不做“只能单档”的限制；
- 参数越界（气候码、坡度、覆盖、改良、表土、扰动幅度）由 CLI 报错并以非 0 退出，不静默夹取；纯函数层仍保留夹取，防止坏输入生成负数；
- CSV 只写固定表头与数据行，不写注释行；`None` 写空字段；
- 表格的人类可读列包含 `years_to_shallow` / `years_to_minimum`，`None` 显示 `-`；
- 不引入 `clap`、`serde_json` 或新依赖；参数解析与 CSV 拼接用标准库。

## 4. 不做什么

- 不改 `WorldState`、`SchemaVersion`、`GeneratorVersion`、快照格式、`Fingerprint`、RNG、tick 或系统调度。
- 不改 `docs/15` 的 `project_level`；`S6-E15` / `S7-E15` 仍 **D1**。只把 `gap` 从“全仓没有工具”改成“已有土壤链 OAT 工具，仍无跨尺度误差传播/置信区间/全局方差分解”。
- 不把 OAT 弹性系数说成“参数误差”或“置信区间”；它只是基准点附近的局部敏感度。
- 不做全局方差分解（Sobol/Morris）、蒙特卡洛、参数先验、误差传播链或不确定度报表。
- 不做政治/人口/水文其他链条的预设；这些留给后续批次，避免一个批次把“工具”说成“全仓 E15 已完成”。
- 不改 R48–R81 的任何世界行为与读数；本批应做到 `git diff` 只有新模块、CLI、测试、证据与文档。

## 5. 验收

### 5.1 通用引擎

- 线性模型 `y=2a+3b`：`a=10,b=20` 时 `E_a=2,500bp`、`E_b=7,500bp`；
- 乘法模型 `y=a·b`：两个参数弹性都是 `10,000bp`；
- 饱和模型 `y=min(a,100)`：`a=100` 时 `E=5,000bp`（上侧被截断）；
- 基准输出 0、参数 0、`delta=0`：弹性 `None`，低/高值相等；
- 参数值不为负，输出行顺序与输入一致。

### 5.2 土壤链

- `annual_loss_from_factors` 与 R77/R81 的旧路径逐位一致（至少 15 档 × 3 个坡度 × 3 个 `P`）；
- 五个参数名与顺序固定；`P=10,000` 时 `P` 行基准值为 10,000，上侧被界夹住，按单边弹性应接近 1（不是 0.5）；`P=5,000` 时年侵蚀正好是 `P=10,000` 的一半；
- `fertility_after_loss_bp` 与 R48/R77 的旧包装逐位一致；
- 3% 坡度、耕地覆盖、`generic` 下 `R/K/LS/C` 的侵蚀弹性都接近 1（整数舍入容差 ±50bp），`P` 在 `P=5,000` 时也接近 1；
- 冰盖 `climate=13` 的基准地力为 0，地力弹性为 `None`；
- 表土阈值：`A=7,418`（年损失 570 = 5.70 mm）从 300 mm 到 200 mm 为 18 年、到 50 mm 为 44 年；已低于阈值返回 0；`A=0` 返回 `None`；
- 表外气候返回 `None`。

### 5.3 CLI 与独立复算

- `hydroctl sensitivity` 默认 15 档汇总表 exit 0；
- `hydroctl sensitivity --climate 0 --format csv` 输出 5 行 × 固定表头，exit 0；
- `hydroctl sensitivity --climate 99`、`--delta-bp 0` 以外的非法参数 exit 非 0，且不打印半张表；
- `node jobs/r82-sensitivity/verify-sensitivity.mjs` 独立复算 CSV：逐行用浮点重算 `A`、侵蚀后地力、弹性系数与阈值年数，至少 200 项检查全过；
- 复算脚本不调用 Rust、不读世界状态，只读 CSV 与脚本内声明的公式/表值。

### 5.4 回归门禁

- `cargo check --workspace --all-targets --jobs 1` exit 0；
- `cargo test -p world-hydro --lib --jobs 1 -- --test-threads=1` exit 0；
- `cargo fmt --all -- --check` exit 0；
- `cargo clippy --workspace --all-targets --jobs 1 -- -D warnings` exit 0；
- 全量 `cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip ... --test-threads=1` exit 0；段数仍 207（没有新增测试二进制），passed 增加本批 `world-hydro` 单测数（R81 为 4,210，本批 +13，期望 4,223）；4 filtered 的环境阻塞口径不变；
- `world-golden`、`kernel-vectors`、`check-generated`、`repo-map`、`check-boundaries`、`check-assets`、144 格审计全部保持通过；因为不改世界，`state_hash`/六臂基线**不应重钉**；
- `just test-population` 六条 `state_hash` 与 R81 逐位相同，不重钉 `tests/population/baseline.json`。

## 6. 证据与提交

- 目录：`jobs/r82-sensitivity/`
- 证据文件：
  - `contract.md`（本文件）
  - `verification.md`（判定、门禁、读数、未验证项）
  - `sensitivity-all.csv`（15 档 × 5 参数）
  - `sensitivity-0.csv` / `sensitivity-8.csv` / `sensitivity-13.csv`（三个代表档：雨林 / 壤土 / 冰盖）
  - `verify-sensitivity.mjs` / `verify-sensitivity.txt`（独立复算）
  - `test-world-hydro.txt`、`test-all.txt`、`test-all-exit.txt`、`fmt-check.txt`、`clippy.txt`、`check-*.txt`、`grid-audit.txt`
- 文档回填：`docs/13` R82 段、`docs/14` 基线、`docs/15` 两行 E15 的 `gap`、`docs/16` R82 条目与基线、`docs/18` E15/E4 相关注记、`HANDOVER`、`AGENTS.md`、`crates/world-hydro/CALIBRATION.md` §9。
- 提交信息：`R82: 土壤侵蚀敏感度工具 v1`；随后单独提交 `docs: 记录 R82 提交号`。

## 7. 风险与回滚

| 风险 | 信号 | 处理 |
|---|---|---|
| OAT 被误读成“参数误差” | 文档/回复出现“置信区间” | 统一写“局部弹性/敏感度”，不写 CI；D 级不升 |
| 整数扰动在不同基准点舍入不同 | 复算差 1–2 bp | 契约允许舍入容差；逐位一致性只要求基准输出，不要求扰动输出 |
| CLI 参数解析破坏现有 `hydroctl` | 旧无参调用行为变化 | 无参仍打印原设计暴雨；`sensitivity` 是新增子命令；旧输出逐行保留 |
| 新增 bin 参数解析引入 `std::process` | `io_free` 边界红 | 返回自定义 `CliError`，不调用 `process::exit` |
| 表土阈值年数被当成预测 | 表格列名被读成“必然年份” | 列名/文档写“按当前侵蚀率的静态外推”，不是世界预测 |
