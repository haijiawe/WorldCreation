//! 生态层：物种名册、生物量总量，以及按营养级汇总的生物量。
//!
//! 名册本身是 [`WorldState::ecology`] 里的 `Vec`：顺序就是状态自己的插入顺序，读模型**不重排**，
//! 因为那是生成器写下的顺序，重排会凭空造出一个新的「权威顺序」。唯一排序的是营养级汇总表，
//! 它按 `trophic_code` 升序——那张表是读模型自己聚合出来的，本来就该有确定顺序。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use world_domain::Grams;
use world_sim::state::WorldState;

/// 一个物种：id、名字、营养级、当前生物量，以及三龄级细分。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SpeciesRow {
    /// 物种的 base32 id。
    pub id: String,
    /// 物种名，来自状态本身。
    pub name: String,
    /// 营养级代码：`0` 生产者、`1` 草食、`2` 肉食（由 [`WorldState::ecology`] 的约定决定）。
    pub trophic_code: u8,
    /// 该物种当前生物量，单位克；生物量表里没有它时是 `0`。
    pub biomass_g: i64,
    /// 幼体生物量，单位克（R49）；没有登记细分时是 `0`。
    pub juvenile_g: i64,
    /// 成体生物量，单位克（R49）；没有登记细分时等于 [`SpeciesRow::biomass_g`]。
    pub adult_g: i64,
    /// 老体生物量，单位克（R49）；没有登记细分时是 `0`。
    pub elder_g: i64,
}

/// 一个区域的演替成熟度（R49）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SuccessionRow {
    /// 区域的 base32 id。
    pub region: String,
    /// 成熟度，`0..=10_000`，10,000 是顶极群落。
    pub maturity_bp: i32,
    /// 成熟度折算出的承载能力系数（`2_000..=10_000`）。
    pub coefficient_bp: i32,
}

/// 一个营养级的汇总。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TrophicRow {
    /// 营养级代码。
    pub trophic_code: u8,
    /// 这一级的物种数。
    pub species: u32,
    /// 这一级全部物种的生物量之和，单位克。
    pub biomass_g: i64,
}

/// 生态层的完整视图。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EcologyView {
    /// 物种总数，取自状态自己记的计数。
    pub species_count: u32,
    /// 物种名册，保持状态里的插入顺序。
    pub species: Vec<SpeciesRow>,
    /// 全部生物量之和，单位克（按 `biomass` 表求和，包含名册之外的键）。
    pub total_biomass_g: i64,
    /// 按营养级汇总，`trophic_code` 升序。
    pub biomass_by_trophic: Vec<TrophicRow>,
    /// 已登记演替成熟度的区域（R49），按区域 id 升序；没有登记的区域不在表里。
    pub succession: Vec<SuccessionRow>,
}

/// 构造生态层视图。
pub(super) fn build(state: &WorldState) -> EcologyView {
    let mut total_biomass_g: i64 = 0;
    for biomass in state.ecology.biomass.values() {
        total_biomass_g = total_biomass_g.saturating_add(biomass.get());
    }

    let mut species = Vec::with_capacity(state.ecology.species.len());
    let mut trophic: BTreeMap<u8, TrophicRow> = BTreeMap::new();
    for record in &state.ecology.species {
        let biomass = state
            .ecology
            .biomass
            .get(&record.id)
            .copied()
            .unwrap_or(Grams::ZERO);
        // R49：三龄级细分是只读投影。没有登记细分时 `cohorts_of` 读作「全部是成体」，
        // 所以这一列对 R48 及以前的世界也说得通。
        let cohorts = world_sim::nature::ecology::cohorts_of(state, record.id);
        species.push(SpeciesRow {
            id: record.id.to_base32(),
            name: record.name.clone(),
            trophic_code: record.trophic_code,
            biomass_g: biomass.get(),
            juvenile_g: cohorts.juvenile.get(),
            adult_g: cohorts.adult.get(),
            elder_g: cohorts.elder.get(),
        });
        let row = trophic.entry(record.trophic_code).or_insert(TrophicRow {
            trophic_code: record.trophic_code,
            species: 0,
            biomass_g: 0,
        });
        row.species = row.species.saturating_add(1);
        row.biomass_g = row.biomass_g.saturating_add(biomass.get());
    }

    // BTreeMap 已经按区域 id 升序，这里不重排；系数由同一份纯函数算出，与承载能力的用法一致。
    let succession = state
        .ecology
        .succession
        .iter()
        .map(|(region, record)| SuccessionRow {
            region: region.to_base32(),
            maturity_bp: record.maturity_bp,
            coefficient_bp: world_sim::nature::ecology::succession_coefficient_bp(
                record.maturity_bp,
            ),
        })
        .collect();

    EcologyView {
        species_count: state.ecology.species_count,
        species,
        total_biomass_g,
        biomass_by_trophic: trophic.into_values().collect(),
        succession,
    }
}
