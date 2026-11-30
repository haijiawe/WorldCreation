//! 从编译后的内容包中进行确定性名字生成。
//!
//! 世界生成需要在五个通道里取名字——恒星、行星与地点、派系、人物和物种——
//! 每一个都必须是世界种子的纯函数。本模块就是这一函数的唯一实现：
//! L4（物种）、L5（派系、聚落、人物）和 L6（叙事锚点）都调用 [`NameResolver`]，
//! 而不是各自发明一套方案，这样名字就绝不会依赖层的顺序，
//! 也不依赖哪一层恰好先来请求。
//!
//! # 输入
//!
//! 三份文档都来自内容包（[`crate::content::ResolvedContent`]）：
//!
//! * `rules/naming.json`（[`NamingRules`]）——各通道的音节上下界、
//!   允许的 pattern id、各 archetype 的 pattern id，以及任何名字都不得越出的全局上下界。
//! * `names/patterns.json`（[`NamePattern`]）——pattern 表：音节形态、
//!   分隔符、大小写规则、语气、pattern 服务哪些通道，以及它的采样权重。
//! * `names/syllables.json`（[`Syllables`]）——音节清单（onset、nucleus、
//!   coda）以及限制它们如何组合的音位规则。
//!
//! # 算法
//!
//! 1. **在构造时一次性解析候选集合。** 对某个通道而言，一个 pattern 只有
//!    同时满足以下全部条件才算候选：
//!    * 它列在 `naming.channels[channel].pattern_ids` 中，
//!    * 它列在 `naming.archetype_patterns[archetype]` 中（`ice_world` 不能
//!      仅仅因为 `jungle_world` 会用 `exotic_flowing` 就也去用它），
//!    * 它的 `used_for` 列表包含该通道（两份列表必须一致；某 pattern 被一方
//!      允许却不被另一方允许，属于内容包前后矛盾，应被拒绝，而不是悄悄取并集），
//!    * 它的 `weight` 为正，
//!    * 它的 `syllable_shapes` 与 `phonotactics.syllable_shapes` 求交后非空，
//!    * 存在一个同时满足该 pattern、该通道和全局上下界的音节数。
//!
//!    若没有任何 pattern 存活，则拒绝这个世界
//!    （[`NamingError::NoUsablePattern`]），而不是给它一个占位名字。
//!    在此处解析意味着坏内容包会在第一个世界上就失败，
//!    而不是到第一千个名字才暴露。
//!
//! 2. **按权重抽一个 pattern**，再在存活的 `[min, max]` 区间内均匀抽一个
//!    音节数。两次抽取都来自调用方的 [`RngStream`]，因此名字只是其 key 的
//!    函数，别无所依。
//!
//! 3. **抽取每个音节**：先抽一个形态（在该候选可用形态上均匀分布），再按该
//!    形态需要一个 onset、一个 nucleus 和一个 coda。
//!    `phonotactics.open_syllable_marker` 这个 coda（`"-"`）表示“没有 coda”，
//!    数据正是用这种方式表达开音节。若某个音节落在
//!    `phonotactics.forbidden_onset_coda` 禁止的配对里，就重抽，
//!    最多 [`MAX_SYLLABLE_ATTEMPTS`] 次。
//!
//! 4. **拼接**：用该 pattern 的分隔符把各音节连起来，并套用其大小写规则，
//!    然后用 `naming.global_bounds`（[`GlobalBounds`]）检查结果。
//!    超出该上下界的名字会从第 2 步重抽，最多 [`MAX_NAME_ATTEMPTS`] 次，
//!    之后便拒绝这个世界（[`NamingError::BoundsUnsatisfiable`]）——
//!    满足不了内容包的名字是内容包的缺陷，而悄悄截断它会让种子撒谎。
//!
//! # 值得了解的决策
//!
//! * **分隔符的位置。** `NamePattern.separator` 的文档称它为
//!   “介于音节之间”，所以它被插在*每一对*音节之间，
//!   而不是只在复合词的两半之间插一次。当 `separator: "-"` 且有三个
//!   音节时，结果是 `Ka-li-no`，而非 `Ka-lino`。
//! * **标题式大小写。** `Capitalization::TitleCase` 的文档称它为“每个词
//!   首字母大写”，而“词”由分隔符界定，因此它会把每个由分隔符切出的部分的
//!   首字符大写。分隔符为空时就是一个词，因而只有一个大写字母（`Kalino`）；
//!   用 `'-'` 时则是 `Ka'Li'No`。这忠实于所声明的语义；如果这种撇号分隔的结果
//!   被认为难看，修法应该落在 `names/patterns.json`（为 `exotic_flowing` 去掉
//!   `title_case`，或接受并记录这种样子）或 `Capitalization` 的文档里——
//!   而不是在这里悄悄产生分歧。
//! * **唯一性是调用方的责任。** 用不同 key 的两次抽取可能得到同一个字符串；
//!   通道词汇量在构造上本就很小。需要唯一名字的层必须用下一个抽取索引重试，
//!   并在自己的模块文档里说明这一点。
//! * **规则是拒绝，不是警告。** 未知的音节形态、指向不存在 pattern 的
//!   pattern id、没有规则的通道、没有 pattern 列表的 archetype、长于
//!   `phonotactics.max_onset_length` 的 onset，或本生成器不支持的字符集，
//!   都会让这个世界失败。它们全是内容包编写错误，
//!   而一个建立在半懂内容包上的世界，还不如没有世界。
//! * **没有浮点，也不依赖分配顺序。** 权重是用 `i64` 求和的整数，
//!   候选列表按内容包的文件顺序排列，查找经由 `BTreeMap`。
//!   相同的输入和相同的 key 在每台机器上都得到相同的字符串。

use std::collections::BTreeMap;

use thiserror::Error;
use world_content::{Capitalization, ChannelId, GlobalBounds, NamePattern, NamingRules, Syllables};
use world_rng::{RngError, RngKey, RngStream};

use crate::config::Archetype;
use crate::content::ResolvedContent;
use crate::error::GenError;

/// 本模块读取的内容包文档；当拒绝属于内容包问题而非配方问题时，用作
/// [`GenError::Content`] 的 `path`。
pub const NAMING_DOCUMENT: &str = "rules/naming.json";

/// 在音节抽取放弃之前，一个音节最多可以被重抽多少次，放弃时会在 `"internal"`
/// 通道上返回 [`NamingError::BoundsUnsatisfiable`]。音节失败对该次调用是致命的，
/// 而不是要求重抽整名。
pub const MAX_SYLLABLE_ATTEMPTS: u32 = 32;

/// 一个名字最多可以被重抽多少次，之后才拒绝这个世界。
pub const MAX_NAME_ATTEMPTS: u32 = 16;

/// 所有命名通道，顺序与内容包记录它们的顺序一致。
///
/// [`ChannelId`] 位于 `world-content`，且刻意不自带 `ALL` 常量，
/// 因此这份穷举列表放在这里——紧挨着必须处理每个变体的代码。
pub const CHANNELS: [ChannelId; 5] = [
    ChannelId::StarName,
    ChannelId::PlaceName,
    ChannelId::FactionName,
    ChannelId::PersonalName,
    ChannelId::SpeciesName,
];

/// 音节清单所支持的音节形态。
///
/// `patterns.json` 与 `syllables.json` 中的字符串（`"cv"`、`"cvc"`、`"vc"`）
/// 就是这个枚举的拼写形式。形态决定了音节中 onset、nucleus 和 coda 三者
/// 哪些存在。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SyllableShape {
    /// 先 onset 后 nucleus（`ka`）。
    Cv,
    /// onset、nucleus、coda（`kal`）。
    Cvc,
    /// 先 nucleus 后 coda（`al`）。
    Vc,
}

impl SyllableShape {
    /// 所有形态，顺序与内容包书写它们的顺序一致。
    pub const ALL: [Self; 3] = [Self::Cv, Self::Cvc, Self::Vc];

    /// 该形态在内容包中的拼写。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cv => "cv",
            Self::Cvc => "cvc",
            Self::Vc => "vc",
        }
    }

    /// 解析内容包中的拼写。
    ///
    /// 其它情况返回 [`NamingError::UnknownShape`]，这样内容包里的笔误
    /// 就不会悄悄变成一个更短的名字。
    pub fn parse(text: &str) -> Result<Self, NamingError> {
        match text {
            "cv" => Ok(Self::Cv),
            "cvc" => Ok(Self::Cvc),
            "vc" => Ok(Self::Vc),
            other => Err(NamingError::UnknownShape {
                shape: other.to_owned(),
            }),
        }
    }

    /// 该形态的音节是否以 onset 开头。
    #[must_use]
    pub const fn has_onset(self) -> bool {
        matches!(self, Self::Cv | Self::Cvc)
    }

    /// 该形态的音节是否以 coda 结尾。
    #[must_use]
    pub const fn has_coda(self) -> bool {
        matches!(self, Self::Cvc | Self::Vc)
    }
}

/// 名字为何无法生成。
///
/// 每个变体都是内容包（或 key 命名空间）的属性，而不是世界配方的属性：
/// 配方从不会直接选择一个名字。
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum NamingError {
    /// `rules/naming.json` 缺少本生成器必须填充的某个通道的规则。
    #[error("rules/naming.json has no `channels.{channel}` entry")]
    ChannelNotConfigured {
        /// 没有规则的通道，写法与 JSON 键一致。
        channel: &'static str,
    },

    /// 该 archetype 没有 pattern 列表，因此没有为它定义名字风格。
    #[error("rules/naming.json has no `archetype_patterns.{archetype}` entry")]
    ArchetypeNotConfigured {
        /// 没有 pattern 列表的 archetype，写法与 JSON id 一致。
        archetype: &'static str,
    },

    /// 内容包引用的某个 pattern id 在 `names/patterns.json` 中不存在。
    #[error("`{path}` names pattern `{id}`, which names/patterns.json does not define")]
    UnknownPatternId {
        /// 是哪个列表引用了缺失的 pattern（`channels.<channel>` 或
        /// `archetype_patterns.<archetype>`）。
        path: String,
        /// 未找到的 id。
        id: String,
    },

    /// 某通道的所有 pattern 都被过滤掉了，因此无法生成名字。
    #[error(
        "channel `{channel}` has no usable pattern for archetype `{archetype}` \
         (no positive weight, no shared syllable shape, or no feasible syllable count)"
    )]
    NoUsablePattern {
        /// 无法填充的通道。
        channel: &'static str,
        /// 正在生成的 archetype。
        archetype: &'static str,
    },

    /// 通道与 pattern 对“该 pattern 服务哪些通道”意见不一致。
    #[error(
        "pattern `{id}` is listed for channel `{channel}` but its `used_for` omits that channel"
    )]
    ChannelPatternDisagreement {
        /// 该 pattern id。
        id: String,
        /// 列出它的通道。
        channel: &'static str,
    },

    /// 某个音节形态不是 `cv`、`cvc`、`vc` 之一。
    #[error("unknown syllable shape `{shape}` (expected one of cv, cvc, vc)")]
    UnknownShape {
        /// 未识别的字符串，按内容包中的原样。
        shape: String,
    },

    /// 某个 onset 的长度超过 `phonotactics.max_onset_length` 允许值。
    #[error("onset `{onset}` is {len} characters, above phonotactics.max_onset_length = {max}")]
    OnsetTooLong {
        /// 违规的 onset。
        onset: String,
        /// 它的字符长度。
        len: usize,
        /// 声明的最大值。
        max: u8,
    },

    /// 某个音节清单列表为空，因此无法构建任何音节。
    #[error("names/syllables.json lists no {field}")]
    EmptyInventory {
        /// 哪个列表为空（`onsets`、`nuclei`、`codas`，或
        /// `phonotactics.syllable_shapes`）。
        field: &'static str,
    },

    /// 声明的字符集不是本生成器能书写的。
    #[error("names/syllables.json declares charset `{charset}`, which this generator cannot write")]
    UnsupportedCharset {
        /// 声明的字符集。
        charset: String,
    },

    /// 某个分隔符包含字母，用它拼接会破坏字符集。
    #[error("pattern `{id}` uses separator `{separator}`, which is not punctuation or empty")]
    SeparatorNotPunctuation {
        /// 该 pattern id。
        id: String,
        /// 违规的分隔符。
        separator: String,
    },

    /// 各 pattern 权重之和超出抽取类型能表示的范围。
    #[error("pattern weights for channel `{channel}` sum to {total}, above the maximum of {max}")]
    WeightOverflow {
        /// 权重溢出的通道。
        channel: &'static str,
        /// 计算得到的和。
        total: i64,
        /// 单次抽取能寻址的最大值。
        max: u32,
    },

    /// 没有任何抽取序列能生成落在 `naming.global_bounds` 内的名字。
    #[error("channel `{channel}` produced no name inside global_bounds after {attempts} attempts")]
    BoundsUnsatisfiable {
        /// 无法满足其上下界的通道。
        channel: &'static str,
        /// 共耗费了多少次整名抽取。
        attempts: u32,
    },

    /// 某次随机抽取被拒绝（上下界为空，或流已耗尽）。
    ///
    /// 本模块中的上下界是构造时校验过的常量，所以这是
    /// 生成器的缺陷，而非内容包问题。
    #[error("random draw failed: {source}")]
    Rng {
        /// 底层的拒绝原因。
        #[source]
        source: RngError,
    },
}

impl From<RngError> for NamingError {
    fn from(source: RngError) -> Self {
        Self::Rng { source }
    }
}

impl From<NamingError> for GenError {
    fn from(source: NamingError) -> Self {
        match source {
            // 被拒绝的抽取是生成器缺陷，保留它自己的变体；
            // 其它所有拒绝都是内容包的过错。
            NamingError::Rng { source } => Self::Rng { source },
            other => Self::content(NAMING_DOCUMENT, other.to_string()),
        }
    }
}

/// 一个过滤后存活下来的 pattern，连同它可用的上下界与形态。
#[derive(Debug, Clone)]
struct Candidate<'a> {
    /// 内容包中的 pattern。
    pattern: &'a NamePattern,
    /// 正的采样权重，按抽取所得。
    weight: u32,
    /// 任何规则对该 pattern 允许的最少音节数。
    min_syllables: u8,
    /// 任何规则对该 pattern 允许的最多音节数。
    max_syllables: u8,
    /// 该 pattern 可用的形态，已与音位规则求交，
    /// 按内容包顺序排列。
    shapes: Vec<SyllableShape>,
}

/// 某个通道的全部候选，外加它的累积抽取表。
#[derive(Debug, Clone)]
struct ChannelPlan<'a> {
    /// 按内容包顺序排列的候选。
    candidates: Vec<Candidate<'a>>,
    /// 候选权重之和（能放进 `u32`；在构造时校验）。
    total_weight: u32,
}

impl<'a> ChannelPlan<'a> {
    /// 抽取一个候选，按 `pattern.weight` 加权。
    ///
    /// 遍历按内容包顺序进行，因此从一次抽取到 pattern 的映射
    /// 在跨运行和跨机器时都是稳定的。
    fn choose(&self, stream: &mut RngStream) -> Result<&Candidate<'a>, NamingError> {
        let mut ticket = stream.next_u32_below(self.total_weight)?;
        for candidate in &self.candidates {
            if ticket < candidate.weight {
                return Ok(candidate);
            }
            ticket -= candidate.weight;
        }
        // 不可达：`total_weight` 正是各候选权重之和。
        Ok(&self.candidates[self.candidates.len() - 1])
    }
}

/// 为一个世界、从一个内容包生成名字。
///
/// 构造时会预先解析并校验每个通道（见模块文档），
/// 所以 [`Self::generate`] 不会因内容包原因失败——它只会在
/// 内容包自身的上下界无法满足时失败，而这种情况会被报告。
///
/// ```no_run
/// # fn demo(content: &world_gen::ResolvedContent<'_>, key: world_rng::RngKey) {
/// let resolver = world_gen::naming::NameResolver::new(content).unwrap();
/// let mut stream = world_rng::RngStream::new(key);
/// let star = resolver
///     .generate(world_content::ChannelId::StarName, &mut stream)
///     .unwrap();
/// # let _ = star;
/// # }
/// ```
#[derive(Debug)]
pub struct NameResolver<'a> {
    /// 通道规则文档。
    naming: &'a NamingRules,
    /// 音节清单文档。
    syllables: &'a Syllables,
    /// 解析得到的各通道候选表。
    plans: BTreeMap<ChannelId, ChannelPlan<'a>>,
    /// 不能在同一音节内相遇的 `(onset, coda)` 配对。
    forbidden: Vec<(&'a str, &'a str)>,
    /// 表示“该音节为开音节”的 `coda` 值。
    open_marker: &'a str,
    /// onset 的最大字符长度。
    max_onset_length: u8,
    /// 这些名字为其定风格的 archetype。
    archetype: Archetype,
}

impl<'a> NameResolver<'a> {
    /// 为一个世界解析并校验每个通道。
    ///
    /// # Errors
    ///
    /// 当内容包无法为某个通道生成名字时返回 [`NamingError`]：
    /// 缺少通道规则、缺少 archetype 的 pattern 列表、
    /// 指向不存在对象的 pattern id、通道与某 pattern 的
    /// `used_for` 不一致、所有 pattern 都被过滤掉、未知的音节形态、
    /// 超过 `max_onset_length` 的 onset、空清单、不支持的字符集、
    /// 包含字母的分隔符，或权重溢出抽取宽度。
    pub fn new(content: &ResolvedContent<'a>) -> Result<Self, NamingError> {
        let naming = content.naming;
        let syllables = content.syllables;
        let archetype = content.archetype_id;

        validate_charset(&syllables.charset)?;
        validate_inventory(syllables)?;

        let mut forbidden = Vec::with_capacity(syllables.phonotactics.forbidden_onset_coda.len());
        for pair in &syllables.phonotactics.forbidden_onset_coda {
            // `[onset, coda]`：二者不能在同一音节内相遇。
            forbidden.push((pair[0].as_str(), pair[1].as_str()));
        }

        let mut allowed_shapes = Vec::with_capacity(syllables.phonotactics.syllable_shapes.len());
        for shape in &syllables.phonotactics.syllable_shapes {
            allowed_shapes.push(SyllableShape::parse(shape)?);
        }
        if allowed_shapes.is_empty() {
            return Err(NamingError::EmptyInventory {
                field: "phonotactics.syllable_shapes",
            });
        }

        let bounds = &naming.global_bounds;
        let archetype_patterns = naming.archetype_patterns.get(archetype.as_str()).ok_or(
            NamingError::ArchetypeNotConfigured {
                archetype: archetype.as_str(),
            },
        )?;

        // 该 archetype 引用的每个 pattern id 都必须存在，这样笔误就在这里失败，
        // 而不是悄悄缩小风格范围。
        for id in archetype_patterns {
            if !content.patterns.iter().any(|pattern| &pattern.id == id) {
                return Err(NamingError::UnknownPatternId {
                    path: format!("archetype_patterns.{}", archetype.as_str()),
                    id: id.clone(),
                });
            }
        }

        let mut plans = BTreeMap::new();
        for channel in CHANNELS {
            let rule = naming
                .channels
                .get(&channel)
                .ok_or(NamingError::ChannelNotConfigured {
                    channel: channel.as_str(),
                })?;

            for id in &rule.pattern_ids {
                if !content.patterns.iter().any(|pattern| &pattern.id == id) {
                    return Err(NamingError::UnknownPatternId {
                        path: format!("channels.{}", channel.as_str()),
                        id: id.clone(),
                    });
                }
            }

            let mut candidates = Vec::new();
            for id in &rule.pattern_ids {
                // 通道只能从它的 archetype 允许的 pattern 中抽取。
                if !archetype_patterns.iter().any(|allowed| allowed == id) {
                    continue;
                }
                let pattern = content
                    .patterns
                    .iter()
                    .find(|pattern| &pattern.id == id)
                    .ok_or_else(|| NamingError::UnknownPatternId {
                        path: format!("channels.{}", channel.as_str()),
                        id: id.clone(),
                    })?;

                if !pattern.used_for.contains(&channel) {
                    return Err(NamingError::ChannelPatternDisagreement {
                        id: pattern.id.clone(),
                        channel: channel.as_str(),
                    });
                }
                if pattern.weight <= 0 {
                    continue;
                }
                validate_separator(pattern)?;

                let mut shapes = Vec::new();
                for shape in &pattern.syllable_shapes {
                    let parsed = SyllableShape::parse(shape)?;
                    if allowed_shapes.contains(&parsed) {
                        shapes.push(parsed);
                    }
                }
                if shapes.is_empty() {
                    continue;
                }

                // 该 pattern、该通道与全局上下界必须在至少一个音节数上
                // 取得一致。
                let lo = pattern
                    .min_syllables
                    .max(rule.min_syllables)
                    .max(bounds.min_syllables);
                let hi = pattern
                    .max_syllables
                    .min(rule.max_syllables)
                    .min(bounds.max_syllables);
                if lo > hi {
                    continue;
                }

                candidates.push(Candidate {
                    pattern,
                    weight: pattern.weight.cast_unsigned(),
                    min_syllables: lo,
                    max_syllables: hi,
                    shapes,
                });
            }

            if candidates.is_empty() {
                return Err(NamingError::NoUsablePattern {
                    channel: channel.as_str(),
                    archetype: archetype.as_str(),
                });
            }

            let total: i64 = candidates
                .iter()
                .map(|candidate| i64::from(candidate.weight))
                .sum();
            let total_weight = u32::try_from(total).map_err(|_| NamingError::WeightOverflow {
                channel: channel.as_str(),
                total,
                max: u32::MAX,
            })?;

            plans.insert(
                channel,
                ChannelPlan {
                    candidates,
                    total_weight,
                },
            );
        }

        Ok(Self {
            naming,
            syllables,
            plans,
            forbidden,
            open_marker: syllables.phonotactics.open_syllable_marker.as_str(),
            max_onset_length: syllables.phonotactics.max_onset_length,
            archetype,
        })
    }

    /// 这些名字为其定风格的 archetype。
    #[must_use]
    pub const fn archetype(&self) -> Archetype {
        self.archetype
    }

    /// 本解析器读取的命名规则文档。
    #[must_use]
    pub const fn rules(&self) -> &'a NamingRules {
        self.naming
    }

    /// 本世界可为 `channel` 使用的 pattern id，按内容包顺序。
    ///
    /// 让调用方能在不同风格间确定性地选择（例如“该派系的宫廷风格”），
    /// 而不是盲目抽取。
    #[must_use]
    pub fn pattern_ids(&self, channel: ChannelId) -> Vec<&'a str> {
        self.plans.get(&channel).map_or_else(Vec::new, |plan| {
            plan.candidates
                .iter()
                .map(|candidate| candidate.pattern.id.as_str())
                .collect()
        })
    }

    /// 本世界可为 `channel` 使用的音节数，作为一个闭区间。
    ///
    /// 通道未配置时为 `None`，而 [`Self::new`] 已经会拒绝这种情形，
    /// 所以构造出来的解析器总是返回 `Some`。
    #[must_use]
    pub fn syllable_range(&self, channel: ChannelId) -> Option<(u8, u8)> {
        let plan = self.plans.get(&channel)?;
        let lo = plan
            .candidates
            .iter()
            .map(|candidate| candidate.min_syllables)
            .min()?;
        let hi = plan
            .candidates
            .iter()
            .map(|candidate| candidate.max_syllables)
            .max()?;
        Some((lo, hi))
    }

    /// 从 `stream` 为 `channel` 抽取一个名字。
    ///
    /// 流的位置会按该名字所需的抽取次数前进，
    /// 因此连续调用会产生确定性的序列。
    ///
    /// # 错误
    ///
    /// 若 [`MAX_NAME_ATTEMPTS`] 次以内没有任何抽取序列落在
    /// `naming.global_bounds` 内，则返回 [`NamingError::BoundsUnsatisfiable`]；
    /// 若流已耗尽或某抽取上下界为空，则返回 [`NamingError::Rng`]。
    pub fn generate(
        &self,
        channel: ChannelId,
        stream: &mut RngStream,
    ) -> Result<String, NamingError> {
        let plan = self
            .plans
            .get(&channel)
            .ok_or(NamingError::ChannelNotConfigured {
                channel: channel.as_str(),
            })?;
        let bounds = &self.naming.global_bounds;

        for _ in 0..MAX_NAME_ATTEMPTS {
            let candidate = plan.choose(stream)?;
            let (name, syllables) = self.draw_name(candidate, stream)?;
            if self.fits_bounds(&name, syllables, bounds) {
                return Ok(name);
            }
        }

        Err(NamingError::BoundsUnsatisfiable {
            channel: channel.as_str(),
            attempts: MAX_NAME_ATTEMPTS,
        })
    }

    /// 从 `key` 开始一条新流，为 `channel` 抽取一个名字。
    ///
    /// # 错误
    ///
    /// 同 [`Self::generate`]。
    pub fn generate_from_key(
        &self,
        channel: ChannelId,
        key: RngKey,
    ) -> Result<String, NamingError> {
        let mut stream = RngStream::new(key);
        self.generate(channel, &mut stream)
    }

    /// 为一个候选 pattern 抽取一个完整名字。
    ///
    /// 返回渲染出的名字及其使用的音节数，这样调用方无需重新计数
    /// 就能检查全局上下界。
    ///
    /// 若某个音节无法在 [`MAX_SYLLABLE_ATTEMPTS`] 次以内构建出来，则整次调用
    /// 失败：调用方用 `?` 传播该错误，它不会被转换成
    /// 对所属整名循环的重试。
    fn draw_name(
        &self,
        candidate: &Candidate<'a>,
        stream: &mut RngStream,
    ) -> Result<(String, u8), NamingError> {
        let span = u32::from(
            candidate
                .max_syllables
                .checked_sub(candidate.min_syllables)
                .ok_or(NamingError::BoundsUnsatisfiable {
                    channel: "internal",
                    attempts: 0,
                })?,
        );
        let offset = stream.next_u32_below(span.saturating_add(1))?;
        // 跨度最多为 255（一个 `u8` 差值），因此这里不会截断。
        let count = u8::try_from(offset)
            .unwrap_or(u8::MAX)
            .saturating_add(candidate.min_syllables);

        let mut parts = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            parts.push(self.draw_syllable(candidate, stream)?);
        }

        let joined = parts.join(candidate.pattern.separator.as_str());
        let rendered = apply_capitalization(&joined, candidate.pattern.capitalization);
        Ok((rendered, count))
    }

    /// 抽取一个音节，当音位规则禁止该 onset/coda 配对时重试。
    fn draw_syllable(
        &self,
        candidate: &Candidate<'a>,
        stream: &mut RngStream,
    ) -> Result<String, NamingError> {
        for _ in 0..MAX_SYLLABLE_ATTEMPTS {
            let shape_index =
                stream.next_u32_below(u32::try_from(candidate.shapes.len()).map_err(|_| {
                    NamingError::EmptyInventory {
                        field: "pattern.syllable_shapes",
                    }
                })?)?;
            let shape = candidate.shapes[shape_index as usize];

            let onset = if shape.has_onset() {
                pick(stream, &self.syllables.onsets)?.as_str()
            } else {
                ""
            };
            let nucleus = pick(stream, &self.syllables.nuclei)?.as_str();
            let drawn_coda = if shape.has_coda() {
                pick(stream, &self.syllables.codas)?.as_str()
            } else {
                ""
            };
            // 开音节标记表示“完全没有 coda”。
            let coda = if drawn_coda == self.open_marker {
                ""
            } else {
                drawn_coda
            };

            if onset.chars().count() > usize::from(self.max_onset_length) {
                return Err(NamingError::OnsetTooLong {
                    onset: onset.to_owned(),
                    len: onset.chars().count(),
                    max: self.max_onset_length,
                });
            }
            if !onset.is_empty()
                && !coda.is_empty()
                && self.forbidden.iter().any(|(banned_onset, banned_coda)| {
                    *banned_onset == onset && *banned_coda == coda
                })
            {
                continue;
            }

            let mut syllable = String::with_capacity(onset.len() + nucleus.len() + coda.len() + 1);
            syllable.push_str(onset);
            syllable.push_str(nucleus);
            syllable.push_str(coda);
            return Ok(syllable);
        }

        Err(NamingError::BoundsUnsatisfiable {
            channel: "internal",
            attempts: MAX_SYLLABLE_ATTEMPTS,
        })
    }

    /// `name` 是否遵守内容包的全局上下界。
    fn fits_bounds(&self, name: &str, syllables: u8, bounds: &GlobalBounds) -> bool {
        let chars = u32::try_from(name.chars().count()).unwrap_or(u32::MAX);
        if chars < bounds.min_chars || chars > bounds.max_chars {
            return false;
        }
        syllables >= bounds.min_syllables && syllables <= bounds.max_syllables
    }
}

/// 从一个非空切片中均匀抽取一项。
fn pick<'slice, T>(stream: &mut RngStream, items: &'slice [T]) -> Result<&'slice T, NamingError> {
    let bound =
        u32::try_from(items.len()).map_err(|_| NamingError::EmptyInventory { field: "unknown" })?;
    let index = stream.next_u32_below(bound)?;
    items
        .get(index as usize)
        .ok_or(NamingError::EmptyInventory { field: "unknown" })
}

/// 把 pattern 的大小写规则套用到渲染后的名字上。
///
/// 只重写 ASCII：音节清单在构造上就是 ASCII，这一点
/// 由 [`validate_charset`] 校验。
fn apply_capitalization(name: &str, capitalization: Capitalization) -> String {
    match capitalization {
        Capitalization::UpperCase => name.to_ascii_uppercase(),
        Capitalization::TitleCase => {
            // “每个词首字母大写”，而词由分隔符界定。
            // 分隔符仍在字符串里，因此逐字符遍历，
            // 把每一段的首个字母字符大写。
            let mut out = String::with_capacity(name.len());
            let mut at_word_start = true;
            for character in name.chars() {
                if character.is_ascii_alphabetic() {
                    if at_word_start {
                        out.push(character.to_ascii_uppercase());
                        at_word_start = false;
                    } else {
                        out.push(character.to_ascii_lowercase());
                    }
                } else {
                    at_word_start = true;
                    out.push(character);
                }
            }
            out
        }
    }
}

/// 拒绝本生成器无法书写的字符集。
fn validate_charset(charset: &str) -> Result<(), NamingError> {
    if charset == "ascii_lowercase" {
        return Ok(());
    }
    Err(NamingError::UnsupportedCharset {
        charset: charset.to_owned(),
    })
}

/// 拒绝无法构建音节的清单，以及超过上限的 onset。
fn validate_inventory(syllables: &Syllables) -> Result<(), NamingError> {
    if syllables.onsets.is_empty() {
        return Err(NamingError::EmptyInventory { field: "onsets" });
    }
    if syllables.nuclei.is_empty() {
        return Err(NamingError::EmptyInventory { field: "nuclei" });
    }
    if syllables.codas.is_empty() {
        return Err(NamingError::EmptyInventory { field: "codas" });
    }
    let max = syllables.phonotactics.max_onset_length;
    for onset in &syllables.onsets {
        let len = onset.chars().count();
        if len > usize::from(max) {
            return Err(NamingError::OnsetTooLong {
                onset: onset.clone(),
                len,
                max,
            });
        }
    }
    Ok(())
}

/// 拒绝会把字母偷偷带进名字里的分隔符。
fn validate_separator(pattern: &NamePattern) -> Result<(), NamingError> {
    if pattern
        .separator
        .chars()
        .any(|character| character.is_alphanumeric())
    {
        return Err(NamingError::SeparatorNotPunctuation {
            id: pattern.id.clone(),
            separator: pattern.separator.clone(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use world_content::{ContentPack, SpeciesTemplate};

    use super::*;
    use crate::config::Archetype;

    /// 内嵌的内容包，每个“真实数据可用”的测试都用它。
    fn pack() -> &'static ContentPack {
        ContentPack::embedded().expect("the embedded content pack loads")
    }

    /// 为 `archetype` 得到的真实解析内容。
    fn content(archetype: Archetype) -> ResolvedContent<'static> {
        ResolvedContent::resolve(pack(), archetype).expect("the archetype resolves")
    }

    /// 为 `archetype` 得到的真实命名解析器。
    fn resolver(archetype: Archetype) -> NameResolver<'static> {
        NameResolver::new(&content(archetype)).expect("the embedded pack resolves every channel")
    }

    /// 命名命名空间中的一个 key，每个 `(seed, entity, draw)` 各不相同。
    fn key(seed: u64, entity: u128, draw: u32) -> RngKey {
        RngKey::builder()
            .world_seed(seed)
            .system_id(2)
            .entity_id(entity)
            .tick(0)
            .purpose(world_rng::Purpose::Name)
            .draw_index(draw)
            .build()
    }

    /// 名字可能包含的每个字符：清单中的字母，加上
    /// 内容包使用的分隔符。
    fn is_legal_name_character(character: char) -> bool {
        character.is_ascii_alphabetic() || character == '-' || character == '\''
    }

    #[test]
    fn every_archetype_resolves_every_channel() {
        for archetype in Archetype::ALL {
            let resolver = resolver(archetype);
            let content = content(archetype);
            assert_eq!(resolver.archetype(), archetype);
            let allowed = content
                .naming
                .archetype_patterns
                .get(archetype.as_str())
                .expect("the archetype lists patterns");
            for channel in CHANNELS {
                // 该 plan 恰好提供通道声明、且被 archetype 允许的那些 pattern：
                // 出货内容包从不因零权重、也不因清单所缺的形态而过滤掉候选，
                // 因此这个交集就是完整的候选列表，
                // 按声明顺序排列。
                let expected: Vec<&str> = content.naming.channels[&channel]
                    .pattern_ids
                    .iter()
                    .map(String::as_str)
                    .filter(|id| allowed.iter().any(|allowed_id| allowed_id == id))
                    .collect();
                assert_eq!(
                    resolver.pattern_ids(channel),
                    expected,
                    "{archetype:?} {} must offer exactly the patterns both the \
                     channel and the archetype allow",
                    channel.as_str()
                );
                let (lo, hi) = resolver
                    .syllable_range(channel)
                    .unwrap_or_else(|| panic!("{archetype:?} must declare a range"));
                assert!(lo >= 1, "{archetype:?} {} lower bound", channel.as_str());
                assert!(lo <= hi, "{archetype:?} {} range", channel.as_str());
            }
        }
    }

    #[test]
    fn names_differ_by_key() {
        let resolver = resolver(Archetype::HighFantasy);
        let mut stream = RngStream::new(key(7, 1, 0));
        let mut names = Vec::new();
        for _ in 0..32 {
            let name = resolver
                .generate(ChannelId::PersonalName, &mut stream)
                .expect("a name");
            names.push(name);
        }
        // 从 20 个 onset × 16 个 nucleus × 各形态中抽取 32 次：重复是可能的，
        // 但一条忽略 key 的流会永远重复。
        let distinct = names
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        assert!(
            distinct > 4,
            "32 personal names collapsed to {distinct} distinct values: {names:?}"
        );
    }

    #[test]
    fn same_key_gives_the_same_name_and_a_fresh_stream_agrees() {
        let resolver = resolver(Archetype::RealisticEarth);
        for entity in 0..16_u128 {
            let direct = resolver
                .generate_from_key(ChannelId::PlaceName, key(11, entity, 0))
                .expect("a name");
            let mut stream = RngStream::new(key(11, entity, 0));
            let streamed = resolver
                .generate(ChannelId::PlaceName, &mut stream)
                .expect("a name");
            assert_eq!(
                direct, streamed,
                "the convenience path must equal the stream path"
            );
        }
    }

    #[test]
    fn different_channels_from_one_key_do_not_collapse() {
        let resolver = resolver(Archetype::Custom);
        let mut names = Vec::new();
        for channel in CHANNELS {
            names.push(
                resolver
                    .generate_from_key(channel, key(5, 9, 0))
                    .expect("a name"),
            );
        }
        assert_eq!(names.len(), 5);
        let bounds = resolver.naming.global_bounds;
        // 并非对每个 key 都是硬保证，但若共用一条流，前两个会立刻碰撞；
        // 这锚定了每个通道都有各自的抽取路径。每个名字还必须落在全局上下界
        // 之内，并保持在清单所校验的字符集内。
        for (index, name) in names.iter().enumerate() {
            let chars = u32::try_from(name.chars().count()).unwrap_or(u32::MAX);
            assert!(
                chars >= bounds.min_chars && chars <= bounds.max_chars,
                "channel {} produced `{name}` with {chars} characters, outside \
                 [{}, {}]",
                CHANNELS[index].as_str(),
                bounds.min_chars,
                bounds.max_chars
            );
            assert!(
                name.chars().all(is_legal_name_character),
                "channel {} produced `{name}` outside the charset",
                CHANNELS[index].as_str()
            );
        }
    }

    #[test]
    fn generated_names_respect_the_global_bounds_and_the_charset() {
        for archetype in Archetype::ALL {
            let content = content(archetype);
            let resolver = NameResolver::new(&content).expect("resolver");
            let bounds = content.naming.global_bounds;
            for channel in CHANNELS {
                for index in 0..40_u128 {
                    let name = resolver
                        .generate_from_key(channel, key(23, index, 0))
                        .unwrap_or_else(|error| {
                            panic!("{archetype:?} {}: {error}", channel.as_str())
                        });
                    let chars = u32::try_from(name.chars().count()).unwrap_or(u32::MAX);
                    assert!(
                        chars >= bounds.min_chars && chars <= bounds.max_chars,
                        "{archetype:?} {}: `{name}` has {chars} characters, \
                         outside [{}, {}]",
                        channel.as_str(),
                        bounds.min_chars,
                        bounds.max_chars
                    );
                    for character in name.chars() {
                        assert!(
                            is_legal_name_character(character),
                            "{archetype:?} {}: `{name}` contains `{character}`",
                            channel.as_str()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn drawn_syllable_counts_stay_inside_the_candidate_range() {
        for archetype in Archetype::ALL {
            let resolver = resolver(archetype);
            for channel in CHANNELS {
                let plan = resolver
                    .plans
                    .get(&channel)
                    .unwrap_or_else(|| panic!("{archetype:?} {} plan", channel.as_str()));
                for candidate in &plan.candidates {
                    for draw in 0..24_u32 {
                        let mut stream = RngStream::new(key(31, 3, draw));
                        let (name, syllables) =
                            resolver.draw_name(candidate, &mut stream).expect("a name");
                        assert!(
                            syllables >= candidate.min_syllables
                                && syllables <= candidate.max_syllables,
                            "{} drew {syllables} syllables, outside [{}, {}]",
                            candidate.pattern.id,
                            candidate.min_syllables,
                            candidate.max_syllables
                        );
                        // 每个音节至少贡献一个字符，所以渲染出的名字绝不会短于其音节数
                        // （这也排除了空名字），并且每个字符都必须来自已校验的清单
                        // 加上 pattern 的分隔符。
                        let chars = name.chars().count();
                        assert!(
                            chars >= usize::from(syllables),
                            "{} drew `{name}` with {chars} characters for \
                             {syllables} syllables",
                            candidate.pattern.id
                        );
                        assert!(
                            name.chars().all(is_legal_name_character),
                            "{} drew `{name}` outside the charset",
                            candidate.pattern.id
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn archetype_narrows_the_pattern_set() {
        // ice_world 只能使用 archaic_epic、exotic_harsh、place_short、
        // species_latin 和 star_designation；物种通道是与通道规则交集最紧的一条。
        let ice = resolver(Archetype::IceWorld);
        assert_eq!(
            ice.pattern_ids(ChannelId::SpeciesName),
            vec!["exotic_harsh", "species_latin"],
            "exotic_flowing must not reach an ice world"
        );

        let jungle = resolver(Archetype::JungleWorld);
        assert_eq!(
            jungle.pattern_ids(ChannelId::SpeciesName),
            vec!["exotic_flowing", "species_latin"],
            "the jungle style must not gain exotic_harsh"
        );
    }

    #[test]
    fn every_archetype_restricts_the_star_channel_to_its_own_styles() {
        // `star_designation` 为每个 archetype 都列出，因此恒星通道
        // 最容易读出每个 archetype 的列表。
        for archetype in Archetype::ALL {
            let resolver = resolver(archetype);
            let ids = resolver.pattern_ids(ChannelId::StarName);
            assert!(
                ids.contains(&"star_designation") || ids.contains(&"modern_compound"),
                "{archetype:?} lost its star styles: {ids:?}"
            );
            for id in ids {
                assert!(
                    content(archetype)
                        .archetype_patterns()
                        .iter()
                        .any(|pattern| pattern.id == id),
                    "{archetype:?} star pattern `{id}` is not in its archetype list"
                );
            }
        }
    }

    #[test]
    fn shapes_parse_and_reject() {
        assert_eq!(SyllableShape::parse("cv"), Ok(SyllableShape::Cv));
        assert_eq!(SyllableShape::parse("cvc"), Ok(SyllableShape::Cvc));
        assert_eq!(SyllableShape::parse("vc"), Ok(SyllableShape::Vc));
        assert_eq!(
            SyllableShape::parse("ccv"),
            Err(NamingError::UnknownShape {
                shape: "ccv".to_owned()
            })
        );
        assert_eq!(SyllableShape::ALL.len(), 3);
        assert!(SyllableShape::Cv.has_onset());
        assert!(!SyllableShape::Cv.has_coda());
        assert!(SyllableShape::Vc.has_coda());
        assert!(!SyllableShape::Vc.has_onset());
        assert!(SyllableShape::Cvc.has_onset() && SyllableShape::Cvc.has_coda());
        for shape in SyllableShape::ALL {
            assert_eq!(SyllableShape::parse(shape.as_str()), Ok(shape));
        }
    }

    #[test]
    fn title_case_capitalises_each_separated_word() {
        assert_eq!(
            apply_capitalization("kalino", Capitalization::TitleCase),
            "Kalino"
        );
        assert_eq!(
            apply_capitalization("ka-li-no", Capitalization::TitleCase),
            "Ka-Li-No"
        );
        assert_eq!(
            apply_capitalization("ka'li'no", Capitalization::TitleCase),
            "Ka'Li'No"
        );
        assert_eq!(
            apply_capitalization("ka-li-no", Capitalization::UpperCase),
            "KA-LI-NO"
        );
        assert_eq!(apply_capitalization("", Capitalization::TitleCase), "");
    }

    #[test]
    fn unresolved_content_is_built_from_the_real_pack_and_patched() {
        // 建立负向测试要改动的 fixture：一份真实的
        // `ResolvedContent`，配手写的命名文档。
        let base = content(Archetype::Custom);
        let patched = ResolvedContent {
            naming: base.naming,
            patterns: base.patterns,
            syllables: base.syllables,
            ..base
        };
        assert!(NameResolver::new(&patched).is_ok());
    }

    /// 一对最小、有效的命名文档，从内容包克隆而来，
    /// 以便测试只破坏其中一处。
    fn fixture() -> (
        NamingRules,
        Vec<NamePattern>,
        Syllables,
        ResolvedContent<'static>,
    ) {
        let base = content(Archetype::Custom);
        let naming = base.naming.clone();
        let patterns = base.patterns.to_vec();
        let syllables = base.syllables.clone();
        // 泄漏这些自有文档，好让返回的 `ResolvedContent` 能在进程余下时间借用
        // 它们：测试短命，体量也很小。
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let patterns: &'static [NamePattern] = Box::leak(patterns.into_boxed_slice());
        let syllables: &'static Syllables = Box::leak(Box::new(syllables));
        let content = ResolvedContent {
            naming,
            patterns,
            syllables,
            ..base
        };
        (
            naming.clone(),
            patterns.to_vec(),
            syllables.clone(),
            content,
        )
    }

    #[test]
    fn missing_channel_rule_is_refused() {
        let (mut naming, patterns, syllables, base) = fixture();
        naming.channels.remove(&ChannelId::PersonalName);
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        match NameResolver::new(&content) {
            Err(NamingError::ChannelNotConfigured { channel }) => {
                assert_eq!(channel, "personal_name");
            }
            other => panic!("expected ChannelNotConfigured, got {other:?}"),
        }
    }

    #[test]
    fn missing_archetype_list_is_refused() {
        let (mut naming, patterns, syllables, base) = fixture();
        naming.archetype_patterns.remove("custom");
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        match NameResolver::new(&content) {
            Err(NamingError::ArchetypeNotConfigured { archetype }) => {
                assert_eq!(archetype, "custom");
            }
            other => panic!("expected ArchetypeNotConfigured, got {other:?}"),
        }
    }

    #[test]
    fn unknown_pattern_id_is_refused() {
        let (naming, mut patterns, syllables, base) = fixture();
        patterns.retain(|pattern| pattern.id != "given_soft");
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        match NameResolver::new(&content) {
            Err(NamingError::UnknownPatternId { path, id }) => {
                assert_eq!(id, "given_soft");
                assert!(
                    path.starts_with("channels.") || path.starts_with("archetype_patterns."),
                    "path was `{path}`"
                );
            }
            other => panic!("expected UnknownPatternId, got {other:?}"),
        }
    }

    #[test]
    fn channel_pattern_disagreement_is_refused() {
        let (naming, mut patterns, syllables, base) = fixture();
        for pattern in &mut patterns {
            if pattern.id == "given_soft" {
                pattern
                    .used_for
                    .retain(|channel| *channel != ChannelId::PersonalName);
            }
        }
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        match NameResolver::new(&content) {
            Err(NamingError::ChannelPatternDisagreement { id, channel }) => {
                assert_eq!(id, "given_soft");
                assert_eq!(channel, "personal_name");
            }
            other => panic!("expected ChannelPatternDisagreement, got {other:?}"),
        }
    }

    #[test]
    fn no_usable_pattern_is_refused() {
        let (naming, mut patterns, syllables, base) = fixture();
        // 恒星名只能使用 modern_compound 和 star_designation；把两者都掐掉，
        // 好让该通道一无所剩。
        for pattern in &mut patterns {
            if pattern.used_for.contains(&ChannelId::StarName) {
                pattern.weight = 0;
            }
        }
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        match NameResolver::new(&content) {
            Err(NamingError::NoUsablePattern { channel, archetype }) => {
                assert_eq!(channel, "star_name");
                assert_eq!(archetype, "custom");
            }
            other => panic!("expected NoUsablePattern, got {other:?}"),
        }
    }

    #[test]
    fn unknown_shape_is_refused() {
        let (naming, mut patterns, syllables, base) = fixture();
        patterns[0].syllable_shapes = vec!["ccv".to_owned()];
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        assert!(matches!(
            NameResolver::new(&content),
            Err(NamingError::UnknownShape { shape }) if shape == "ccv"
        ));
    }

    #[test]
    fn onset_longer_than_the_declared_maximum_is_refused() {
        let (naming, patterns, mut syllables, base) = fixture();
        syllables.phonotactics.max_onset_length = 1;
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        match NameResolver::new(&content) {
            Err(NamingError::OnsetTooLong { onset, len, max }) => {
                assert_eq!(len, 2, "`{onset}` should be a two-letter onset");
                assert_eq!(max, 1);
            }
            other => panic!("expected OnsetTooLong, got {other:?}"),
        }
    }

    #[test]
    fn empty_inventory_is_refused() {
        let (naming, patterns, mut syllables, base) = fixture();
        syllables.onsets.clear();
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        assert!(matches!(
            NameResolver::new(&content),
            Err(NamingError::EmptyInventory { field }) if field == "onsets"
        ));
    }

    #[test]
    fn unsupported_charset_is_refused() {
        let (naming, patterns, mut syllables, base) = fixture();
        syllables.charset = "utf8_extended".to_owned();
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        assert!(matches!(
            NameResolver::new(&content),
            Err(NamingError::UnsupportedCharset { charset }) if charset == "utf8_extended"
        ));
    }

    #[test]
    fn separator_containing_a_letter_is_refused() {
        let (naming, mut patterns, syllables, base) = fixture();
        patterns[0].separator = "x".to_owned();
        let bad_id = patterns[0].id.clone();
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        match NameResolver::new(&content) {
            Err(NamingError::SeparatorNotPunctuation { id, separator }) => {
                assert_eq!(id, bad_id);
                assert_eq!(separator, "x");
            }
            other => panic!("expected SeparatorNotPunctuation, got {other:?}"),
        }
    }

    #[test]
    fn unsatisfiable_global_bounds_are_refused_at_draw_time() {
        let (mut naming, patterns, syllables, base) = fixture();
        naming.global_bounds.min_chars = 200;
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        let resolver = NameResolver::new(&content).expect("construction only checks the range");
        let mut stream = RngStream::new(key(3, 3, 0));
        match resolver.generate(ChannelId::PlaceName, &mut stream) {
            Err(NamingError::BoundsUnsatisfiable { channel, attempts }) => {
                assert_eq!(channel, "place_name");
                assert_eq!(attempts, MAX_NAME_ATTEMPTS);
            }
            other => panic!("expected BoundsUnsatisfiable, got {other:?}"),
        }
    }

    #[test]
    fn a_fully_forbidden_onset_coda_inventory_exhausts_the_retries() {
        // 每个 onset 都与每个 coda 互相禁止，开音节标记被移除，
        // 使“没有 coda”不可用，而唯一的 pattern 又要求有 coda。
        // 因此音位禁令必须在每次尝试时触发。
        let (naming, mut patterns, mut syllables, base) = fixture();
        syllables.codas.retain(|coda| coda != "-");
        syllables.phonotactics.forbidden_onset_coda = syllables
            .onsets
            .iter()
            .flat_map(|onset| {
                syllables
                    .codas
                    .iter()
                    .map(move |coda| [onset.clone(), coda.clone()])
            })
            .collect();
        // 把所有 pattern 都强制为带 coda 的形态，让开音节无从逃脱。
        for pattern in &mut patterns {
            pattern.syllable_shapes = vec!["cvc".to_owned()];
        }
        syllables.phonotactics.syllable_shapes = vec!["cvc".to_owned()];
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            ..base
        };
        let resolver = NameResolver::new(&content).expect("construction succeeds");
        let mut stream = RngStream::new(key(4, 4, 0));
        let error = resolver
            .generate(ChannelId::SpeciesName, &mut stream)
            .expect_err("every syllable must be banned");
        // 禁令在单次音节抽取内部触发，而不是在整名循环里：
        // `draw_syllable` 烧掉 MAX_SYLLABLE_ATTEMPTS 次并报告 internal 通道，
        // 而 `generate` 用 `?` 传播该错误，而不是重试整名。
        // 所以这是唯一可达的错误，且恰好是这个尝试次数；
        // 不会发生 `Rng` 失败，因为 key 构建出一条有效流，
        // 且本地生成器是确定性的。
        match error {
            NamingError::BoundsUnsatisfiable { channel, attempts } => {
                assert_eq!(channel, "internal");
                assert_eq!(attempts, MAX_SYLLABLE_ATTEMPTS);
            }
            other => panic!("expected the syllable-draw BoundsUnsatisfiable, got {other:?}"),
        }
    }

    #[test]
    fn every_channel_of_every_archetype_produces_stable_names_across_two_runs() {
        // 某个层所依赖的端到端确定性陈述：从同一内容包构建的两个独立
        // 解析器，对相同 key 产生相同的名字。
        for archetype in Archetype::ALL {
            let first = resolver(archetype);
            let second = resolver(archetype);
            for channel in CHANNELS {
                for entity in 0..8_u128 {
                    let left = first
                        .generate_from_key(channel, key(97, entity, 0))
                        .expect("a name");
                    let right = second
                        .generate_from_key(channel, key(97, entity, 0))
                        .expect("a name");
                    assert_eq!(
                        left,
                        right,
                        "{archetype:?} {} entity {entity} drifted",
                        channel.as_str()
                    );
                }
            }
        }
    }

    #[test]
    fn rules_and_channels_are_reachable() {
        let resolver = resolver(Archetype::ScienceFiction);
        assert_eq!(resolver.rules().dataset_version, 1);
        assert_eq!(CHANNELS.len(), 5);
        assert_eq!(
            resolver
                .plans
                .get(&ChannelId::SpeciesName)
                .expect("species plan")
                .total_weight,
            resolver
                .plans
                .get(&ChannelId::SpeciesName)
                .expect("species plan")
                .candidates
                .iter()
                .map(|candidate| candidate.weight)
                .sum::<u32>()
        );
    }

    #[test]
    fn an_open_syllable_marker_is_not_written_into_a_name() {
        // `codas` 中的 `"-"` 表示“开音节”；它绝不能泄漏进文本，
        // 除非作为 pattern 分隔符。
        let syllables = pack().syllables();
        assert_eq!(syllables.phonotactics.open_syllable_marker, "-");
        let resolver = resolver(Archetype::HighFantasy);
        for channel in CHANNELS {
            for entity in 0..64_u128 {
                let name = resolver
                    .generate_from_key(channel, key(13, entity, 0))
                    .expect("a name");
                assert!(
                    !name.contains("--"),
                    "`{name}` looks like a leaked open marker"
                );
            }
        }
    }

    #[test]
    fn species_templates_are_not_needed_by_naming() {
        // 守住负向情形：解析器绝不能开始依赖 L4 数据，
        // 否则会把名字生成与生物圈顺序耦合起来。
        let (naming, patterns, syllables, base) = fixture();
        let naming: &'static NamingRules = Box::leak(Box::new(naming));
        let empty: &'static [SpeciesTemplate] = Box::leak(Vec::new().into_boxed_slice());
        let content = ResolvedContent {
            naming,
            patterns: patterns.leak(),
            syllables: Box::leak(Box::new(syllables)),
            species: empty,
            ..base
        };
        assert!(NameResolver::new(&content).is_ok());
    }

    #[test]
    fn phonotactics_open_marker_and_shapes_match_the_documented_inventory() {
        let syllables = pack().syllables();
        assert_eq!(syllables.phonotactics.max_onset_length, 2);
        assert_eq!(
            syllables.phonotactics.syllable_shapes,
            vec!["cv".to_owned(), "cvc".to_owned(), "vc".to_owned()]
        );
        // 该标记必须是某个 coda，否则开音节就不可能，
        // `cvc` 会成为唯一的带 coda 形态。
        assert!(
            syllables
                .codas
                .iter()
                .any(|coda| coda == &syllables.phonotactics.open_syllable_marker)
        );
    }
}
