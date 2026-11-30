//! 出生台账：出生即四柱、性别与祖德（R19）。
//!
//! R18 的命盘是“按年龄反推”的投影：`birth_day = current_day - age_days`，
//! 出生时/分由 BLAKE3 派生。R19 把出生变成世界事实：每个 being 在诞生/入世的
//! 同一 tick 写一条 [`BirthRecord`]，内含出生日、时、分、四柱、性别、父母与祖德。
//!
//! # 性别规则
//!
//! 主规则照《三命通会·子息引例章》引《五行要论》：
//! “阳多生男，阴多生女；若纯阳则极而反阴生女；纯阴则极而反阳生男。”
//! 这里数的是父母四柱十六字加子女出生流年二字，共十八字；祖德按 50 分折
//! 一点阳势，夹 ±2。九阳九阴时古法没有平票规则，用父年干阴阳、母年干阴阳
//! 与祖德奇偶做确定性的异或，不引入 RNG。
//!
//! # 祖德
//!
//! 古籍只给方向（“积善之家，必有余庆”“祖宗无德……”，以及“年柱为祖业”），
//! 没有数值公式。这里的 `ancestral_virtue` 是作者量化，标 `SEEDED`，不是典籍
//! 原文的数值：子代取父母均值，再加父母已兑现善恶锚点的均值。

use std::collections::BTreeSet;

use blake3::Hasher;
use fate_engine::{BaziChart, BirthInput, FateError, Pillar, compute_chart};
use serde::{Deserialize, Serialize};
use world_domain::{EntityId, LocalDateTime, Tick, WorldClock};

use crate::stage::anchor::{AnchorCause, AnchorLedger};
use crate::state::WorldState;

/// 命理投影的民用年起点；与 R18 的 `FATE_PROXY_YEAR_BASE` 相同。
pub const FATE_PROXY_YEAR_BASE: u32 = 2000;

/// 命理投影历的纪元名；与 R18 的 `FATE_PROXY_EPOCH` 相同。
pub const FATE_PROXY_EPOCH: &str = "fate-world-projection";

/// 祖德下限。
pub const MIN_ANCESTRAL_VIRTUE: i16 = -100;

/// 祖德上限。
pub const MAX_ANCESTRAL_VIRTUE: i16 = 100;

/// 父母单方一生善恶锚点折算的祖德上限。
pub const MAX_PARENT_DEEDS: i16 = 20;

/// 性别。只保留二元：这个世界的生育模型只有一男一女配对。
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Sex {
    /// 女。
    Female = 0,
    /// 男。
    Male = 1,
}

impl Sex {
    /// 全部取值，按 wire 码顺序。
    pub const ALL: [Self; 2] = [Self::Female, Self::Male];

    /// 稳定的 wire 码。永不复用已有编号。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Female => 0,
            Self::Male => 1,
        }
    }

    /// [`Self::code`] 的逆运算。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Female),
            1 => Some(Self::Male),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Female => "female",
            Self::Male => "male",
        }
    }
}

/// 出生时固化的八字。字段顺序是状态线格式的一部分，只追加、不重排。
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct BirthBazi {
    /// 四柱，顺序年月日时；每柱 `[天干, 地支]`。
    pub pillars: [[u8; 2]; 4],
    /// 五行计数，顺序木、火、土、金、水。
    pub element_counts: [u16; 5],
}

impl BirthBazi {
    /// 从 `fate-engine` 的八字复制成状态里的紧凑形式。
    #[must_use]
    pub fn from_chart(chart: &BaziChart) -> Self {
        let mut pillars = [[0_u8; 2]; 4];
        for (slot, pillar) in pillars.iter_mut().zip(chart.pillars()) {
            *slot = [pillar.stem, pillar.branch];
        }
        Self {
            pillars,
            element_counts: chart.element_counts,
        }
    }

    /// 转回 `fate-engine` 的八字；越界编码退回甲子，调用方应只读合法记录。
    #[must_use]
    pub fn to_chart(self) -> BaziChart {
        let pillars = self.pillars.map(|[stem, branch]| {
            Pillar::new(stem, branch).unwrap_or(Pillar { stem: 0, branch: 0 })
        });
        BaziChart {
            year_pillar: pillars[0],
            month_pillar: pillars[1],
            day_pillar: pillars[2],
            hour_pillar: pillars[3],
            element_counts: self.element_counts,
        }
    }

    /// 四柱十六字里阳干阳支的个数。
    #[must_use]
    pub fn yang_count(self) -> u8 {
        self.pillars
            .iter()
            .map(|[stem, branch]| u8::from(stem % 2 == 0) + u8::from(branch % 2 == 0))
            .sum()
    }

    /// 年干是否属阳（甲丙戊庚壬）。
    #[must_use]
    pub fn year_stem_yang(self) -> bool {
        self.pillars[0][0].is_multiple_of(2)
    }

    /// 年支是否属阳（子寅辰午申戌）。
    #[must_use]
    pub fn year_branch_yang(self) -> bool {
        self.pillars[0][1].is_multiple_of(2)
    }
}

/// 造出生记录时的失败：排盘失败，或父母缺出生台账。
#[derive(Debug)]
pub enum BirthError {
    /// `fate-engine` 的排盘失败。
    Fate(FateError),
    /// 父母没有出生台账，无法取八字。
    MissingParent(&'static str),
}

impl std::fmt::Display for BirthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Fate(source) => source.fmt(f),
            Self::MissingParent(who) => write!(f, "{who} has no birth record"),
        }
    }
}

impl From<FateError> for BirthError {
    fn from(source: FateError) -> Self {
        Self::Fate(source)
    }
}

/// 一个 being 的出生事实。存放在 `Society.births`，不往 `Being` 上加字段。
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct BirthRecord {
    /// 世界日；开局人口可以早于 epoch，因此允许负数。
    pub birth_day: i64,
    /// 本地小时，`0..=23`。
    pub birth_hour: u8,
    /// 本地分钟，`0..=59`。
    pub birth_minute: u8,
    /// 性别。
    pub sex: Sex,
    /// 父亲；开局既有居民为 `None`，表示父亲没有进入本世界状态，不表示此人没有父亲。
    pub father: Option<EntityId>,
    /// 母亲；开局既有居民为 `None`，表示母亲没有进入本世界状态，不表示此人没有母亲。
    pub mother: Option<EntityId>,
    /// 祖德，`-100..=100`；开局既有居民取 0，表示祖德未知，不是无祖德。
    pub ancestral_virtue: i16,
    /// 出生时固化的四柱；开局既有居民同样完整排盘，不由“无父母”推断为无命。
    pub bazi: BirthBazi,
    /// 出生户号；0 表示没有立户（旧路径或诊断状态）。
    ///
    /// 它记录的是**出生时所在的户**，不是当前住址；不随搬迁、死亡或婚姻改变。
    /// 开局既有居民由 [`assign_founder_households`] 分户，新生儿继承母亲的户。
    pub household_id: u32,
}

impl BirthRecord {
    /// 父母是否都没有进入本世界状态。
    ///
    /// 开局既有居民在世界纪元之前出生，父母不在这张人口表里；这只说明父母没有进入
    /// 本世界状态，不说明此人没有父母、没有出生时刻或没有四柱。其八字仍由
    /// [`Self::bazi`] 固化，不代表此人没有父母。
    #[must_use]
    pub const fn has_no_parent_record(self) -> bool {
        self.father.is_none() && self.mother.is_none()
    }

    /// 出生时的民用年（命理投影年）。
    #[must_use]
    pub fn civil_year(self, state: &WorldState) -> u32 {
        let days_per_year = world_days_per_year(state);
        let index = self.birth_day.div_euclid(i64::from(days_per_year));
        u32::try_from(i64::from(FATE_PROXY_YEAR_BASE).saturating_add(index)).unwrap_or(1)
    }
}

/// 一个出生户的实体 v1（R26）。
///
/// 成员表含已死者：户是出生事实的累积，不是当前住址，也不是“只算活人”的家庭。
/// 户主与当前最常见地点不存字段，仍由 `app-api` 的 `HouseholdSummary` 从存活成员
/// 派生；婚姻、抚养、继承与住址仍是 OPEN-45。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Household {
    /// 户号；与 `Society::households` 的键相同，真实户号从 1 开始。
    pub id: u32,
    /// 实体成立的世界 tick；开局既有居民的户记在世界 tick 0。
    pub founded_tick: Tick,
    /// 出生户成员，含已死者；迭代顺序按 being id 稳定。
    pub members: BTreeSet<EntityId>,
}

/// 开局既有居民的分户尺寸循环。
///
/// 10 户一组、合计 22 人，平均 2.2 人/户；这只是对现实户规模的粗对齐（瑞士 2023
/// 约 2.2 人/户），不是住户调查分布校准。尺寸本身是作者设定（SEEDED）。
pub const FOUNDING_HOUSEHOLD_SIZES: [u32; 10] = [2, 2, 3, 2, 1, 3, 2, 4, 2, 1];

/// 出生户号的上限；0 保留给“未立户”，因此真实户号从 1 开始。
pub const MAX_HOUSEHOLD_ID: u32 = u32::MAX;

/// 给开局既有居民按地点分户，返回最后发放的户号（没有分到户时为 0）。
///
/// 只在 `app-api::materialise` 写完初始人口与出生台账后调用；重复调用不会重分
/// 已经分过户的居民。分户顺序是 `Location` 的 `BTreeMap` 顺序，地点内按 being id
/// 升序，所以同一 seed、同一人口参数得到同一户号。
pub fn assign_founder_households(state: &mut WorldState) -> u32 {
    let locations: Vec<EntityId> = state.physical.locations.keys().copied().collect();
    // 已有实体时从最大户号之后发号；第一次分户时从 1 开始。
    let mut next_id = state
        .society
        .households
        .keys()
        .copied()
        .max()
        .unwrap_or(0)
        .saturating_add(1);

    for location in locations {
        let founders: Vec<EntityId> = state
            .society
            .beings
            .iter()
            .filter(|(id, being)| {
                being.location == location
                    && state.society.births.get(*id).is_some_and(|record| {
                        record.has_no_parent_record() && record.household_id == 0
                    })
            })
            .map(|(id, _)| *id)
            .collect();
        if founders.is_empty() {
            continue;
        }

        let mut cursor = 0_usize;
        let mut size_index = 0_usize;
        while cursor < founders.len() {
            let size = usize::try_from(
                FOUNDING_HOUSEHOLD_SIZES[size_index % FOUNDING_HOUSEHOLD_SIZES.len()],
            )
            .unwrap_or(1)
            .max(1);
            let end = cursor.saturating_add(size).min(founders.len());
            let mut members = BTreeSet::new();
            for id in &founders[cursor..end] {
                if let Some(record) = state.society.births.get_mut(id) {
                    record.household_id = next_id;
                }
                members.insert(*id);
            }
            state.society.households.insert(
                next_id,
                Household {
                    id: next_id,
                    founded_tick: state.meta.tick,
                    members,
                },
            );
            next_id = next_id.saturating_add(1);
            cursor = end;
            size_index = size_index.saturating_add(1);
        }
    }

    next_id.saturating_sub(1)
}

/// 某出生户下仍存活的 being 数；户号 0 不计。
#[must_use]
pub fn household_size(state: &WorldState, household_id: u32) -> u32 {
    if household_id == 0 {
        return 0;
    }
    if let Some(household) = state.society.households.get(&household_id) {
        let size = household
            .members
            .iter()
            .filter(|id| {
                state
                    .society
                    .beings
                    .get(id)
                    .is_some_and(|being| being.alive)
            })
            .count();
        return u32::try_from(size).unwrap_or(u32::MAX);
    }
    let mut size = 0_u32;
    for (id, record) in &state.society.births {
        if record.household_id == household_id
            && state
                .society
                .beings
                .get(id)
                .is_some_and(|being| being.alive)
        {
            size = size.saturating_add(1);
        }
    }
    size
}

/// 新生儿应继承的出生户号：母亲优先，其次父亲；父母都未立户时为 0。
#[must_use]
pub fn newborn_household(state: &WorldState, father: EntityId, mother: EntityId) -> u32 {
    let parent_household = |parent: EntityId| {
        state
            .society
            .births
            .get(&parent)
            .map(|record| record.household_id)
            .filter(|household_id| *household_id != 0)
    };
    parent_household(mother)
        .or_else(|| parent_household(father))
        .unwrap_or(0)
}

/// 把一名新生儿登记进出生户实体；户号 0 什么也不做。
///
/// 这是 `SetBeingBirth` 落地时的唯一成员写入点：没有实体就以当前 tick 建一个最小户，
/// 避免新生儿的 `household_id` 悬空；成员表含死者，死亡不删除。
pub fn enroll_in_household(state: &mut WorldState, id: EntityId, household_id: u32) {
    if household_id == 0 {
        return;
    }
    let founded_tick = state.meta.tick;
    let household = state
        .society
        .households
        .entry(household_id)
        .or_insert_with(|| Household {
            id: household_id,
            founded_tick,
            members: BTreeSet::new(),
        });
    household.members.insert(id);
}

/// 把一天投影成 `fate-engine` 的出生输入。
#[must_use]
pub fn chart_input_for_day(state: &WorldState, birth_day: i64, hour: u8, minute: u8) -> BirthInput {
    let days_per_year = world_days_per_year(state);
    let chart_days = chart_days_per_year(state);
    let birth_year_index = birth_day.div_euclid(i64::from(days_per_year));
    let civil_year =
        u32::try_from(i64::from(FATE_PROXY_YEAR_BASE).saturating_add(birth_year_index))
            .unwrap_or(1);
    let day_of_year = u16::try_from(birth_day.rem_euclid(i64::from(chart_days))).unwrap_or(0);
    BirthInput {
        world_id: state.meta.world_id,
        local: LocalDateTime {
            year: civil_year,
            day_of_year,
            hour,
            minute,
            second: 0,
            is_epoch_boundary: false,
        },
        clock: WorldClock {
            // 命理只对 24 小时日成立；世界时钟可以不是 24 小时（测试/内容包），
            // 但出生八字是“民用时刻”的投影，这里固定成 24×1，时辰由 hour/minute 给出。
            day_length_ticks: 24,
            ticks_per_hour: 1,
            days_per_year: chart_days,
            epoch_name: FATE_PROXY_EPOCH.to_owned(),
            epoch_start_tick: Tick::ZERO,
            time_zone_offset_ticks: 0,
        },
        longitude_east_milli: 0,
        latitude_north_milli: 0,
    }
}

/// 某一天、某一时刻的八字。
///
/// # Errors
///
/// 当出生时刻无法被 `fate-engine` 表示时返回 [`FateError`]。
pub fn bazi_for_day(
    state: &WorldState,
    birth_day: i64,
    hour: u8,
    minute: u8,
) -> Result<BirthBazi, FateError> {
    compute_chart(&chart_input_for_day(state, birth_day, hour, minute))
        .map(|chart| BirthBazi::from_chart(&chart.bazi))
}

/// 当前 tick 的出生日、时、分。时/分从世界时钟投影，不另开 RNG。
#[must_use]
pub fn birth_moment_at_tick(state: &WorldState, tick: Tick) -> (i64, u8, u8) {
    let day = i64::from(crate::culture::day_of(state, tick));
    let local = state
        .meta
        .clock
        .tick_to_local_datetime(tick)
        .unwrap_or(LocalDateTime {
            year: 1,
            day_of_year: 0,
            hour: 0,
            minute: 0,
            second: 0,
            is_epoch_boundary: false,
        });
    (day, local.hour, local.minute)
}

/// 开局既有居民的出生时/分：沿用 R18 的 BLAKE3 投影，保证同一 id 在任何时候都得到同一时刻。
#[must_use]
pub fn projected_birth_time(state: &WorldState, being: EntityId, birth_day: i64) -> (u8, u8) {
    // 必须与 R18 的 `fate_lifespan::birth_time` 同一投影，否则同一个开局既有居民
    // 会在“无台账”和“有台账”两条路径上拿到不同时辰、不同命盘。
    crate::fate_lifespan::birth_time(state, being, birth_day)
}

/// 开局既有居民的性别：没有父母记录，按世界种子与 id 的确定性摘要定，不抽 RNG。
#[must_use]
pub fn founder_sex(state: &WorldState, being: EntityId) -> Sex {
    let mut hasher = Hasher::new();
    hasher.update(b"r19-founder-sex");
    hasher.update(state.meta.world_id.to_hex().as_bytes());
    hasher.update(&state.meta.world_seed.to_le_bytes());
    hasher.update(&being.raw().to_be_bytes());
    if hasher.finalize().as_bytes()[0].is_multiple_of(2) {
        Sex::Female
    } else {
        Sex::Male
    }
}

/// 给开局既有居民造一条出生记录：无父母记录、祖德 0、出生日由起始年龄反推并固化。
///
/// # Errors
///
/// 出生时刻无法排盘时返回 [`FateError`]。
pub fn founder_record(
    state: &WorldState,
    being: EntityId,
    age_days: u32,
) -> Result<BirthRecord, FateError> {
    let birth_day = -i64::from(age_days);
    let (hour, minute) = projected_birth_time(state, being, birth_day);
    Ok(BirthRecord {
        birth_day,
        birth_hour: hour,
        birth_minute: minute,
        sex: founder_sex(state, being),
        father: None,
        mother: None,
        ancestral_virtue: 0,
        bazi: bazi_for_day(state, birth_day, hour, minute)?,
        household_id: 0,
    })
}

/// 给新生子女造一条出生记录。
///
/// # Errors
///
/// 出生时刻无法排盘时返回 [`FateError`]。
pub fn newborn_record(
    state: &WorldState,
    tick: Tick,
    _being: EntityId,
    father: EntityId,
    mother: EntityId,
    ancestral_virtue: i16,
) -> Result<BirthRecord, BirthError> {
    let (birth_day, hour, minute) = birth_moment_at_tick(state, tick);
    let bazi = bazi_for_day(state, birth_day, hour, minute)?;
    let father_bazi = parent_bazi(state, father).ok_or(BirthError::MissingParent("father"))?;
    let mother_bazi = parent_bazi(state, mother).ok_or(BirthError::MissingParent("mother"))?;
    let sex = sex_from_parents(father_bazi, mother_bazi, &bazi, ancestral_virtue);
    Ok(BirthRecord {
        birth_day,
        birth_hour: hour,
        birth_minute: minute,
        sex,
        father: Some(father),
        mother: Some(mother),
        ancestral_virtue,
        bazi,
        household_id: newborn_household(state, father, mother),
    })
}

/// 读某个人的出生八字。
#[must_use]
pub fn parent_bazi(state: &WorldState, being: EntityId) -> Option<&BirthBazi> {
    state.society.births.get(&being).map(|record| &record.bazi)
}

/// 子女性别：父母四柱十六字 + 子女出生流年二字 + 祖德。
///
/// 这是《五行要论》“阳多生男，阴多生女；纯阳反女，纯阴反男”的确定性实现。
#[must_use]
pub fn sex_from_parents(
    father: &BirthBazi,
    mother: &BirthBazi,
    child: &BirthBazi,
    ancestral_virtue: i16,
) -> Sex {
    // 父母各八宇，子女流年二字，共十八字。
    let yang = i32::from(father.yang_count())
        + i32::from(mother.yang_count())
        + i32::from(child.year_stem_yang())
        + i32::from(child.year_branch_yang());
    if yang == 18 {
        // 纯阳则极而反阴生女。
        return Sex::Female;
    }
    if yang == 0 {
        // 纯阴则极而反阳生男。
        return Sex::Male;
    }
    let tone = i32::from(ancestral_virtue / 50).clamp(-2, 2);
    sex_for_bucket(mixed_bucket(father, mother, child), tone)
}

/// 十八字混合桶的男性阈值：`131/256 = 51.17%`，即约 105:100。
const SEX_MALE_THRESHOLD: i32 = 131;
/// 祖德每 +50 把阈值移动 8/256（约 3.1 个百分点）。
const SEX_THRESHOLD_PER_TONE: i32 = 8;

/// 按十八字混合桶与祖德给性别。
///
/// R66 v1 用“固定九阳中心”在真实出生上是 59 男 / 7 女；v2 用“父母阳数中心 +
/// 子女流年”仍是 27 男 / 40 女。真实八字的阳数不是均匀分布，任何单一阳数阈值
/// 都会随父母配对移动。这里改成对十八字阳/阴位做确定性混合，把阈值固定在
/// 131/256（51.17% 男）；父母八字、子女流年与祖德仍然全部是输入，祖德只把
/// 阈值小幅推高或压低。纯阳/纯阴仍优先反转。
fn sex_for_bucket(bucket: u8, tone: i32) -> Sex {
    let threshold = SEX_MALE_THRESHOLD + tone * SEX_THRESHOLD_PER_TONE;
    if i32::from(bucket) < threshold {
        Sex::Male
    } else {
        Sex::Female
    }
}

/// 十八字阳/阴位组成的 18 位掩码，经 SplitMix64 终混出 `0..256` 的确定性桶。
///
/// 它不是随机数：同一组父母与子女八字永远得到同一个桶；混合只是把 18 个
/// 相关位打散，避免旧的“低位乘法”在真实八字上堆在 0..31 的低段。
fn mixed_bucket(father: &BirthBazi, mother: &BirthBazi, child: &BirthBazi) -> u8 {
    let mut mask = 0_u64;
    for bazi in [father, mother] {
        for [stem, branch] in bazi.pillars {
            for value in [stem, branch] {
                mask = (mask << 1) | u64::from(value.is_multiple_of(2));
            }
        }
    }
    mask = (mask << 1) | u64::from(child.year_stem_yang());
    mask = (mask << 1) | u64::from(child.year_branch_yang());
    let mut mixed = mask | (1 << 18);
    mixed ^= mixed >> 30;
    mixed = mixed.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed ^= mixed >> 27;
    mixed = mixed.wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^= mixed >> 31;
    ((mixed >> 56) & 0xff) as u8
}

/// 父母一方已兑现善恶锚点折算的德分。
#[must_use]
pub fn parent_deeds(anchors: &AnchorLedger, being: EntityId) -> i16 {
    let mut sum = 0_i32;
    for record in anchors.records() {
        if record.subject != being || !record.resolved {
            continue;
        }
        sum += match record.cause {
            AnchorCause::Turning => 2,
            AnchorCause::Migration => -1,
            AnchorCause::Disaster | AnchorCause::Plague | AnchorCause::Conflict => -2,
        };
    }
    i16::try_from(sum.clamp(-i32::from(MAX_PARENT_DEEDS), i32::from(MAX_PARENT_DEEDS))).unwrap_or(0)
}

/// 子代祖德：父母均值 + 双方已兑现善恶锚点的均值。
#[must_use]
pub fn inherited_virtue(
    father_virtue: i16,
    mother_virtue: i16,
    father_deeds: i16,
    mother_deeds: i16,
) -> i16 {
    let parent_mean = (i32::from(father_virtue) + i32::from(mother_virtue)) / 2;
    let deeds_mean = (i32::from(father_deeds) + i32::from(mother_deeds)) / 2;
    let raw = parent_mean.saturating_add(deeds_mean);
    i16::try_from(raw.clamp(
        i32::from(MIN_ANCESTRAL_VIRTUE),
        i32::from(MAX_ANCESTRAL_VIRTUE),
    ))
    .unwrap_or(0)
}

/// 世界日长度。
#[must_use]
pub fn world_days_per_year(state: &WorldState) -> u32 {
    state.rules.days_per_year.max(1)
}

/// 排盘用的年长：只接受 365/366，其它历法回退 365。
#[must_use]
pub fn chart_days_per_year(state: &WorldState) -> u16 {
    match state.meta.clock.days_per_year {
        365 | 366 => state.meta.clock.days_per_year,
        _ => 365,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Being, Location};
    use world_domain::{BasisPoints, Grams};

    fn bazi(pillars: [[u8; 2]; 4]) -> BirthBazi {
        let mut counts = [0_u16; 5];
        for [stem, branch] in pillars {
            counts[usize::from(stem % 5)] += 1;
            counts[usize::from(branch % 5)] += 1;
        }
        BirthBazi {
            pillars,
            element_counts: counts,
        }
    }

    /// 全阳：天干甲丙戊庚、地支子寅辰午。
    fn all_yang() -> BirthBazi {
        bazi([[0, 0], [2, 2], [4, 4], [6, 6]])
    }

    /// 全阴：天干乙丁己辛、地支丑卯巳未。
    fn all_yin() -> BirthBazi {
        bazi([[1, 1], [3, 3], [5, 5], [7, 7]])
    }

    /// 八阳八阴：父母各四阳四阴，子女流年平票。
    fn balanced() -> BirthBazi {
        bazi([[0, 0], [1, 1], [2, 2], [3, 3]])
    }

    #[test]
    fn pure_yang_reverses_to_female() {
        let child = all_yang();
        assert_eq!(
            sex_from_parents(&all_yang(), &all_yang(), &child, 0),
            Sex::Female
        );
    }

    #[test]
    fn pure_yin_reverses_to_male() {
        let child = all_yin();
        assert_eq!(
            sex_from_parents(&all_yin(), &all_yin(), &child, 0),
            Sex::Male
        );
    }

    #[test]
    fn hash_bucket_is_deterministic_and_virtue_shifts_it() {
        // 桶 120 在无祖德时低于 131，判男。
        assert_eq!(sex_for_bucket(120, 0), Sex::Male);
        // 祖德 -100 折 -2，阈值降到 115；同一桶 120 变成女。
        assert_eq!(sex_for_bucket(120, -2), Sex::Female);
        // 桶 130 在无祖德时仍判男，祖德 -50 折 -1 后阈值 123，变成女。
        assert_eq!(sex_for_bucket(130, 0), Sex::Male);
        assert_eq!(sex_for_bucket(130, -1), Sex::Female);
        // 同一输入重复求值必须同结果。
        assert_eq!(sex_for_bucket(120, 0), sex_for_bucket(120, 0));
    }

    /// 256 个混合桶在无祖德时应给出 131/256 = 51.17% 男（约 105:100）。
    ///
    /// 这不是人口模拟：它只证明确定性阈值本身的比例；真实出生数由 R66 的
    /// 多 seed 回放给出，`sex_ratio_targets_the_observed_r66_histogram` 不再
    /// 用阳数直方图，因为真实八字的阳数分布不是均匀的。
    #[test]
    fn mixed_bucket_threshold_is_105_to_100() {
        let male = (0..=255_u8)
            .filter(|bucket| sex_for_bucket(*bucket, 0) == Sex::Male)
            .count();
        assert_eq!(male, 131, "131/256 应为男");
        let share_bp = male * 10_000 / 256;
        assert!(
            (5_100..=5_130).contains(&share_bp),
            "男性占比应约 51.17%，实际 {share_bp} bp"
        );
    }

    #[test]
    fn virtue_shifts_the_majority() {
        // 桶 120：无祖德判男；祖德 -100 折 -2 后阈值 115，同一桶判女。
        assert_eq!(sex_for_bucket(120, 0), Sex::Male);
        assert_eq!(sex_for_bucket(120, -2), Sex::Female);
        // 桶 140：无祖德判女；祖德 +100 折 +2 后阈值 147，同一桶判男。
        assert_eq!(sex_for_bucket(140, 0), Sex::Female);
        assert_eq!(sex_for_bucket(140, 2), Sex::Male);
    }

    #[test]
    fn yang_count_counts_stems_and_branches() {
        assert_eq!(all_yang().yang_count(), 8);
        assert_eq!(all_yin().yang_count(), 0);
        assert_eq!(balanced().yang_count(), 4);
    }

    #[test]
    fn inherited_virtue_uses_parent_mean_and_deeds() {
        assert_eq!(inherited_virtue(20, 0, 4, 0), 12);
        assert_eq!(inherited_virtue(-20, 0, -4, 0), -12);
        assert_eq!(inherited_virtue(100, 100, 20, 20), 100);
        assert_eq!(inherited_virtue(-100, -100, -20, -20), -100);
    }

    fn household_state(founders: u32) -> (WorldState, EntityId, Vec<EntityId>) {
        use world_domain::EntityKind;

        let location = EntityId::from_parts(EntityKind::Location, 1).expect("location id");
        let region = EntityId::from_parts(EntityKind::Region, 1).expect("region id");
        let mut state = WorldState::default();
        state.physical.locations.insert(
            location,
            Location {
                id: location,
                region,
                name: "L".to_owned(),
                food_stock: Grams::ZERO,
                food_capacity: Grams::new(365),
                regen_per_tick: Grams::ZERO,
            },
        );
        let mut ids = Vec::new();
        for counter in 1..=u128::from(founders) {
            let id = EntityId::from_parts(EntityKind::Being, counter).expect("being id");
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("B{counter}"),
                    location,
                    hunger: BasisPoints::ZERO,
                    energy: BasisPoints::ZERO,
                    alive: true,
                },
            );
            state.society.births.insert(
                id,
                BirthRecord {
                    birth_day: -365,
                    birth_hour: 0,
                    birth_minute: 0,
                    sex: Sex::Female,
                    father: None,
                    mother: None,
                    ancestral_virtue: 0,
                    bazi: bazi([[0, 0], [0, 0], [0, 0], [0, 0]]),
                    household_id: 0,
                },
            );
            ids.push(id);
        }
        (state, location, ids)
    }

    #[test]
    fn founders_are_split_by_the_household_size_cycle() {
        let (mut state, _, ids) = household_state(5);
        let last = assign_founder_households(&mut state);
        assert_eq!(last, 3);
        assert_eq!(state.society.births[&ids[0]].household_id, 1);
        assert_eq!(state.society.births[&ids[1]].household_id, 1);
        assert_eq!(state.society.births[&ids[2]].household_id, 2);
        assert_eq!(state.society.births[&ids[3]].household_id, 2);
        assert_eq!(state.society.births[&ids[4]].household_id, 3);
        assert_eq!(state.society.households.len(), 3);
        assert_eq!(state.society.households[&1].members.len(), 2);
        assert_eq!(state.society.households[&2].members.len(), 2);
        assert_eq!(state.society.households[&3].members.len(), 1);
        assert_eq!(assign_founder_households(&mut state), 3, "重复调用不重分");
        assert_eq!(state.society.households.len(), 3);
    }

    #[test]
    fn newborn_inherits_mothers_household_then_fathers() {
        let (mut state, _, ids) = household_state(2);
        assign_founder_households(&mut state);
        let child = EntityId::from_parts(world_domain::EntityKind::Being, 99).expect("child id");
        // 母亲先立户，父亲也立户；母亲优先。
        assert_eq!(newborn_household(&state, ids[1], ids[0]), 1);
        // 母亲未立户时退到父亲。
        state
            .society
            .births
            .get_mut(&ids[0])
            .expect("mother")
            .household_id = 0;
        assert_eq!(newborn_household(&state, ids[1], ids[0]), 1);
        // 父母都未立户时为 0。
        state
            .society
            .births
            .get_mut(&ids[1])
            .expect("father")
            .household_id = 0;
        assert_eq!(newborn_household(&state, ids[1], ids[0]), 0);
        assert!(!state.society.births.contains_key(&child));
    }

    #[test]
    fn a_newborn_is_enrolled_into_its_household() {
        let (mut state, _, _ids) = household_state(2);
        assign_founder_households(&mut state);
        let child = EntityId::from_parts(world_domain::EntityKind::Being, 98).expect("child id");
        enroll_in_household(&mut state, child, 1);
        assert!(state.society.households[&1].members.contains(&child));
        assert_eq!(state.society.households[&1].members.len(), 3);
        assert_eq!(
            household_size(&state, 1),
            2,
            "新成员没有 being 记录，不计 alive"
        );
        enroll_in_household(&mut state, child, 0);
        assert_eq!(state.society.households.len(), 1, "户号 0 不建实体");
    }

    #[test]
    fn household_size_counts_only_the_living() {
        let (mut state, _, ids) = household_state(2);
        assign_founder_households(&mut state);
        state.society.beings.get_mut(&ids[1]).expect("second").alive = false;
        assert_eq!(state.society.households[&1].members.len(), 2);
        assert_eq!(household_size(&state, 1), 1);
        assert_eq!(household_size(&state, 0), 0);
        assert_eq!(household_size(&state, 99), 0);
    }
}
