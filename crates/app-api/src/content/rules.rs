//! 规则集编译：把若干层 `rules` 段编译成一份 `WorldRules`，并记住每个字段来自哪一层（R50）。
//!
//! # 为什么不放在 `world-content`
//!
//! `world-content` 只依赖 `world-domain`；`WorldRules` 住在 `world-sim`。让内容层依赖内核
//! 会把「内核 → 内容」这条方向反过来，`docs/dependency-rules.json` 也不允许。所以编译放在
//! 唯一同时看得到两边的地方：`app-api`。
//!
//! # 搬运只有一份实现
//!
//! 真正的逐字段搬运仍是 `materialise::world_rules_from_sections`（JOB-0114/JOB-0121 写的）。
//! 本模块**不重写第二份 `if let Some`**，只在搬运前后记录「哪个字段被哪一层写过」。
//! 于是「编译结果 == 原来的搬运结果」不是靠自觉，而是结构上只有一条路径——这条仍由
//! `compiled_rules_match_the_plain_overlay` 钉住。
//!
//! # 覆盖集不是全集
//!
//! [`COVERED_FIELDS`] 只列 15 个「主要旋钮」。它是**编译诊断**用的覆盖集，不是
//! `RulesSection` 的字段全集：作者要问的是「税率到底来自包还是预设」，不是「第 37 个
//! `Option` 是哪来的」。全集的摘要仍进 [`CompiledRules::digest`]，因为 digest 是对整层
//! `Debug` 输出取的哈希。

use std::collections::BTreeMap;

use world_content::RulesSection;
use world_sim::rules::WorldRules;

use crate::materialise::world_rules_from_sections;

/// 编译诊断跟踪的 15 个主要旋钮（字段名与 `RulesSection` 一致）。
pub const COVERED_FIELDS: [&str; 15] = [
    "ticks_per_day",
    "days_per_year",
    "hunger_per_tick_bp",
    "eat_threshold_bp",
    "satiation_bp",
    "max_eat_grams",
    "default_tax_bp",
    "repair_threshold_bp",
    "repair_share_bp",
    "breeding_residents",
    "fertile_from_years",
    "fertile_to_years",
    "wage_base_weight",
    "skill_gain_per_day_bp",
    "migration_pressure_bp",
];

/// 一层 `rules` 段的来源。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum RuleOrigin {
    /// 内核 `WorldRules::default()`——没有任何层写过这个字段。
    Builtin,
    /// 包自己的 `rules/material.json`。
    PackRules,
    /// 命名预设 `templates/rulesets.json` 里的一套。
    Ruleset(String),
}

impl RuleOrigin {
    /// 稳定的短名，进 wire 与诊断输出。
    pub fn name(&self) -> &str {
        match self {
            Self::Builtin => "builtin",
            Self::PackRules => "pack",
            Self::Ruleset(id) => id.as_str(),
        }
    }
}

/// 一层待编译的规则覆盖。
#[derive(Debug, Clone)]
pub struct RuleLayer<'a> {
    /// 这层是谁。
    pub origin: RuleOrigin,
    /// 这层的 `rules` 段。
    pub section: &'a RulesSection,
}

/// 一个字段的最终来源。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldOrigin {
    /// `RulesSection` 的字段名。
    pub field: &'static str,
    /// 最后一层写过它的来源；没人写过就是 [`RuleOrigin::Builtin`]。
    pub origin: RuleOrigin,
}

/// 一次编译的结果。
#[derive(Debug, Clone)]
pub struct CompiledRules {
    /// 编译出来的世界规则。
    pub rules: WorldRules,
    /// 覆盖集里每个字段的来源，按字段名升序；没人写过的字段也在里面（来源 `builtin`）。
    pub origins: Vec<FieldOrigin>,
    /// 编译结果的身份：`blake3` 的十六进制前 32 字符。
    pub digest: String,
}

impl CompiledRules {
    /// 被包或预设真正写过的字段（来源不是 `builtin`），按字段名升序。
    pub fn overridden(&self) -> Vec<&FieldOrigin> {
        self.origins
            .iter()
            .filter(|origin| origin.origin != RuleOrigin::Builtin)
            .collect()
    }

    /// 某个字段的来源；不在覆盖集里返回 `None`。
    pub fn origin_of(&self, field: &str) -> Option<&RuleOrigin> {
        self.origins
            .iter()
            .find(|origin| origin.field == field)
            .map(|origin| &origin.origin)
    }
}

/// 编译失败的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleCompileError {
    /// 两层对同一字段写了不同的值。现状是后一层静默赢，严格模式下不静默。
    Conflicting {
        /// 字段名。
        field: &'static str,
        /// 先写的那层。
        first: RuleOrigin,
        /// 先写的值（十进制文本）。
        first_value: String,
        /// 后写的那层。
        second: RuleOrigin,
        /// 后写的值（十进制文本）。
        second_value: String,
    },
    /// 一层都没有：编译空输入没有意义。
    Empty,
}

impl RuleCompileError {
    /// 封闭的原因编号，进 wire 用。
    pub fn code(&self) -> u8 {
        match self {
            Self::Conflicting { .. } => 0,
            Self::Empty => 1,
        }
    }

    /// 稳定的短名。
    pub fn name(&self) -> &'static str {
        match self {
            Self::Conflicting { .. } => "conflicting",
            Self::Empty => "empty",
        }
    }
}

/// 读一个覆盖集字段的十进制文本；`None` 表示这层没写。
///
/// 只认覆盖集里的 15 个字段——不在表里的字段返回 `None`，因为覆盖集的定义就是这份表。
fn field_text(section: &RulesSection, field: &str) -> Option<String> {
    let value: Option<i64> = match field {
        "ticks_per_day" => section.ticks_per_day.map(i64::from),
        "days_per_year" => section.days_per_year.map(i64::from),
        "hunger_per_tick_bp" => section.hunger_per_tick_bp.map(i64::from),
        "eat_threshold_bp" => section.eat_threshold_bp.map(i64::from),
        "satiation_bp" => section.satiation_bp.map(i64::from),
        "max_eat_grams" => section.max_eat_grams,
        "default_tax_bp" => section.default_tax_bp.map(i64::from),
        "repair_threshold_bp" => section.repair_threshold_bp.map(i64::from),
        "repair_share_bp" => section.repair_share_bp.map(i64::from),
        "breeding_residents" => section.breeding_residents.map(i64::from),
        "fertile_from_years" => section.fertile_from_years.map(i64::from),
        "fertile_to_years" => section.fertile_to_years.map(i64::from),
        "wage_base_weight" => section.wage_base_weight,
        "skill_gain_per_day_bp" => section.skill_gain_per_day_bp.map(i64::from),
        "migration_pressure_bp" => section.migration_pressure_bp.map(i64::from),
        _ => None,
    };
    value.map(|value| value.to_string())
}

/// 把若干层编译成一份 `WorldRules`（不检测冲突）。
///
/// 顺序即语义：后一层覆盖前一层写过的字段，与 `world_rules_from_sections` 完全一致。
pub fn compile_rules(layers: &[RuleLayer<'_>]) -> CompiledRules {
    let sections: Vec<&RulesSection> = layers.iter().map(|layer| layer.section).collect();
    let rules = world_rules_from_sections(&sections);

    let mut origins: BTreeMap<&'static str, RuleOrigin> = COVERED_FIELDS
        .iter()
        .map(|field| (*field, RuleOrigin::Builtin))
        .collect();
    for layer in layers {
        for field in COVERED_FIELDS {
            if field_text(layer.section, field).is_some() {
                origins.insert(field, layer.origin.clone());
            }
        }
    }

    let digest = rules_digest(layers);
    CompiledRules {
        rules,
        origins: origins
            .into_iter()
            .map(|(field, origin)| FieldOrigin { field, origin })
            .collect(),
        digest,
    }
}

/// 严格编译：两层对同一字段写了**不同的值**就报冲突。
///
/// 相同的值重复写不算冲突——内容包把默认值抄一遍是无害的，而且很多包就是这么生成的。
pub fn compile_rules_strict(layers: &[RuleLayer<'_>]) -> Result<CompiledRules, RuleCompileError> {
    if layers.is_empty() {
        return Err(RuleCompileError::Empty);
    }

    let mut seen: BTreeMap<&'static str, (RuleOrigin, String)> = BTreeMap::new();
    for layer in layers {
        for field in COVERED_FIELDS {
            let Some(value) = field_text(layer.section, field) else {
                continue;
            };
            match seen.get(field) {
                Some((origin, existing)) if existing != &value => {
                    return Err(RuleCompileError::Conflicting {
                        field,
                        first: origin.clone(),
                        first_value: existing.clone(),
                        second: layer.origin.clone(),
                        second_value: value,
                    });
                }
                Some(_) => {}
                None => {
                    seen.insert(field, (layer.origin.clone(), value));
                }
            }
        }
    }

    Ok(compile_rules(layers))
}

/// 编译结果的身份。
///
/// 对每一层的 `origin` 与整份 `RulesSection` 的 `Debug` 文本取 `blake3`。用 `Debug` 而不是
/// 序列化，是因为 `RulesSection` 已经 derive 了 `Debug`、字段顺序固定、值全是数字与字符串；
/// 而给 `WorldRules` 补 serde 会多一条「快照格式」的边，本批不该碰。
///
/// 这是**同一份编译结果在同一次构建里的身份**，不是跨版本承诺：改字段顺序会换 digest，
/// 这是对的——那份编译结果确实变了。
fn rules_digest(layers: &[RuleLayer<'_>]) -> String {
    let mut text = String::new();
    for layer in layers {
        text.push_str(layer.origin.name());
        text.push('|');
        text.push_str(&format!("{:?}", layer.section));
        text.push('\n');
    }
    let hash = blake3::hash(text.as_bytes());
    hash.to_hex()[..32].to_owned()
}

/// 编译一个内容包目录的规则层（R50）。
///
/// 层的顺序与 `materialise` 装配世界时一致：先是包自己的 `rules/material.json`，再按
/// `templates/rulesets.json` 里的顺序逐套叠上去。最后一层赢，与建世界时相同。
pub struct PackCompilation {
    /// 包里全部预设的 id，按文档顺序。
    pub ruleset_ids: Vec<String>,
    /// 编译结果。
    pub compiled: CompiledRules,
}

/// 编译一个内容包目录时的失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompilePackError {
    /// 包读不出来（缺文档、结构不合法、manifest 对不上）。
    Unreadable(String),
    /// 严格模式下两层写了不同的值。
    Conflict(RuleCompileError),
}

impl CompilePackError {
    /// 封闭的原因编号，进 wire 用。
    pub fn code(&self) -> u8 {
        match self {
            Self::Unreadable(_) => 0,
            Self::Conflict(error) => 1 + error.code(),
        }
    }

    /// 稳定的短名。
    pub fn name(&self) -> &'static str {
        match self {
            Self::Unreadable(_) => "pack-unreadable",
            Self::Conflict(error) => error.name(),
        }
    }
}

/// 读包、拼层、编译。`strict` 为真时两层不同值即失败。
fn compile_pack_with(
    directory: &std::path::Path,
    strict: bool,
) -> Result<PackCompilation, CompilePackError> {
    let pack = world_content::ContentPack::load_from_dir(directory)
        .map_err(|error| CompilePackError::Unreadable(error.to_string()))?;

    let material = pack.material_rules().rules.clone();
    let mut layers: Vec<RuleLayer<'_>> = vec![RuleLayer {
        origin: RuleOrigin::PackRules,
        section: &material,
    }];
    let mut ruleset_ids: Vec<String> = Vec::new();
    for ruleset in pack.rulesets() {
        ruleset_ids.push(ruleset.id.clone());
        layers.push(RuleLayer {
            origin: RuleOrigin::Ruleset(ruleset.id.clone()),
            section: &ruleset.rules,
        });
    }

    let compiled = if strict {
        compile_rules_strict(&layers).map_err(CompilePackError::Conflict)?
    } else {
        compile_rules(&layers)
    };
    Ok(PackCompilation {
        ruleset_ids,
        compiled,
    })
}

/// 宽松编译：冲突时后一层赢，只记录来源。
pub fn compile_pack(directory: &std::path::Path) -> Result<PackCompilation, CompilePackError> {
    compile_pack_with(directory, false)
}

/// 严格编译：两层对同一字段写了不同的值就失败。
pub fn compile_pack_strict(
    directory: &std::path::Path,
) -> Result<PackCompilation, CompilePackError> {
    compile_pack_with(directory, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack_section() -> RulesSection {
        RulesSection {
            ticks_per_day: Some(24),
            days_per_year: Some(365),
            default_tax_bp: Some(850),
            ..RulesSection::default()
        }
    }

    fn ruleset_section() -> RulesSection {
        RulesSection {
            default_tax_bp: Some(500),
            wage_base_weight: Some(3),
            ..RulesSection::default()
        }
    }

    /// 编译结果与原来的搬运结果逐位相同——这是本批最重要的一条。
    #[test]
    fn compiled_rules_match_the_plain_overlay() {
        let pack = pack_section();
        let ruleset = ruleset_section();
        let layers = [
            RuleLayer {
                origin: RuleOrigin::PackRules,
                section: &pack,
            },
            RuleLayer {
                origin: RuleOrigin::Ruleset("standard".to_owned()),
                section: &ruleset,
            },
        ];
        let compiled = compile_rules(&layers);
        let plain = world_rules_from_sections(&[&pack, &ruleset]);
        assert_eq!(compiled.rules, plain);
        assert_eq!(compiled.rules.default_tax_bp.get(), 500);
        assert_eq!(compiled.rules.wage_base_weight, 3);
        assert_eq!(compiled.rules.ticks_per_day, 24);
    }

    /// 后一层覆盖前一层：来源要跟着换。
    #[test]
    fn the_last_layer_owns_each_field() {
        let pack = pack_section();
        let ruleset = ruleset_section();
        let compiled = compile_rules(&[
            RuleLayer {
                origin: RuleOrigin::PackRules,
                section: &pack,
            },
            RuleLayer {
                origin: RuleOrigin::Ruleset("standard".to_owned()),
                section: &ruleset,
            },
        ]);
        assert_eq!(
            compiled.origin_of("default_tax_bp"),
            Some(&RuleOrigin::Ruleset("standard".to_owned()))
        );
        assert_eq!(
            compiled.origin_of("ticks_per_day"),
            Some(&RuleOrigin::PackRules)
        );
        assert_eq!(
            compiled.origin_of("satiation_bp"),
            Some(&RuleOrigin::Builtin)
        );
    }

    /// 覆盖集里 15 个字段都在，没人写过时全是 `builtin`。
    #[test]
    fn every_covered_field_is_listed_even_when_nobody_wrote_it() {
        let empty = RulesSection::default();
        let compiled = compile_rules(&[RuleLayer {
            origin: RuleOrigin::PackRules,
            section: &empty,
        }]);
        assert_eq!(compiled.origins.len(), COVERED_FIELDS.len());
        assert!(compiled.overridden().is_empty());
        assert_eq!(compiled.rules, WorldRules::default());
    }

    /// 覆盖集里每个字段写一次都能被认出来（防「表里漏了一个」）。
    #[test]
    fn every_covered_field_can_be_observed() {
        let section = RulesSection {
            ticks_per_day: Some(24),
            days_per_year: Some(365),
            hunger_per_tick_bp: Some(10),
            eat_threshold_bp: Some(2000),
            satiation_bp: Some(8000),
            max_eat_grams: Some(500),
            default_tax_bp: Some(850),
            repair_threshold_bp: Some(4000),
            repair_share_bp: Some(2500),
            breeding_residents: Some(2),
            fertile_from_years: Some(15),
            fertile_to_years: Some(49),
            wage_base_weight: Some(3),
            skill_gain_per_day_bp: Some(100),
            migration_pressure_bp: Some(6000),
            ..RulesSection::default()
        };
        let compiled = compile_rules(&[RuleLayer {
            origin: RuleOrigin::PackRules,
            section: &section,
        }]);
        assert_eq!(compiled.overridden().len(), COVERED_FIELDS.len());
        for field in COVERED_FIELDS {
            assert!(
                compiled
                    .origin_of(field)
                    .is_some_and(|origin| origin != &RuleOrigin::Builtin),
                "{field} 没有被认出来"
            );
        }
    }

    /// 两层不同值：严格模式报冲突，宽松模式后者赢。
    #[test]
    fn strict_compilation_reports_a_conflict_that_plain_compilation_resolves() {
        let pack = pack_section();
        let ruleset = RulesSection {
            default_tax_bp: Some(500),
            ..RulesSection::default()
        };
        let layers = [
            RuleLayer {
                origin: RuleOrigin::PackRules,
                section: &pack,
            },
            RuleLayer {
                origin: RuleOrigin::Ruleset("standard".to_owned()),
                section: &ruleset,
            },
        ];
        let error = compile_rules_strict(&layers).expect_err("两层税率不同，必须冲突");
        assert_eq!(error.code(), 0);
        assert_eq!(error.name(), "conflicting");
        match &error {
            RuleCompileError::Conflicting {
                field,
                first_value,
                second_value,
                ..
            } => {
                assert_eq!(*field, "default_tax_bp");
                assert_eq!(first_value, "850");
                assert_eq!(second_value, "500");
            }
            other => panic!("期望冲突，得到 {other:?}"),
        }
        // 宽松模式仍然给出结果，后者赢。
        assert_eq!(compile_rules(&layers).rules.default_tax_bp.get(), 500);
    }

    /// 两层写同一个值不算冲突。
    #[test]
    fn strict_compilation_accepts_the_same_value_twice() {
        let pack = RulesSection {
            default_tax_bp: Some(500),
            ..RulesSection::default()
        };
        let ruleset = RulesSection {
            default_tax_bp: Some(500),
            ..RulesSection::default()
        };
        let compiled = compile_rules_strict(&[
            RuleLayer {
                origin: RuleOrigin::PackRules,
                section: &pack,
            },
            RuleLayer {
                origin: RuleOrigin::Ruleset("standard".to_owned()),
                section: &ruleset,
            },
        ])
        .expect("同一个值写两遍不是冲突");
        assert_eq!(compiled.rules.default_tax_bp.get(), 500);
    }

    /// 空输入在严格模式下是错误，在宽松模式下等于默认规则。
    #[test]
    fn an_empty_layer_list_is_an_error_only_in_strict_mode() {
        let error = compile_rules_strict(&[]).expect_err("没有层就没有可编译的东西");
        assert_eq!(error.code(), 1);
        assert_eq!(error.name(), "empty");
        assert_eq!(compile_rules(&[]).rules, WorldRules::default());
    }

    /// digest 稳定：同一次编译两次相同；改一个值就不同。
    #[test]
    fn the_digest_is_stable_and_sensitive() {
        let pack = pack_section();
        let layers = [RuleLayer {
            origin: RuleOrigin::PackRules,
            section: &pack,
        }];
        let first = compile_rules(&layers).digest;
        let second = compile_rules(&layers).digest;
        assert_eq!(first, second);
        assert_eq!(first.len(), 32);

        let changed = RulesSection {
            ticks_per_day: Some(12),
            ..pack_section()
        };
        let third = compile_rules(&[RuleLayer {
            origin: RuleOrigin::PackRules,
            section: &changed,
        }])
        .digest;
        assert_ne!(first, third);
    }

    /// 来源换了但值没换，digest 也要换——「这个值是谁给的」是编译结果的一部分。
    #[test]
    fn the_digest_separates_two_origins_with_the_same_values() {
        let pack = pack_section();
        let left = compile_rules(&[RuleLayer {
            origin: RuleOrigin::PackRules,
            section: &pack,
        }])
        .digest;
        let right = compile_rules(&[RuleLayer {
            origin: RuleOrigin::Ruleset("standard".to_owned()),
            section: &pack,
        }])
        .digest;
        assert_ne!(left, right);
    }
}
