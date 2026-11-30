//! 一个有代表性的合成世界状态聚合体，仅用于编解码器测量。
//!
//! 这刻意**不是** `world-domain` 的快照 schema：`world-store` 不得依赖
//! `world-domain`（见 `docs/dependency-rules.json`），而编解码器比较需要一个载荷，其
//! *形状*要匹配真实世界状态，而不是一团噪声字节。下面的形状对应
//! `docs/05-domain-runtime-contracts.md` §9.2 描述的聚合体：
//!
//! * 一个带日历与 RNG 状态的世界头，
//! * 带 LOD 索引的区域，
//! * 带需求、特质与有界记忆列表的 `being`，
//! * 非智慧的 `creature`，
//! * 带标签枚举载荷的追加式事件日志，
//! * 以排序的 `Vec` 对表示的聚合索引（绝不用 `HashMap`；遍历顺序不得参与编码），
//! * 以 [`F32Bits`]/[`F64Bits`] 表示的浮点数，从而不涉及十进制格式化。
//!
//! 正是这种混合让编解码器比较有意义：定宽整数、适合 varint 的
//! 小整数、带长度前缀的字符串、`Option` 标签、枚举变体标签、嵌套结构体以及
//! 定长字节数组都出现了。随机字节载荷只会让恰好采用定宽的编解码器占便宜。
//!
//!
//! 提供两种实例规模，对应测量 brief：[`Scale::Small`] 是约 1 KiB
//! 的世界，[`Scale::Large`] 是实体数 ×1024 的同一世界（约 1 MiB）。[`AggregateBatch`]
//! 重复实例直到达到请求的总载荷大小，因此基准测试可以在
//! 1 MiB 与 64 MiB 载荷下使用同一 schema 运行。

use serde::{Deserialize, Serialize};

use crate::bits::{F32Bits, F64Bits};
use crate::codec::Codec;

/// 两种合成实例形状的实体数倍率。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scale {
    /// 约 1 KiB 的世界（少量实体）。
    Small,
    /// 约 1 MiB 的世界（同一 schema，实体数 ×1024）。
    Large,
}

impl Scale {
    /// 相对于 [`Scale::Small`] 的实体倍率。
    #[must_use]
    pub fn multiplier(self) -> usize {
        match self {
            Self::Small => 1,
            Self::Large => 1024,
        }
    }

    /// 用于基准测试输出的稳定名称。
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Small => "small(1 KiB)",
            Self::Large => "large(1 MiB)",
        }
    }
}

/// 一个世界状态快照，形状类似 `world-sim` 交给 `world-store` 的聚合体。
///
/// 字段顺序即编码顺序，不得随意打乱：重排字段会改变
/// 每个已有快照的每个字节（`docs/10` §2.2 规则 1）。新字段在末尾追加，并
/// 提升 schema 版本。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldSnapshotV1 {
    /// 载荷 schema 版本，刻意与容器头重复：用错误的 `T` 解码的载荷
    /// 仍能表明它认为自己属于哪个 schema。
    pub schema_version: u32,
    /// 世界身份与静态配置。
    pub world: WorldMeta,
    /// 整数逻辑日历（`docs/01` §3.2：世界时间中不含墙钟）。
    pub calendar: Calendar,
    /// 带 LOD 索引项的区域。
    pub regions: Vec<Region>,
    /// 有智慧的人物。
    pub beings: Vec<Being>,
    /// 非智慧生物。
    pub creatures: Vec<Creature>,
    /// 追加式的已提交事件日志尾部。
    pub events: Vec<WorldEvent>,
    /// 聚合索引，以有序对存储。
    pub indexes: Indexes,
    /// tick 之后的确定性 RNG 状态。
    pub rng: RngState,
    /// 规范投影的 blake3，随载荷携带以作交叉校验。
    pub projection_hash: [u8; 32],
}

/// 静态世界身份。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldMeta {
    /// 世界 id，跨存档稳定。
    pub world_id: u64,
    /// 该世界所属的宇宙。
    pub universe_id: u64,
    /// 存档代次，每次提交快照时递增。
    pub generation: u32,
    /// 人类可读的世界名（确定性 UTF-8；无依赖区域设置的格式化）。
    pub name: String,
    /// 世界创建时使用的 schema 标签，按声明顺序。
    pub schema_tags: [u16; 4],
    /// 世界是否运行在无界面（仅模拟）会话中。
    pub headless: bool,
}

/// 整数逻辑日历。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calendar {
    /// 自世界创建以来的绝对 tick（整数，绝非墙钟）。
    pub tick: i64,
    /// 当前年内的天序号。
    pub day: u16,
    /// 年序号。
    pub year: u32,
    /// 天内的 tick。
    pub tick_of_day: u32,
}

/// 一个世界区域及其 LOD 索引项。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Region {
    /// 稳定的区域 id。
    pub id: u32,
    /// 父区域（若该区域是嵌套的）。
    pub parent: Option<u32>,
    /// LOD 级别（`0` = 完整模拟）。
    pub lod: u8,
    /// 以世界单位表示的中心位置（整数缩放，无浮点漂移）。
    pub centre: [i32; 3],
    /// 以世界单位表示的半径。
    pub radius: u32,
    /// 调度器使用的人口估计。
    pub population_hint: u32,
    /// 该区域在当前 LOD 下最后一次被模拟的 tick。
    pub last_simulated_tick: i64,
}

/// 一个有智慧的人物。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Being {
    /// 稳定的人物 id。
    pub id: u64,
    /// 人物所在的区域。
    pub region: u32,
    /// 区域内的细粒度位置。
    pub position: [F32Bits; 3],
    /// 当前需求，每一项以规范位表示，范围 `0.0..=1.0`。
    pub needs: [F32Bits; 4],
    /// 稳定的性格特质。
    pub traits: [F32Bits; 5],
    /// 智慧/觉醒阶段。
    pub stage: Stage,
    /// 有界工作记忆；最新的在最后。
    pub memory: Vec<MemoryRecord>,
    /// 人物创建时的 tick。
    pub born_tick: i64,
    /// 位标志（存活、睡眠、对话中……）。
    pub flags: u16,
    /// 累积经验；用 `f64`，因为它在一生中持续累积。
    pub experience: F64Bits,
}

/// 人物的觉醒阶段（显式标签；除声明顺序外绝不依赖判别式）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    /// 仅被动反应。
    Reactive,
    /// 能形成简单计划。
    Planning,
    /// 能反思自身状态。
    Reflective,
    /// 完全可被叙事者感知的主体。
    Awakened,
}

/// 一条记忆条目。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryRecord {
    /// 记忆形成的 tick。
    pub tick: i64,
    /// 显著性，范围 `0.0..=1.0`。
    pub salience: F32Bits,
    /// 被记住的是哪类事物。
    pub subject: SubjectRef,
}

/// 对记忆主体的引用，按种类加标签。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubjectRef {
    /// 另一个人物。
    Being(u64),
    /// 一个生物。
    Creature(u32),
    /// 一个区域。
    Region(u32),
    /// 一个事件。
    Event(u32),
    /// 无外部对象（关于自我的念头）。
    SelfOnly,
}

/// 非智慧生物个体或种群。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Creature {
    /// 稳定的生物 id。
    pub id: u32,
    /// 物种 id。
    pub species: u32,
    /// 生物占据的区域。
    pub region: u32,
    /// 群居生物的种群数量（个体为 `1`）。
    pub population: u32,
    /// 健康度，范围 `0.0..=1.0`。
    pub health: F32Bits,
    /// 攻击性，范围 `0.0..=1.0`。
    pub aggression: F32Bits,
}

/// 一个已提交的世界事件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldEvent {
    /// 单调递增的事件 id（也是日志序号）。
    pub id: u32,
    /// 事件提交时的 tick。
    pub tick: i64,
    /// 引发事件的人或物。
    pub actor: Option<u32>,
    /// 带标签的事件正文。
    pub kind: EventKind,
}

/// 事件正文：带标签的联合类型，因此编解码器写入显式变体索引。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum EventKind {
    /// 人物在区域之间移动。
    Moved {
        /// 起始区域。
        from: u32,
        /// 目标区域。
        to: u32,
    },
    /// 人物说话。
    Spoke {
        /// 话语的 token 数（文本本身在叙事日志中）。
        tokens: u16,
        /// 话语是否针对某个听众。
        addressed: bool,
    },
    /// 一个提案被接受并成为事实。
    ProposalAccepted {
        /// 提案种类标签。
        proposal_kind: u8,
        /// 消耗的预算，以额度的千分之一计。
        budget_millis: u32,
    },
    /// 人物死亡。
    Died {
        /// 死因标签。
        cause: Cause,
    },
    /// 应用了外部输入（导入、用户命令）。
    InputApplied {
        /// 输入序号。
        sequence: u64,
        /// 发送方标签。
        origin: InputOrigin,
    },
}

/// 死因，用带标签的枚举表示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cause {
    /// 衰老。
    Age,
    /// 捕食。
    Predation,
    /// 受伤模拟。
    Injury,
    /// 脚本或叙事设定的原因。
    Scripted,
}

/// 外部输入的来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputOrigin {
    /// studio UI。
    Studio,
    /// CLI 或自动化脚本。
    Script,
    /// 导入的存档。
    Import,
}

/// 聚合索引，以有序对表示。
///
/// 刻意用 `Vec` 而非 `HashMap`：哈希遍历顺序跨进程不确定，
/// 绝不能进入编码后的字节（`docs/10` §2.2 规则 2）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Indexes {
    /// 区域 → 人口数，按区域 id 排序。
    pub population_by_region: Vec<(u32, u32)>,
    /// 物种 → 个体数，按物种 id 排序。
    pub creatures_by_species: Vec<(u32, u32)>,
    /// 阶段 → 人物数，按阶段声明顺序。
    pub beings_by_stage: [u32; 4],
}

/// 确定性 RNG 状态（`world-rng` 拥有真正的算法；这里只是一个状态袋）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RngState {
    /// 流选择器。
    pub stream: u16,
    /// 流中的计数器/位置。
    pub counter: u64,
    /// 不透明的状态字。
    pub words: [u64; 2],
}

/// 一批世界快照，重复直到达到请求的载荷大小。
///
/// 真实存档是一个世界快照；批量的存在是为了让基准测试能达到 64 MiB 而无需
/// 在不同规模下发明另一套 schema。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AggregateBatch {
    /// 批格式标签（不是快照 schema 版本）。
    pub batch_version: u32,
    /// 下面实例的数量。
    pub instance_count: u32,
    /// 第一个实例的 tick，用于健全性检查。
    pub first_tick: i64,
    /// 最后一个实例的 tick。
    pub last_tick: i64,
    /// 实例本身。
    pub instances: Vec<WorldSnapshotV1>,
}

impl AggregateBatch {
    /// 以 `scale` 构造一个批次，其编码载荷在实例粒度允许范围内尽量接近 `target_bytes`。
    ///
    ///
    /// 尺寸通过用 [`Codec::Postcard`]（冻结的默认方案）编码来确定，这样被测的*值*
    /// 对每个编解码器都相同，只有编码器不同。循环会收敛，因为
    /// 实例数按实测尺寸比例调整，几次迭代即可。
    #[must_use]
    pub fn synthetic(scale: Scale, target_bytes: usize) -> Self {
        let mut count = 1usize;
        let mut best = Self::with_instances(scale, count);
        for _ in 0..8 {
            let size = best.encoded_len(Codec::Postcard).max(1);
            if size >= target_bytes {
                // 已到达最小粒度：再少一个实例就会降得太多，不值得。
                if count == 1 || size <= target_bytes + target_bytes / 20 {
                    break;
                }
                count = (count / 2).max(1);
                best = Self::with_instances(scale, count);
                continue;
            }
            let ratio = target_bytes as f64 / size as f64;
            let next = ((count as f64) * ratio).ceil() as usize;
            if next <= count {
                break;
            }
            count = next;
            best = Self::with_instances(scale, count);
        }
        best
    }

    /// 用精确数量的实例构造批次。
    #[must_use]
    pub fn with_instances(scale: Scale, instances: usize) -> Self {
        let instances: Vec<WorldSnapshotV1> = (0..instances)
            .map(|index| synthesize_world(scale, index as u64))
            .collect();
        let first_tick = instances.first().map_or(0, |world| world.calendar.tick);
        let last_tick = instances.last().map_or(0, |world| world.calendar.tick);
        Self {
            batch_version: 1,
            instance_count: u32::try_from(instances.len()).unwrap_or(u32::MAX),
            first_tick,
            last_tick,
            instances,
        }
    }

    /// 用 `codec` 编码批次，用于尺寸测量。
    #[must_use]
    pub fn payload(&self, codec: Codec) -> Vec<u8> {
        codec
            .serialize(self)
            .expect("the synthetic aggregate must serialise with every codec")
    }

    /// 在 `codec` 下的编码载荷长度。
    #[must_use]
    pub fn encoded_len(&self, codec: Codec) -> usize {
        self.payload(codec).len()
    }
}

/// 确定性的、无依赖的填充数据，使合成载荷没有运行时熵。
///
/// SplitMix64：小巧、可用无状态种子初始化、在每个平台上都相同。仅用于填充
/// 合成 schema；它不是世界 RNG，也不是快照格式的一部分。
struct SplitMix64(u64);

impl SplitMix64 {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    fn next_u16(&mut self) -> u16 {
        (self.next_u64() >> 48) as u16
    }

    fn next_u8(&mut self) -> u8 {
        (self.next_u64() >> 56) as u8
    }

    /// `0.0..=1.0` 范围内的值，由整数字位构造（无超越函数）。
    fn next_unit_f32(&mut self) -> F32Bits {
        let raw = self.next_u32() >> 8; // 24 个有效位
        F32Bits::from_f32(raw as f32 / 16_777_216.0).expect("0..=1 is finite")
    }

    fn next_unit_f64(&mut self) -> F64Bits {
        let raw = self.next_u64() >> 11; // 53 个有效位
        F64Bits::from_f64(raw as f64 / 9_007_199_254_740_992.0).expect("0..=1 is finite")
    }

    fn below(&mut self, bound: u32) -> u32 {
        if bound == 0 {
            return 0;
        }
        self.next_u32() % bound
    }

    fn pick<T: Copy>(&mut self, options: &[T]) -> T {
        let index = (self.next_u32() as usize) % options.len();
        options[index]
    }
}

/// 构造一个确定性的合成世界。
fn synthesize_world(scale: Scale, index: u64) -> WorldSnapshotV1 {
    let multiplier = scale.multiplier();
    let mut rng = SplitMix64::new(0x5EED_0000 ^ index.wrapping_mul(0x9E37_79B9));
    let tick = 1_000_i64 + (index as i64) * 37;

    let region_count = 3 * multiplier;
    let being_count = 6 * multiplier;
    let creature_count = 4 * multiplier;
    let event_count = 12 * multiplier;

    let regions: Vec<Region> = (0..region_count)
        .map(|region_index| Region {
            id: region_index as u32,
            parent: if region_index == 0 { None } else { Some(0) },
            lod: (region_index % 3) as u8,
            centre: [
                rng.next_u32() as i32 % 4096,
                rng.next_u32() as i32 % 4096,
                rng.next_u32() as i32 % 64,
            ],
            radius: 32 + rng.below(512),
            population_hint: rng.below(50_000),
            last_simulated_tick: tick - (rng.below(600) as i64),
        })
        .collect();

    let beings: Vec<Being> = (0..being_count)
        .map(|being_index| Being {
            id: (index << 32) | being_index as u64,
            region: rng.below(region_count as u32),
            position: [
                rng.next_unit_f32(),
                rng.next_unit_f32(),
                rng.next_unit_f32(),
            ],
            needs: [
                rng.next_unit_f32(),
                rng.next_unit_f32(),
                rng.next_unit_f32(),
                rng.next_unit_f32(),
            ],
            traits: [
                rng.next_unit_f32(),
                rng.next_unit_f32(),
                rng.next_unit_f32(),
                rng.next_unit_f32(),
                rng.next_unit_f32(),
            ],
            stage: rng.pick(&[
                Stage::Reactive,
                Stage::Planning,
                Stage::Reflective,
                Stage::Awakened,
            ]),
            memory: (0..2)
                .map(|memory_index| MemoryRecord {
                    tick: tick - (memory_index as i64) * 11,
                    salience: rng.next_unit_f32(),
                    subject: match rng.below(5) {
                        0 => SubjectRef::Being(rng.next_u64()),
                        1 => SubjectRef::Creature(rng.next_u32()),
                        2 => SubjectRef::Region(rng.below(region_count as u32)),
                        3 => SubjectRef::Event(rng.below(event_count as u32)),
                        _ => SubjectRef::SelfOnly,
                    },
                })
                .collect(),
            born_tick: tick - (rng.below(100_000) as i64),
            flags: rng.next_u16() & 0x00FF,
            experience: rng.next_unit_f64(),
        })
        .collect();

    let creatures: Vec<Creature> = (0..creature_count)
        .map(|creature_index| Creature {
            id: creature_index as u32,
            species: rng.below(64),
            region: rng.below(region_count as u32),
            population: 1 + rng.below(500),
            health: rng.next_unit_f32(),
            aggression: rng.next_unit_f32(),
        })
        .collect();

    let events: Vec<WorldEvent> = (0..event_count)
        .map(|event_index| WorldEvent {
            id: event_index as u32,
            tick: tick - (rng.below(200) as i64),
            actor: if rng.below(2) == 0 {
                None
            } else {
                Some(rng.below(being_count as u32))
            },
            kind: match rng.below(5) {
                0 => EventKind::Moved {
                    from: rng.below(region_count as u32),
                    to: rng.below(region_count as u32),
                },
                1 => EventKind::Spoke {
                    tokens: rng.next_u16() % 512,
                    addressed: rng.below(2) == 0,
                },
                2 => EventKind::ProposalAccepted {
                    proposal_kind: rng.next_u8() % 8,
                    budget_millis: rng.below(5_000),
                },
                3 => EventKind::Died {
                    cause: rng.pick(&[
                        Cause::Age,
                        Cause::Predation,
                        Cause::Injury,
                        Cause::Scripted,
                    ]),
                },
                _ => EventKind::InputApplied {
                    sequence: rng.next_u64(),
                    origin: rng.pick(&[
                        InputOrigin::Studio,
                        InputOrigin::Script,
                        InputOrigin::Import,
                    ]),
                },
            },
        })
        .collect();

    let mut population_by_region: Vec<(u32, u32)> = (0..region_count as u32)
        .map(|region| {
            let population = beings.iter().filter(|being| being.region == region).count() as u32;
            (region, population)
        })
        .collect();
    population_by_region.sort_unstable_by_key(|(region, _)| *region);

    let mut beings_by_stage = [0u32; 4];
    for being in &beings {
        let slot = match being.stage {
            Stage::Reactive => 0,
            Stage::Planning => 1,
            Stage::Reflective => 2,
            Stage::Awakened => 3,
        };
        beings_by_stage[slot] += 1;
    }

    // 按物种 id 排序：`Vec` 顺序即编码顺序，因此必须是稳定的键顺序。
    let mut creatures_by_species: Vec<(u32, u32)> = creatures
        .iter()
        .map(|creature| (creature.species, creature.population))
        .collect();
    creatures_by_species.sort_unstable_by_key(|(species, _)| *species);

    let mut projection_hasher = blake3::Hasher::new();
    projection_hasher.update(&tick.to_le_bytes());
    projection_hasher.update(&(index as u32).to_le_bytes());
    let projection_hash: [u8; 32] = projection_hasher.finalize().into();

    WorldSnapshotV1 {
        schema_version: 1,
        world: WorldMeta {
            world_id: 0x5EED_0000_0000_0000_u64 ^ index,
            universe_id: 7,
            generation: index as u32,
            name: format!("synthetic-world-{index}"),
            schema_tags: [1, 0, 0, 0],
            headless: true,
        },
        calendar: Calendar {
            tick,
            day: (tick % 360) as u16,
            year: 1 + (tick / 360) as u32,
            tick_of_day: (tick % 360) as u32,
        },
        regions,
        beings,
        creatures,
        events,
        indexes: Indexes {
            population_by_region,
            creatures_by_species,
            beings_by_stage,
        },
        rng: RngState {
            stream: 1,
            counter: tick as u64,
            words: [rng.next_u64(), rng.next_u64()],
        },
        projection_hash,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_worlds_are_deterministic() {
        let first = synthesize_world(Scale::Small, 3);
        let second = synthesize_world(Scale::Small, 3);
        assert_eq!(first, second);

        let other = synthesize_world(Scale::Small, 4);
        assert_ne!(first, other, "different instance indices must differ");
    }

    #[test]
    fn small_instance_is_about_a_kilobyte() {
        let batch = AggregateBatch::with_instances(Scale::Small, 1);
        let size = batch.encoded_len(Codec::Postcard);
        assert!(
            (600..=2_500).contains(&size),
            "small instance should be ~1 KiB, measured {size} bytes"
        );
    }

    #[test]
    fn large_instance_is_about_a_megabyte() {
        let batch = AggregateBatch::with_instances(Scale::Large, 1);
        let size = batch.encoded_len(Codec::Postcard);
        assert!(
            (500_000..=3_000_000).contains(&size),
            "large instance should be ~1 MiB, measured {size} bytes"
        );
    }

    #[test]
    fn sized_batches_reach_their_target_within_granularity() {
        let target = 1_000_000;
        let batch = AggregateBatch::synthetic(Scale::Small, target);
        let size = batch.encoded_len(Codec::Postcard);
        assert!(
            size >= target * 9 / 10 && size <= target * 6 / 5,
            "expected ~{target} bytes, measured {size}"
        );
    }

    #[test]
    fn every_codec_round_trips_the_synthetic_payload() {
        let batch = AggregateBatch::with_instances(Scale::Small, 2);
        for codec in Codec::ALL {
            let bytes = batch.payload(*codec);
            let decoded: AggregateBatch = codec.deserialize(&bytes).expect("decode");
            assert_eq!(decoded, batch, "codec {codec}");
        }
    }

    #[test]
    fn encoded_payloads_are_byte_stable_across_runs() {
        let batch = AggregateBatch::with_instances(Scale::Small, 2);
        for codec in Codec::ALL {
            assert_eq!(batch.payload(*codec), batch.payload(*codec), "{codec}");
        }
    }
}
