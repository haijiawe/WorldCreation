//! 本 crate 调用方能观察到的两种错误类型。
//!
//! [`ConfigError`] 在 [`crate::WorldRecipe`] 格式错误时由 [`crate::config`] 产生：
//! 它就是“调用方描述了一个不可能存在的世界”的错误，并且总是在
//! 任何层运行*之前*抛出。
//!
//! [`GenError`] 由流水线产生。它包装 [`ConfigError`]，加上失败的
//! 层，并携带版本门拒绝。每个变体都是输入的确定性函数：
//! 没有任何一个能依赖机器、
//! 时钟、线程调度或文件系统状态。

use thiserror::Error;
use world_math::QuantiseError;
use world_rng::RngError;

use crate::types::Layer;
use crate::version::GeneratorVersion;

/// 为什么一个 [`crate::WorldRecipe`] 无法被变成世界。
///
/// 范围以该字段书写所用的单位陈述，所以 UI 能显示与它
/// 校验时相同的数字。`value`/`min`/`max` 是 `f64`，因为
/// 定点配方量是按十进制书写与展示的。
#[derive(Debug, Clone, PartialEq, Error)]
pub enum ConfigError {
    /// 请求了零种子。
    ///
    /// `0` 保留：它是 Java 风格 `long` 种子的“未设置”值，
    /// 否则每个派生种子都会与默认世界无法区分。
    #[error("world seed 0 is reserved and never describes a world (use a non-zero u64)")]
    ZeroSeed,

    /// 某个数值字段超出其声明范围。
    #[error("`{field}` is out of range: {value} is not in [{min}, {max}]")]
    OutOfRange {
        /// 出错配方字段的名字，按规范中的写法。
        field: &'static str,
        /// 被拒绝的值。
        value: f64,
        /// 闭下界。
        min: f64,
        /// 闭上界。
        max: f64,
    },

    /// 某个数值字段不是有限值，或无法量化到 Q20。
    #[error("`{field}` must be a finite decimal that fits Q20 fixed-point")]
    NotQuantisable {
        /// 出错配方字段的名字。
        field: &'static str,
    },

    /// 某文本字段为空，而规范要求有内容。
    #[error("`{field}` must not be empty")]
    EmptyField {
        /// 出错配方字段的名字。
        field: &'static str,
    },

    /// 某文本字段超过其最大字节长度。
    #[error("`{field}` is {len} bytes, above the limit of {max}")]
    TooLong {
        /// 出错配方字段的名字。
        field: &'static str,
        /// 实际的 UTF-8 字节长度。
        len: usize,
        /// 允许的最大 UTF-8 字节长度。
        max: usize,
    },

    /// 某文本字段含 ASCII 控制字符。
    ///
    /// 名字会进入日志、文件名与 UI；控制字符会让一份
    /// 配方把终端转义序列走私进一个本来普通的名字。
    #[error("`{field}` contains a control character")]
    ControlCharacter {
        /// 出错配方字段的名字。
        field: &'static str,
    },

    /// `species_cap` 被设得低于 `sapient_species_count`，这使
    /// 请求的智慧物种之外完全没有为非智慧物种留空间。
    #[error(
        "`species_cap` ({species_cap}) is smaller than `sapient_species_count` ({sapient_species_count})"
    )]
    SpeciesCapTooSmall {
        /// 配置的上限。
        species_cap: u16,
        /// 配置的智慧物种数量。
        sapient_species_count: u16,
    },
}

/// 世界生成为何失败。
///
/// 流水线是全有或全无：任何 `Err` 都意味着调用方拿不到
/// 任何世界，永不得到半填充的世界。
#[derive(Debug, Clone, PartialEq, Error)]
pub enum GenError {
    /// 配方在任何层运行之前就被拒绝。
    #[error("invalid world config: {source}")]
    InvalidConfig {
        /// 失败的配方检查。
        #[source]
        source: ConfigError,
    },

    /// 调用方期望一个本构建未实现的生成器版本。
    ///
    /// 重算会悄悄从同一种子产出*不同的*世界，
    /// 所以请求被拒绝。
    /// (`VirtualWorldEngine.ts:241-248`).
    #[error("generator version mismatch: found {found}, expected {expected}")]
    GeneratorVersionMismatch {
        /// 调用方请求的版本（例如从存储的快照中读取）。
        found: GeneratorVersion,
        /// 本构建实现的版本（[`crate::CURRENT_GENERATOR_VERSION`]）。
        expected: GeneratorVersion,
    },

    /// 该层存在于流水线中，但其生成器尚未编写。
    ///
    /// 这是占位契约：L2..L6 在它们的归属者
    /// 实现之前都返回它，而流水线把它转成硬失败。
    #[error("layer {layer} is not implemented yet")]
    NotImplemented {
        /// 没有实现的层。
        layer: Layer,
    },

    /// 某层失败；内部错误说明原因。
    ///
    /// 层记录在这里，好让调用方能报告生成*在何处*
    /// 停止，而无需解析消息。
    #[error("layer {layer} failed: {source}")]
    LayerFailed {
        /// 失败的层。
        layer: Layer,
        /// 底层原因。
        #[source]
        source: Box<GenError>,
    },

    /// 某层破坏了它自己的某条输出不变量。
    ///
    /// 这是生成器的 bug，不是配方的，所以它是单独的
    /// 变体，而不是 [`Self::InvalidConfig`]。
    #[error("layer {layer} broke invariant `{rule}`")]
    Invariant {
        /// 产出无效输出的层。
        layer: Layer,
        /// 被违反规则的稳定标识符。
        rule: &'static str,
    },

    /// 一次随机抽取失败（空上界、空范围、已耗尽的流）。
    ///
    /// 这里的每一种都是生成器 bug：键与边界是本 crate 的常量，
    /// 所以失败只可能意味着代码请求了不该请求的东西。
    /// impossible.
    #[error("random draw failed: {source}")]
    Rng {
        /// 底层 RNG 的拒绝。
        #[source]
        source: RngError,
    },

    /// 内容数据包无法使用，或并不描述这个世界。
    ///
    /// 该包被编译进二进制（`world-content`），所以这是
    /// 创作 bug 或损坏的构建，永不是配方问题：正因此它与
    /// [`Self::InvalidConfig`] 分开。
    #[error("content: {path}: {reason}")]
    Content {
        /// 包内有问题的文档。
        path: String,
        /// 它有什么问题。
        reason: String,
    },

    /// 某个计算值无法量化到 Q20（`NaN`、`±∞`，或超出
    /// 定点范围）。
    ///
    /// 到达这里意味着某个生成器公式产出了非有限或荒谬的
    /// 中间值；它永不是配方问题。
    #[error("quantisation failed: {source}")]
    Quantise {
        /// 底层量化拒绝。
        #[source]
        source: QuantiseError,
    },
}

impl GenError {
    /// 若失败尚未归属，把它归属到 `layer`。
    ///
    /// 嵌套归属是空操作，所以在流水线每一层包装
    /// 都不会造出 `L2 failed: L2 failed: ...` 的链。
    #[must_use]
    pub fn in_layer(self, layer: Layer) -> Self {
        match self {
            Self::LayerFailed { .. } | Self::NotImplemented { .. } => self,
            other => Self::LayerFailed {
                layer,
                source: Box::new(other),
            },
        }
    }

    /// 这条错误被归属到的层，若有。
    #[must_use]
    pub fn layer(&self) -> Option<Layer> {
        match self {
            Self::NotImplemented { layer } | Self::LayerFailed { layer, .. } => Some(*layer),
            Self::Invariant { layer, .. } => Some(*layer),
            _ => None,
        }
    }
}

impl GenError {
    /// 一次内容包失败，归属到有问题的文档。
    ///
    /// 用构造器而不是 `From<world_content::ContentError>`，好让包
    /// 路径总被记录：`ContentError` 对加载失败携带自己的路径，但
    /// 解析失败（包缺少某个原型）没有。
    #[must_use]
    pub fn content(path: impl Into<String>, reason: impl Into<String>) -> Self {
        Self::Content {
            path: path.into(),
            reason: reason.into(),
        }
    }
}

impl From<world_content::ContentError> for GenError {
    fn from(source: world_content::ContentError) -> Self {
        Self::Content {
            path: source.path().to_owned(),
            reason: source.to_string(),
        }
    }
}

impl From<ConfigError> for GenError {
    fn from(source: ConfigError) -> Self {
        Self::InvalidConfig { source }
    }
}

impl From<RngError> for GenError {
    fn from(source: RngError) -> Self {
        Self::Rng { source }
    }
}

impl From<QuantiseError> for GenError {
    fn from(source: QuantiseError) -> Self {
        Self::Quantise { source }
    }
}
