# WorldCreation 内容数据包（assets/content）

本目录是**纯数据包**：名字音节与模板、世界/物种原型、规则矩阵、图标符号映射，加一份 JSON Schema 和一份清单。
这里没有 Rust 代码、没有可执行逻辑、不参与编译。引擎按 `manifest.json` 加载，任何文件缺失都必须显式报错并回落到内置最小集。

> 范围：`assets/content/**`。文档 §8 中的 `assets/maps/base/**`（底图/高程 LOD）不在本包内。

## 1. 文件清单与作用

| 路径 | 作用 | 主要消费方 |
| --- | --- | --- |
| `manifest.json` | 数据包清单：`dataset_version`、8 个文件的 `sha256`/`bytes`、`content_hash`、降级契约字段 | 加载器（唯一入口） |
| `schema/dataset.schema.json` | 唯一权威结构定义（draft 2020-12 本地 `$ref` 子集）；`x-file-schema-map` 给出“文件 → `$defs`”映射 | 加载器/CI |
| `names/syllables.json` | 构词音节表：onset 20 / nucleus 16 / coda 15（`-` 表示开音节）+ 音位约束 | 命名生成器 |
| `names/patterns.json` | 12 条命名模板：`tone`（archaic/modern/exotic）、`min_syllables`/`max_syllables`、`used_for`、权重、分隔符、大小写 | 命名生成器 |
| `templates/world.json` | 11 个世界原型（含 `custom`）：资源丰度、`meta_physics`、`climate_bias`、预设（智慧种数/叙事尺度/命途锚点数） | world-gen L0–L2 |
| `templates/species.json` | 16 个物种原型模板：体型区间（整数克）、食性、营养级、栖息地标签、生化/体型构型、寿命与繁殖 | world-gen L4 |
| `rules/biosphere.json` | 取食矩阵、栖息地×气候相容表、栖息地共存表、营养级配比、各气候物种数区间、智慧化规则 | world-gen L4 |
| `rules/naming.json` | archetype → pattern 绑定、五个命名通道的音节范围、全局字符/音节边界 | 命名生成器 |
| `iconography/map.json` | 35 个符号名 → 用途/图层（`base_map`/`overlay`/`ui`），`asset_path` 暂为 `null` | UI/地图渲染 |
| `iconography/README.md` | 图标资源替换流程 | 美术/UI |
| `README.md` | 本文档；**不参与** `content_hash` | 人 |

所有 JSON：UTF-8 无 BOM、LF、2 空格缩进、键按字典序排序、文件以 `\n` 结尾。

## 2. 版本契约：`dataset_version`

- 字段名统一为 **`dataset_version`**，整数，首版为 `1`。
- `docs/02-directory-rules.md` §8 写的 `schema_version` 指同一个整数；为避免双版本，本包只保留 `dataset_version` 一个字段，不再新增 `schema_version`。
- 8 个数据 JSON 与 `manifest.json` 都用 `dataset_version` 字段，必须全部相等；`schema/dataset.schema.json` 不是数据文件，用同值的顶层注解 `x-dataset-version` 标注（JSON Schema 允许自定义注解关键字），校验脚本会检查它等于数据文件的 `dataset_version`。
- **必须 +1**：任何数值变化、枚举成员增删、矩阵行/列或宽度变化、字段增删改名、字段语义变化。
- **不必 +1**：README 文案、`manifest.json` 重新生成（内容未变时哈希不变）。
- 消费者策略：只接受自己支持的 `dataset_version`；遇到**更高**版本必须拒绝加载并回落内置最小集（不做前向兼容猜测）；遇到更低版本只有在存在显式迁移映射时才读，否则同样回落。

## 3. `content_hash` 与快照

`content_hash = sha256( 逐行 "{path}\t{sha256}\t{bytes}\n" 按 path 字节序升序拼接 , UTF-8/LF )`。

- `hash_scope = "json_data_and_schema"`：覆盖 7 个数据 JSON + `schema/dataset.schema.json`；`README.md`、`iconography/README.md`、`manifest.json` 自身不参与。
- 世界快照必须同时记录 `dataset_version` 与 `content_hash`；回放使用快照记录的版本，不得联网取新版（docs/02 §8.1）。

## 4. 加载与降级契约（实现必须遵守）

加载顺序固定为：读 `manifest.json` → （建议）校验 `content_hash` → 按 `files` 列表逐文件读取 → 解析 → schema 校验 → 校验 `dataset_version`。**不得扫描目录、不得由文件系统顺序决定加载顺序。**

失败分类与行为：

| 情况 | 行为 |
| --- | --- |
| `manifest.json` 缺失/不可解析 | 不猜路径，直接用内置最小集 |
| 单个文件缺失 | 显式错误（含路径）+ 内置最小集 |
| 解析失败 / schema 校验失败 / `sha256` 或 `bytes` 不符 | 显式错误（含路径与原因）+ 内置最小集 |
| `dataset_version` 不受支持 | 显式错误 + 内置最小集 |
| 静默使用旧文件、只加载部分文件 | **禁止** |

降级时必须同时满足：

1. 日志 `WARN/ERROR` 带 `used_fallback_dataset=true`；
2. UI（状态栏或世界信息面板）可见“使用内置最小数据集”提示；
3. 世界元数据/快照记录 `used_fallback_dataset=true`，便于 golden 测试断言。

内置最小集（编译进二进制，版本号记 `fallback.builtin_minimal_dataset_version`）：

- archetypes：仅 `realistic_earth`；
- species：仅 `microbe_mat`、`grazer_herd`、`apex_beast` 三个；
- rules：`biosphere` 同语义的常量版矩阵 + `naming` 仅 `modern_plain` 一条；
- iconography：空映射，UI 退化为文字标签。

最小集只保证“能跑通一次世界生成（L0–L4）”，不保证多样性。**这是契约约定，具体实现属 JOB-0003（未验证项）。**

## 5. 为什么放 `assets/` 而不是 crate 常量

1. **可热修**：调一个数值（资源丰度、物种体型、命名权重）不需要重编译、不需要发版。
2. **可替换**：JOB-0012 的训练/生成管线产出的候选数据集可以整包替换，引擎只认 `dataset_version` + schema，不需要改 Rust 类型。
3. **不随二进制膨胀**：词表、矩阵、模板不进入 `include_str!` 常量表，也不拉长编译时间。
4. **边界纪律**：docs/02 §8.1 与 docs/03 §7.3 明确“资产不进 Rust 源码常量，也不由 UI 目录扫描决定加载顺序”。

注：`jobs/JOB-0003-world-generation/contract.md` §5 允许编译期 `include_str!` 作为打包兜底，但运行时仍以磁盘数据包优先，并同样做版本与哈希校验。

## 6. 整数单位约定

- 比例/概率：`BasisPoints` 整数，`10000 = 100%`（docs/05 §2.3）。
- 温度：centi-Celsius 整数，`1500 = 15.00 °C`。
- 质量：克（整数）。
- 资源丰度：`*_bp`，`10000 = 1.0×` 基准（旧 `resourceAbundance = 1`），上限 `50000`（0–5×）。
- `templates/**` 与 `rules/**` 下**不允许任何 float**，由校验脚本强制；旧工程的 f64 常量按下面规则量化。

旧 → 新映射（示例）：

| 旧字段（<legacy-repo>） | 新字段 | 整数化 |
| --- | --- | --- |
| `hasMagicEssence` | `magic_essence_exists` | bool 不变 |
| `manaConductivity: 0.7` | `mana_conductivity_bp` | 7000 |
| `manaDecayRate: 0.01` | `mana_decay_bp` | 100 |
| `gravityStrength: 1.0` | `gravity_bp` | 10000 |
| `resourceAbundance: 1` | `resource_abundance_bp` | 10000 |
| `HABITAT_WEIGHTS` 权重 | `habitat_climate_compat` 0–3 | 见下 |
| 体型 `sizeRange`（米） | `size_grams.min/max` | 取代表值并换算为克 |

栖息地×气候相容等级离散化（`habitat_climate_compat`）：`w == 0 → 0`；`0 < w < 0.1 → 1`；`0.1 ≤ w < 0.4 → 2`；`w ≥ 0.4 → 3`。语义：`0` 不可用、`1` 罕见、`2` 常见、`3` 优势。阈值本身是本包的推断（旧代码只有连续权重）。

## 7. 各文件为什么这样切

- **音节表 / 模板分离**：`syllables.json` 是纯音系资源（可整体替换为另一种语言文化圈的音节集），`patterns.json` 是组合规则（tone、长度、用途、权重）。生成器只需 `(seed, archetype, channel) → pattern → 音节索引 → 字符串`。名字是**纯装饰**，不参与生态标定（旧实现里名字与 lifeForm/体重量级存在耦合倾向，已剥离）。
- **world.json 一文件多原型**：`resource_abundance_bp`、`meta_physics`、`climate_bias`、`preset` 四组正交；旧代码里做 rng 抖动的量单独放 `meta_physics_ranges`（整数闭区间），把随机逻辑留在生成器，不放数据。
- **species.json 是原型模板而不是成品物种**：体型区间给整数克，食性/栖息地/营养级/生化/体型构型全部标签化；实例化时“模板 + seed”生成具体物种（对应旧 `BiosphereLayer` 的生成式）。
- **规则矩阵化、用 `*_codes` 定序**：`rules/biosphere.json` 的行列只存整数，键名全英文；矩阵宽度和顺序由同文件 `climate_codes`/`habitat_codes`/`diet_codes`/`prey_codes`/`trophic_codes` 固定，schema 校验宽度，跨语言/跨版本可比对。
- **naming.json 显式绑定**：每个 archetype 必须列出可用 pattern，禁止“查不到就回落全表”，保证同一 archetype 的名字风格稳定；channel 的音节范围是 clamp 语义。
- **iconography 先数据后资源**：v1 只登记符号名/用途/图层，`asset_path` 为 `null`；后续把 `asset_path` 指向具体 SVG/PNG 即完成替换，不改代码。

## 8. 来源：旧工程事实 vs 本包推断

以下“事实”逐条来自 `<legacy-repo>`（只读参考）：

- 11 个 archetype 的取值与中文名、`ARCHETYPE_PRESETS` 的 `sapientSpeciesCount`/`narrativeZoom`/`fateAnchorsCount`/`allowSapient`；
- `DEFAULT_META_PHYSICS` / `FANTASY_META_PHYSICS` 数值与各 archetype 覆写、`meta_physics_ranges` 对应的 rng 抖动区间（`manaConductivity 0.6+rng*0.35` 等）；
- `ClimateType` 15 值、`HabitatKind` 4 值、`TrophicLevel` 5 值、`Biochemistry` 4 值、`BodyPlan` 5 值的枚举与顺序；
- `speciesCountForBiome` 区间、营养级配比 40/30/15/5/10、体型/寿命/繁殖的 rng 表达式、`HABITAT_WEIGHTS`/`HABITAT_DEFAULT`、`habitatCompatible` 规则、`habitatOf` 修正量、`CIV_ARCHETYPES`；
- 旧命名实现的词表规模（属名 20、种加词 10、中文姓 100/名 50、英文/日文姓名各 50、异星音节 32）。

以下“推断”是本包新增的设计，需要 JOB-0003 用 golden/标定确认：

- 每个 archetype 的 `resource_abundance_bp`（旧代码没有按 archetype 设值，只有全局默认）；
- `climate_bias` 六项（旧代码由星体/气候层按行星参数推导，预设层没有此数据）；
- `species.json` 16 条模板的具体体型/寿命/繁殖代表值（旧代码是 rng 区间，本包取代表值）；
- 食性三分类 `diet` 与 `diet_prey_matrix`（旧代码有营养级但无 diet 字段）、`sapience_rules` 的 `allowed_diets`/`min_body_mass_g`；
- `names/patterns.json` 的 12 条模板及 archetype 绑定（旧实现是成品词表 + 随机文化圈）；
- `iconography/map.json` 全部内容（旧工程没有图标数据）；
- `habitat_climate_compat` 的 0–3 离散化阈值；
- 最小集规模与降级提示的具体 UI 形态。

另外，旧 `BiosphereLayer` 的权重注释自称“推导值不是实测，绝对值待标定”，本包保留这一声明：**这些整数不是实测参数**。

## 9. 校验

在仓库根执行（一次性脚本放 `.tmp/`，不提交）：

```powershell
# 1) 每个 JSON 可被 json.load 解析
python -c "import json,pathlib;[json.load(open(p,encoding='utf-8')) for p in sorted(pathlib.Path('assets/content').rglob('*.json'))];print('JSON_OK')"

# 2) UTF-8 无 BOM / 无 CR / 以 \n 结尾
python -c "import pathlib,sys;ps=sorted(pathlib.Path('assets/content').rglob('*'));bad=[str(p) for p in ps if p.is_file() and (p.read_bytes()[:3]==b'\xef\xbb\xbf' or b'\r' in p.read_bytes() or not p.read_bytes().endswith(b'\n'))];print('ENCODING_OK' if not bad else bad);sys.exit(1 if bad else 0)"

# 3) manifest 的 sha256/bytes/content_hash 与磁盘逐条相等
python .tmp\validate_manifest.py

# 4) templates/ 与 rules/ 下无 float
python .tmp\scan_floats.py

# 5) schema 校验 + 跨文件一致性（额外）
python .tmp\validate_content.py
```

**未接入 CI**：`tools/dev/boundary-check`（`just check-boundaries`）目前只查 crate 依赖方向，没有 `assets/` 分支；把上述脚本接入 CI 属于后续工作（未验证项）。

## 10. 改数据的流程

1. 只改 JSON，不改代码；
2. 所有文件与 `manifest.json` 的 `dataset_version` 一起 +1；
3. 重新生成 `manifest.json`（`sha256`、`bytes`、`total_bytes`、`content_hash`），禁止手改数字；
4. 跑上面 5 条校验；
5. 更新 golden/快照测试，并在 PR 说明受影响的层（L0–L6）。

## 11. 版本历史

| dataset_version | 变更 |
| --- | --- |
| 1 | 首版：11 个 archetype、16 个物种模板、12 条命名模板、35 个符号；把旧 TS 常量外置为数据 |
