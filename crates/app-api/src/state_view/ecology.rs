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

/// 一个物种：id、名字、营养级、当前生物量。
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
        species.push(SpeciesRow {
            id: record.id.to_base32(),
            name: record.name.clone(),
            trophic_code: record.trophic_code,
            biomass_g: biomass.get(),
        });
        let row = trophic.entry(record.trophic_code).or_insert(TrophicRow {
            trophic_code: record.trophic_code,
            species: 0,
            biomass_g: 0,
        });
        row.species = row.species.saturating_add(1);
        row.biomass_g = row.biomass_g.saturating_add(biomass.get());
    }

    EcologyView {
        species_count: state.ecology.species_count,
        species,
        total_biomass_g,
        biomass_by_trophic: trophic.into_values().collect(),
    }
}
