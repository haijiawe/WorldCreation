//! 对 `assets/content` 下内容数据包的类型化访问。
//!
//! # 本 crate 为何存在
//!
//! `docs/02-directory-rules.md` §8 把 `assets/content/manifest.json` 定为内容包的唯一入口，
//! 并禁止通过扫描目录来加载它。生成器、UI 以及（将来的）训练工具都需要对同一份数据的一致
//! 类型化视图，于是这份视图住在一个 crate 里，而不是在每个调用点各自重新声明 —— 然后逐渐
//! 漂移。
//!
//! # 这里有什么
//!
//! - [`ContentPack`]：一份已加载、已校验的内容包，或内嵌在二进制中
//!   （[`ContentPack::embedded`]），或从目录读取（[`ContentPack::load_from_dir`]）。
//! - [`model`]：一份 JSON 文档对应一个结构体，并带 `deny_unknown_fields`，因此内容里的
//!   拼写错误是加载错误，而不是被悄悄忽略的键。
//!
//! # 这里没有什么
//!
//! 没有阈值、没有算术、没有自己的默认值：生成一个世界所用的每个数字都在 `assets/content`
//! 中撰写，本 crate 只负责搬运。一条需要包中并不存在的值的规则，应当先落进包里。
//!
//! # 确定性
//!
//! 内容包一经加载即不可变，生成器遍历的每个集合要么是文件顺序的 `Vec`，要么是 `BTreeMap`，
//! 从不是 `HashMap`，因此遍历顺序无法渗进生成出来的世界。内容包的身份是
//! [`ContentPack::dataset_version`] 加上 [`ContentPack::content_hash`]；世界会记录自己生成
//! 时所依据的版本（见 `world-gen` 的 `WorldOutput`）。

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod error;
pub mod model;
mod pack;

pub use error::ContentError;
pub use model::{
    ArchetypeTemplate, BiochemistryCode, BiosphereRules, BodyPlanCode, BreedTemplate,
    BreedsCatalog, Capitalization, ChannelId, ChannelRule, ClimateBias, ClimateCode, CountMode,
    CropTemplate, CropsCatalog, DeterminismTemplate, DietCode, ExtractionYieldsSection,
    GlobalBounds, GoodAmount, GoodTemplate, GoodsCatalog, HabitatCode, Hydrosphere, Manifest,
    ManifestFallback, ManifestFile, ManifestFormat, MaterialRules, NamePattern, NamePatterns,
    NamingRules, NumericRange, Phonotactics, PresetTemplate, PreyCode, ProducerGroundedRule,
    RecipeCatalog, RecipeTemplate, RulesSection, RulesetCatalog, RulesetTemplate, SapienceRules,
    SizeRange, SpeciesCatalog, SpeciesCountRange, SpeciesTemplate, Syllables, Tone, TrophicCode,
    WorkTemplate, WorksCatalog, WorldTemplates, ZoomTemplate,
};
pub use pack::{
    ContentOrigin, ContentPack, REQUIRED_DOCUMENTS, RULESET_ID_MAX_BYTES, RULESETS_DOCUMENT,
    manifest_entry,
};
