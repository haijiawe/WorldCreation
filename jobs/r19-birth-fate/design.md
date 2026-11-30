# R19 设计稿：出生即四柱，性别由父母八字与祖德定

状态：implemented（2026-11-29）。代码、schema 25→26、默认年/分块/五年/六臂实测与门禁见 `contract.md`、`verification.md`、`gates.txt`；设计口径由用户确认，开局人口按“世界之外迁入的移民”处理——父母不在本世界，但出生时刻与四柱完整存在。

## 1. 结论

R18 的命盘是“按年龄反推”的投影：`birth_day = current_day - age_days`，出生时/分由 BLAKE3 派生，性别不存在。R19 要把出生变成世界事实：

1. 每个 being 在诞生/入世的同一 tick 写一条 `BirthRecord`，内含出生日、时、分、四柱八字、性别、父母、祖德；
2. 新生子女的父亲、母亲必须都是已存在的育龄 being，且一男一女；
3. 子女性别按《五行要论》“阳多生男，阴多生女；纯阳反女，纯阴反男”判定，输入是父母四柱十六字 + 子女出生流年二字 + 祖德；
4. 祖德是代际继承的德分，子代取父母均值再加父母已兑现的善恶锚点；
5. R18 的命理寿元模型不变，只把“出生输入”从年龄反推改成读取 `BirthRecord`；
6. `SchemaVersion` 25 → 26，`Society` 追加出生台账，`Being` 不加字段；旧快照不再读取，不做迁移。

## 2. 古籍依据

### 2.1 性别主法

《三命通会·子息引例章》引《五行要论》：

> 凡大小二运，与岁命三合六合者，主有孕生男女之庆。阳多生男，阴多生女。若纯阳则极而反阴生女；纯阴则极而反阳生男。

同一段还有例子：

> 如甲子命属阳，大小运临辰位或申位，外夹辛巳太岁，属阴，则是阳多生男。

这说明古法不是“抽签”，而是数四柱、大运、流年里的阴阳，以“多者”定性别；纯阳/纯阴走到极端会反断。R19 把这个“多数阴阳”改成可执行的计数：

- 父母四柱：父 4 柱 × 2 字 = 8 字；母 4 柱 × 2 字 = 8 字；
- 子女出生流年：年柱 2 字；
- 合计 18 字，阳字多则男，阴字多则女，纯阳反女，纯阴反男。

这是对古法的直接移植，不是新造规则。原文的“大小二运”在 R19 不参与，因为父母当前大运要由 R18 的大运函数算，而本批只做“出生即定”；大运参与性别判定留作后续 OPEN。

### 2.2 辅助法，只作诊断

《三命通会·定妇人孕生男女》：

> 父母岁数两头安，受胎之月中心取；乾坎艮震为男儿，巽离坤兑总属女。

又有：

> 七七四十九，问娘何月有；除却母生年，单奇双是偶。

这两套是“父母年龄 + 受胎月”的成卦/奇偶法。R19 不拿它当主规则，因为世界没有“受胎月”这个独立事实，硬造会把出生与受孕混为一谈。它只作为 `SexRule::diagnostic_*` 的交叉检查：主法判出的性别若与辅助法大量冲突，说明父母八字或出生时刻输入有问题，测试报警，但不改判。

### 2.3 子息宫与祖业

《三命通会·论六亲》：

> 以年为祖业，月为父母兄弟门户，日为妻妾己身，时为子息。

《三命通会·论女命》：

> 女命以克我者为夫，我生者为子……食为子息。

这给出两个结构事实：

- 年柱是“祖业/祖上”的宫位，不是普通一柱；R19 在性别计数里保留父母年柱，不额外加权，避免把“祖业”误读成“祖德分数”；
- 时柱是子息宫。R19 不拿子女的时柱反推性别，因为性别在出生时已定；时柱留作“这个孩子与父母缘分的展示”，不参与判定。

### 2.4 祖德

古籍没有“祖德 = 一个数字”的算法。可用的依据是方向性的：

- 《周易·坤·文言》：“积善之家，必有余庆；积不善之家，必有余殃。”
- 《迪吉录》记“乏嗣者，其故有三：一、祖宗无德，自身无行……”
- 《三命通会》以年柱为祖业；祖业与祖德在命理叙述里常并称，但不是同一件事。

因此 R19 只能把祖德做成**作者量化**，并明确标 `SEEDED`：不是典籍原文的数值，而是把“祖上善恶会传到子代”这句话落成可回放的账本。

## 3. R19 可执行规则

### 3.1 出生台账

```text
BirthRecord {
    birth_day: i64,          // 世界日，可为负（开局人口早于 epoch）
    birth_hour: u8,          // 0..23
    birth_minute: u8,        // 0..59
    sex: Sex,                // Female | Male
    father: Option<EntityId>,
    mother: Option<EntityId>,
    ancestral_virtue: i16,   // -100..=100
    bazi: BirthBazi,         // 四柱 + 五行计数，出生时固化
}
```

`BirthBazi` 是 `world-sim` 自己的紧凑类型（4 柱各 2 个 u8 + 5 个 u16），不从 `FateChart` 反序列化；`fate-engine` 的“只 Serialize、不 Deserialize”契约不改。

存放位置：`Society.births: BTreeMap<EntityId, BirthRecord>`，追加在 `Society.lives` 之后；`Being` 不加字段。`SchemaVersion` 25 → 26。

### 3.2 性别主法

```text
yang = count_yang(father.bazi) + count_yang(mother.bazi) + count_yang(child.bazi.year_pillar)
tone = clamp(ancestral_virtue / 50, -2, 2)
score = yang + tone

if yang == 18: Female        // 纯阳反阴
else if yang == 0: Male      // 纯阴反阳
else if score > 9: Male
else if score < 9: Female
else:                        // 九阳九阴，古法没有给平票规则
    tie = father.year_stem_yang XOR mother.year_stem_yang XOR (ancestral_virtue % 2)
    tie == 1 ? Male : Female
```

- `count_yang`：天干甲丙戊庚壬为阳（编码偶数），地支子寅辰午申戌为阳（编码偶数）。
- 父母各 8 字、子女流年 2 字，共 18 字；9 是平票线。
- 祖德每 50 分折 1 点阳势，夹 ±2；这是作者量化，不是古籍原文。
- 平票用“父年干阴阳 XOR 母年干阴阳 XOR 祖德奇偶”，保证确定、可回放，且不引入随机数。
- 这条规则只使用父母八字、子女出生流年、祖德，不使用 RNG、id、hash。

### 3.3 祖德继承

```text
parent_deeds(id) = sum(resolved anchors of id:
    Turning +2, Migration -1, Disaster/Plague/Conflict -2)
                  clamp -20..=20

child.ancestral_virtue = clamp(
    (father.ancestral_virtue + mother.ancestral_virtue) / 2
  + (parent_deeds(father) + parent_deeds(mother)) / 2,
  -100..=100
)
```

- 开局移民：`ancestral_virtue = 0`，`father/mother = None`。这里的 `None` 是“父母不在本世界”，不是“此人没有父母”；其出生在本世界纪元之前，四柱仍由外部出生时刻完整排定，不能因为父母不可见就当作没有命盘。祖德 0 表示外部祖德未知、按中性记，不是“无祖德”。
- 新生子女：父母都必须是 `BirthRecord` 存在、`alive`、育龄、且性别一男一女。
- 父母自己的德分不随其行为实时改写；子女出生时把父母“已兑现的善恶锚点”结算一次，所以同一个父母的不同子女会因出生年份不同而得到不同祖德。
- 锚点权重沿用 R18 的善恶方向（`Turning` 正，`Migration` 轻负，`Disaster/Plague/Conflict` 负），但范围放大到 ±20，因为这是代际账，不是单人命理寿元修正。

### 3.4 出生时刻

- 新生子女：`birth_day = culture::day_of(state, tick)`，`birth_hour/minute` 从 tick 在世界日内的位置换算；`BirthRecord` 与 `AddBeing` 在同一 `ChangeSet` 落地。
- 开局移民：物化时先用 `aging::initial_life` 抽起始年龄，`birth_day = -age_days`（在本世界纪元之前），时/分由 BLAKE3 派生（沿用 R18 的 `birth_time`），性别由 `(world_seed, being_id, "founder-sex")` 的奇偶定，祖德 0。这是“外部出生事实”的确定性占位：本世界没有其父母八字可数，不能按子女性别法反推其自身性别；四柱仍按其外部出生时刻完整排出。
- `AgingSystem` 第一次看到有 `BirthRecord` 的人时，年龄取 `current_day - birth_day`（新生为 0），不再走随机起始年龄。这修掉现有“新生儿第一次被 Aging 看到时被抽成 12–85 岁”的缺口。

### 3.5 命理寿元

- `fate_lifespan::birth_input` 改为优先读 `BirthRecord`：`birth_day`、`birth_hour`、`birth_minute`、`bazi` 都来自出生台账；
- 没有 `BirthRecord` 的旧测试/旧路径才回退到 R18 的 `current_day - age_days` 投影；
- `FateProfile.chart.bazi` 用台账里的四柱覆盖计算值，确保“出生时固化的八字”是寿元的唯一来源；
- 大运/流年、命基、锚点修正、`DeathCause::Fate=7` 全部不变；
- `LuckDirection` 仍按 R18 的“只看年干阴阳”，不因为新增 Sex 改顺逆。传统“阳男阴女顺、阴男阳女逆”是另一条不可逆语义，留作 R20/OPEN，不在本批偷改。

## 4. 与 R18 的差异

| 项 | R18 | R19 |
|---|---|---|
| 出生日 | `current_day - age_days` 反推 | `BirthRecord.birth_day` 固化 |
| 出生时/分 | BLAKE3 派生 | 新生从 tick 换算；开局仍派生 |
| 八字 | 每次寿元结算现算 | 出生时算一次，存 `BirthBazi` |
| 性别 | 不存在 | `BirthRecord.sex`，父母八字 + 流年 + 祖德定 |
| 父母 | 不持久化 | `father`/`mother` 双向可查 |
| 祖德 | 不存在 | `ancestral_virtue`，代际账本 |
| 新生儿年龄 | 第一次 Aging 随机 12–85 | 0 岁 |
| Schema | 25 | 26 |

## 5. 明确不做

- 不做“受胎月”独立状态；辅助成卦法只做诊断。
- 不做家族/户实体、婚姻、抚养、继承顺序；R19 只做父母 id 与祖德账本。
- 不做“性别影响大运顺逆”；保留 R18 语义。
- 不做旧快照迁移；25 的快照一律拒绝，世界重建。
- 不把祖德说成典籍数值；它是 `SEEDED` 作者量化。

## 6. 验收

1. 纯函数：`sex_from_parents` 覆盖纯阳、纯阴、九阳九阴、祖德 ±、父母年干 XOR 平票；
2. `BirthRecord` postcard round-trip，`BirthBazi` 四柱与五行计数不变；
3. `PopulationSystem` 新生子女：父母 id 都存在、性别一男一女、同一 tick 写 `AddBeing` + `SetBeingBirth`；
4. `AgingSystem` 新生儿第一次登记 `age_days=0`，不再随机；
5. `fate_lifespan` 用台账出生日，改 `birth_day` 会改寿元，不再随 `age_days` 漂移；
6. 回放：同 seed 两次运行 `state_hash` 相等；分块与 one-shot 相等；
7. 门禁：`cargo test --all-targets`、clippy、fmt、boundary、world-golden、grid audit；
8. 六臂与默认年重钉，明确记录“出生年龄修正 + 性别配对”带来的存活/出生变化，不放宽 band。

## 7. 待确认

1. `SchemaVersion` 25 → 26，旧快照不兼容；
2. 开局人口按“世界之外迁入的移民”处理：父母不在本世界、祖德按未知中性记 0、性别按世界种子固定；不补造父母，也不把他们当作“没有四柱”的人；
3. 性别主法采用上述“18 字阳数 + 祖德 ±2 + 平票 XOR”，辅助成卦法只做诊断；
4. 祖德数值标 `SEEDED`，不冒充典籍原文。

