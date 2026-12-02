# R79 契约：水土保持 v1 —— 改良度进 USLE 的 P 因子

状态：**passed**（2026-12-02）
设计格：`S6-E4` / `S7-E4`（`CAP-125`），D2 深化
前置：R78（表土存量与厚度折产）、R77（坡度 `LS`）、R48（USLE `A=R·K·LS·C·P`）

## 1. 这一批解决什么

R48/R77/R78 的 USLE 一直把 `P` 固定为 1：世界里没有水土保持措施，
`Parcel.improved_bp`（“改良度，影响产量”）从 JOB-0102 起就是 0，没有任何
生产者，也没有任何消费者。`docs/15` 的 `S6-E4` / `S7-E4` gap 明确写着
“没有水土保持措施（`P=1`）”。

R79 只补这一条：让 `Parcel.improved_bp` 成为一个真实的**水土保持改良度**，
通过玩家命令 `improve_parcel` 写入，并在 USLE 的 `P` 因子上折减年侵蚀；
田块收成也读同一块地的改良度，得到当期地力收益。它不新增田地类型、不新增
建筑、不做梯田工程/投资成本/维护，也不把 `improved_bp` 说成实测。

## 2. 状态与命令

**不新增世界状态字段，`SchemaVersion` 仍 39。** 复用 `Parcel.improved_bp`
（`BasisPoints`，0…10,000）。

新增命令：

```text
COMMAND_KIND_IMPROVE_PARCEL = "improve_parcel"
IMPROVE_PARCEL_PAYLOAD_LEN = 19
布局：[schema 1][parcel 16][improved_bp 2]
```

- `improved_bp` 是万分比，0…10,000；越界在解码阶段拒绝；
- 目标地块必须存在，否则 `UNKNOWN_PARCEL`；
- 接受时写 `Mutation::ImproveParcel` + `command.accepted` +
  5 字节 `parcel.improved` 事实（`[schema 1][old u16][new u16]`，大端）；
- 事件主体是地块，actor `User`，`CausedBy::Command(command_id)`；
- 幂等、重放、提交者审计沿用现有命令管道，不另写一套。

`improved_bp` 的含义在本批收窄为：**这块地的水土保持改良度**。它不表示
梯田、等高耕作或具体工程的存在；0 是“没有改良”，10,000 是“本模型允许的
最高改良”。

## 3. 公式

### 3.1 水土保持因子

```text
P_bp = 10_000 − improved_bp / 2
```

- `improved_bp = 0` → `P_bp = 10_000`（P=1，与 R78 逐位相同）；
- `improved_bp = 5_000` → `P_bp = 7_500`（P=0.75）；
- `improved_bp = 10_000` → `P_bp = 5_000`（P=0.50，最多减半）。

0.50 是模型假设（接近 RUSLE 中梯田/等高耕作的量级），不是这个世界的田间
实测；没有 `P < 0.5` 的档位。

### 3.2 年侵蚀

沿用 R78，只把 `P` 从常量 1 换成上面的因子：

```text
A = R(P) · K · LS(slope) · C · (P_bp / 10_000)
```

新增 `annual_loss_t_per_ha_x100_with_slope_and_practice(profile, cover_bp,
slope_bp, practice_bp)`；旧 `annual_loss_t_per_ha_x100_with_slope` 保留为
`practice_bp = 10_000` 的兼容路径。`practice_bp` 夹到 `0…10_000`。

### 3.3 区域侵蚀用面积加权改良度

`SoilBook` 是**每区域一个厚度**，不是每地块一个厚度。所以 `SoilSystem` 对
每个区域算一个面积加权的改良度：

```text
weighted_improved_bp =
  Σ(area_bp × improved_bp) / Σ(area_bp)      只统计 ParcelKind::ARABLE
P_bp = 10_000 − weighted_improved_bp / 2
```

没有耕地时仍不结算；权重为 0 时 `P=1`。这是“区域内耕地管理强度”的模型
口径，不声称每块地被单独侵蚀。

### 3.4 田块地力

`farming_system` 的收成按**田块自己的地块**读改良度：

```text
base = fertility_after_erosion_bp_with_slope_and_practice(
         profile, ARABLE_COVER_BP, region.slope_bp,
         10_000 − parcel.improved_bp / 2)
farming_soil_bp = base × topsoil_depth_factor_bp(depth) / 10_000
```

因此改良度同时有两条收益：当年侵蚀折减少（地力高一点）、表土下降更慢
（多年后厚度折产更轻）。没有额外的“改良度直接乘产量”第三层。

## 4. 系统与投影

- `SoilSystem`（id 56）仍只在世界年最后一个日界运行；新增只读
  `Physical` 里的地块与 `improved_bp`，按 §3.3 算区域 `P_bp`，其余不变；
- `farming_system::farming_soil_bp_at` 改为接收地块 id，读该地块的
  `improved_bp`，再走新的地力函数；
- `worldctl info.soil` 每区域追加：
  - `arable_improved_bp`（面积加权改良度，0…10,000）
  - `support_practice_bp`（`P` 因子，0…10,000）
  - 既有 `farming_soil_bp` 改为按区域加权 `P` 计算；
- 所有默认世界 `improved_bp = 0`，所以 `P=1`，**R78 的默认世界读数与六臂
  哈希应逐位不变**；本批不重钉 baseline。

## 5. 失败路径

- `improve_parcel` payload 长度不是 19 / schema 不是 1 / `improved_bp >
  10_000` → `MALFORMED_COMMAND`；
- 地块不存在 → `UNKNOWN_PARCEL`；
- 地块存在但命令写入越界（applier 兜底）→ `ValueOutOfRange`；
- 旧 schema 38 快照仍按 R78 拒绝；R79 不迁移 schema；
- 区域没有耕地 → `SoilSystem` 不写、不侵蚀；
- 非耕地地块的 `improved_bp` 不进入区域 `P`，但仍可由命令设置（它可能
  影响未来其它用途，本批不解释）。

## 6. 验收判据

- **G1 数学**：`support_practice_factor_bp(0)=10_000`、
  `(5_000)=7_500`、`(10_000)=5_000`，越界夹到 0…10_000；
  `annual_loss...with_slope_and_practice` 随 `practice_bp` 单调不降，
  `practice=10_000` 与 R78 逐位相同，`practice=5_000` 为 R78 的一半
  （整数除法允许 1 个 0.01 t/ha 的舍入差）。
- **G2 区域加权**：两块耕地 `improved_bp=10_000` 与 `0`，面积 1:1 →
  加权 5,000、`P=7,500`；非耕地不参与；无耕地不写。
- **G3 命令**：19 字节往返；越界/错长度拒绝；未知地块
  `UNKNOWN_PARCEL`；接受后下一 tick `improved_bp` 落地、`parcel.improved`
  5 字节事实、`command.accepted` 审计；同 `command_id` 重复提交不二次落地；
  replay 复现。
- **G4 默认一年不变**：28 人 seed 1 跑 8,760 tick，
  `state_hash=8d7efe63d9baec72866aa8ea8747e4691d46ee156e2af4ac7344a14ad66326be`
  与 R78 逐位相同；alive/being/births/deaths/events/treasury/归档不变；
  `info.soil` 的 `arable_improved_bp` 全 0、`support_practice_bp` 全 10,000。
- **G5 改良一年**：同 seed 世界，在 tick 1 后对该区域**两块耕地各发一次**
  `improve_parcel improved_bp=10_000`（区域按耕地面积加权；只改一块会得到
  5,000 而不是 10,000），推进到 8,760 tick：
  - 该区域 `support_practice_bp=5_000`；
  - 该区域年表土损失约为默认同区域的 50%（±1 个 0.01 mm）；
  - 该区域田块收成不低于默认同区域（改良度只减侵蚀/增地力，不惩罚）；
  - 世界可保存、`replay --to 8760` 无分叉；命令日志与提交者审计可读。
- **G6 六臂**：`just test-population` exit 0，六条 `state_hash` 与 R78
  相同（默认 `improved_bp=0`，不应有任何位移）；若出现位移，视为行为回归。
- **G7 门禁**：`cargo test` 全量、`clippy`、`fmt`、`world-golden`、
  `kernel-vectors`、五项 `check-*`、144 格审计全过；144 格仍
  **D1 63 / D2 36 / D3 1 / N/A 44**。

## 7. 明确不做

- 不做梯田/等高耕作/防风林等具体工程实体、造价、维护与报废；
- 不做轮作、休耕、连作障碍、土壤有机质/风化；
- 不做每地块独立表土厚度（`SoilBook` 仍是每区域一个厚度）；
- 不做真实土壤剖面、质地/`K` 实测、多年侵蚀量/产量实测对照；
- 不把 R79 说成 D3：它仍是“机制成立、有真实世界与回放，但没有田间
  水土保持实测”的 D2。
