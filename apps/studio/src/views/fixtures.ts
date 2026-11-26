/**
 * Synthetic layer views for the tests.
 *
 * Only envelopes and top-level view objects are written out by hand and checked
 * with `satisfies` (so a renamed or removed vector stops this file compiling).
 * Row records go through `rows<T>()`, an explicit cast: the row shapes are
 * already enforced where they matter — in each layer component's column
 * renderers, which are typed against the contracts package. A fixture only has
 * to be plausible, not to duplicate the wire type.
 */
import type {
  AmbianceRow,
  AnchorRow,
  ArmyRow,
  AscensionRow,
  BattleRow,
  BuildingRow,
  CivilWarRow,
  ColonyRow,
  ContactRow,
  CorruptionRow,
  Coverage,
  CultureView,
  DungeonRow,
  EnvoyOutcomeRow,
  EnvoyRow,
  ExamRow,
  ExpeditionRow,
  ExplorationView,
  FactionalismRow,
  FallRow,
  FestivalRow,
  IndustryView,
  InventionRow,
  LayerView,
  MandateRow,
  MarriageRow,
  MilitaryView,
  OfficeRow,
  PeaceRow,
  PoliticsView,
  PowerRungRow,
  QuestRow,
  RankRow,
  RelationRow,
  RemovalRow,
  ReviewRow,
  RouteRow,
  SiegeRow,
  StageView,
  StandingRow,
  SuccessionRow,
  TreatyRow,
  TurnRow,
  WarRow,
  WorkRow,
  WorkshopRow,
  WorldLayerViewDto,
} from '@worldcreation/contracts';

import type { LayerName, LayerViewClient } from './client';
import { createStubLayerViewClient } from './client';

export const WORLD_ID = '2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b';
/** 26-character uppercase base32, the shape of a being/location id. */
export const BEING_ID = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ';
export const OTHER_BEING_ID = 'ZYXWVUTSRQPONMLKJIHGFEDCBA';
/** Opaque faction ids are not hex; the UI must not assume a shape. */
export const FACTION_ID = 'faction:house-a';
export const DYNASTY_ID = 'dynasty:house-a';

function rows<T>(values: readonly Record<string, unknown>[]): T[] {
  return values as unknown as T[];
}

export function coverage(overrides: Partial<Coverage> = {}): Coverage {
  return {
    events_in_log: 12,
    events_committed: 12,
    pruned_events: 0,
    interior_gaps: 0,
    first_sequence: 101,
    last_sequence: 112,
    facts_matched: 5,
    facts_decoded: 5,
    undecodable_facts: 0,
    kinds: [{ kind: 'politics_office', retention: 'durable', seen: 5, decoded: 5 }],
    ...overrides,
  };
}

export function politicsView(): PoliticsView {
  return {
    coverage: coverage(),
    window_start_day: 30,
    window_days: 90,
    current_dynasty: DYNASTY_ID,
    current_dynasty_name: 'House A',
    offices: rows<OfficeRow>([
      { being: BEING_ID, being_name: null, grade: 3, path: 'exam', day: 41 },
    ]),
    removals: rows<RemovalRow>([
      { being: OTHER_BEING_ID, being_name: 'Advisor B', cause: 'corruption', day: 44 },
    ]),
    exams: rows<ExamRow>([
      { being: BEING_ID, being_name: null, grade: 2, score: 88, day: 45 },
    ]),
    reviews: rows<ReviewRow>([
      { being: BEING_ID, being_name: null, before: 3, after: 4, unchanged: false, day: 46 },
    ]),
    corruption: rows<CorruptionRow>([
      { being: BEING_ID, being_name: null, amount: 9_500n, caught: true, day: 47 },
    ]),
    factionalism: rows<FactionalismRow>([
      { faction: FACTION_ID, faction_name: null, casualties: 2, day: 48 },
    ]),
    envoys: rows<EnvoyRow>([
      { from: FACTION_ID, to: 'faction:house-b', action: 'gift', day: 49 },
    ]),
    envoy_outcomes: rows<EnvoyOutcomeRow>([
      { first: FACTION_ID, second: 'faction:house-b', result: 'accepted', day: 50 },
    ]),
    marriages: rows<MarriageRow>([
      { first: BEING_ID, second: OTHER_BEING_ID, day: 51 },
    ]),
    treaties: rows<TreatyRow>([
      { first: FACTION_ID, second: 'faction:house-b', action: 'signed', day: 52 },
    ]),
    ascensions: rows<AscensionRow>([
      {
        faction: FACTION_ID,
        faction_name: 'House A',
        era: 'kaiyuan',
        era_name: 'Kaiyuan',
        power: 70,
        day: 53,
      },
    ]),
    turns: rows<TurnRow>([
      {
        faction: FACTION_ID,
        faction_name: 'House A',
        from: 'regent',
        to: 'emperor',
        power: 71,
        day: 54,
      },
    ]),
    mandates: rows<MandateRow>([
      { faction: FACTION_ID, points: 12, cause: 'victory', day: 55 },
    ]),
    falls: rows<FallRow>([{ faction: 'faction:house-c', cause: 'defeat', day: 56 }]),
    successions: rows<SuccessionRow>([{ from: BEING_ID, to: OTHER_BEING_ID, day: 57 }]),
    civil_wars: rows<CivilWarRow>([
      { winner: FACTION_ID, loser: 'faction:house-c', day: 58 },
    ]),
    standings: rows<StandingRow>([
      { faction: FACTION_ID, faction_name: 'House A', power_score: 64 },
    ]),
    relations: rows<RelationRow>([
      { first: FACTION_ID, second: 'faction:house-b', points: 7, standing: 'warm' },
    ]),
  };
}

export function militaryView(): MilitaryView {
  return {
    coverage: coverage(),
    promotions: 3,
    ranked_beings: 9,
    siege_count: 2,
    sieges_taken: 1,
    sieges_held: 1,
    equipment_level: 4,
    equipment_bonus_bp: 1250,
    wars: rows<WarRow>([
      {
        first: FACTION_ID,
        first_name: 'House A',
        second: 'faction:house-b',
        second_name: null,
        cause: 'border',
        day: 61,
      },
    ]),
    battles: rows<BattleRow>([
      {
        first: FACTION_ID,
        second: 'faction:house-b',
        day: 62,
        intensity: 40,
        low_won: false,
        siege: true,
        attacker: FACTION_ID,
        defender: 'faction:house-b',
        casualties: 120,
        winner: FACTION_ID,
        loser: 'faction:house-b',
      },
    ]),
    peaces: rows<PeaceRow>([
      { first: FACTION_ID, second: 'faction:house-b', day: 63, days: 30 },
    ]),
    ranks: rows<RankRow>([
      {
        being: BEING_ID,
        being_name: null,
        rung: 2,
        rung_name: 'captain',
        day: 64,
        cause: 'merit',
      },
    ]),
    sieges: rows<SiegeRow>([
      {
        first: FACTION_ID,
        second: 'faction:house-b',
        day: 65,
        outcome: 'taken',
        attacker: FACTION_ID,
        defender: 'faction:house-b',
        casualties: 40,
      },
    ]),
    armies: rows<ArmyRow>([
      { faction: FACTION_ID, faction_name: 'House A', strength: 320 },
    ]),
  };
}

export function explorationView(): ExplorationView {
  return {
    coverage: coverage(),
    dungeons_full: false,
    delve_count: 4,
    routes_full: true,
    colonies_full: false,
    contacts_full: false,
    expeditions_full: false,
    quests_full: false,
    quests_open: 2,
    colonial_population: 2_400,
    dungeons: rows<DungeonRow>([
      {
        dungeon_id: '1001',
        region: 'region:1',
        region_name: null,
        tier: 2,
        tier_code: 2,
        day: 70,
      },
    ]),
    routes: rows<RouteRow>([
      {
        route_id: '2001',
        from: 'region:1',
        from_name: null,
        to: 'region:2',
        to_name: 'Region Two',
        safety: 3,
        kind: 'road',
        day: 71,
      },
    ]),
    colonies: rows<ColonyRow>([
      {
        colony_id: '3001',
        mother: 'region:1',
        mother_name: null,
        resource: 'iron',
        population: 900,
        day: 72,
      },
    ]),
    contacts: rows<ContactRow>([
      { race_id: '4001', tech_level: 3, stance: 'neutral', amicable: true, day: 73 },
    ]),
    expeditions: rows<ExpeditionRow>([
      {
        expedition_id: '5001',
        leader: BEING_ID,
        leader_name: null,
        destination: 'region:9',
        destination_name: null,
        day: 74,
      },
    ]),
    quests: rows<QuestRow>([
      {
        quest_id: '6001',
        poster: BEING_ID,
        poster_name: null,
        target: 'region:9',
        reward: 500,
        kind: 'slay',
        day: 75,
        closed: null,
      },
      {
        quest_id: '6002',
        poster: OTHER_BEING_ID,
        poster_name: 'Advisor B',
        target: null,
        reward: 800,
        kind: 'deliver',
        day: 76,
        closed: { closer: OTHER_BEING_ID, closer_name: null, outcome: 'done', pays: 800, day: 77 },
      },
    ]),
  };
}

export function stageView(): StageView {
  return {
    coverage: coverage(),
    day: 120,
    ambiance_active: 1,
    anchors_fireable: 2,
    anchors_lapsed: 1,
    ambiance_window_days: 10,
    anchor_window_days: 30,
    ambiance: rows<AmbianceRow>([
      {
        kind: 'festival',
        kind_code: 2,
        lighting: 'warm',
        weight_bp: 3000,
        intensity_bp: 4500,
        reason: 'harvest',
        day: 118,
        expire_day: 125,
        covers_today: true,
      },
    ]),
    anchors: rows<AnchorRow>([
      {
        subject: BEING_ID,
        subject_name: null,
        kind_code: 1,
        cause: 'oath',
        cause_label: 'Broken oath',
        day: 100,
        due_day: 130,
        grace_day: 140,
        resolved: false,
        missed: false,
        years_left: 2,
      },
    ]),
  };
}

export function industryView(): IndustryView {
  return {
    coverage: coverage(),
    workshops_full: false,
    inventions_full: true,
    mean_efficiency_bp: 1200,
    power_level: 'steam',
    power_level_code: 2,
    power_complete: false,
    power_next: 'electric',
    workshops: rows<WorkshopRow>([
      {
        workshop_id: '7001',
        location: 'region:1',
        location_name: null,
        founder: BEING_ID,
        founder_name: null,
        scale: 'small',
        scale_code: 1,
        workforce: 12,
        specialty: 'smithing',
        day: 80,
      },
    ]),
    inventions: rows<InventionRow>([
      {
        invention_id: '8001',
        inventor: BEING_ID,
        inventor_name: null,
        kind: 'tool',
        level: 2,
        efficiency_bp: 1200,
        day: 81,
      },
    ]),
    power_rungs: rows<PowerRungRow>([{ level: 'steam', level_code: 2, day: 82 }]),
  };
}

export function cultureView(): CultureView {
  return {
    coverage: coverage(),
    buildings: rows<BuildingRow>([
      // 一栋走到「建成」、一栋还停在「规划」：没有生命周期事实的建筑照样出现，
      // 而不是消失——这条是 culture 层的真实行为，fixture 也照它写。
      {
        building_id: '9001',
        location: 'region:1',
        location_name: null,
        phase: 'done',
        phase_code: 2,
        level: 2,
        day: 83,
      },
      {
        building_id: '9002',
        location: 'region:1',
        location_name: null,
        phase: 'planned',
        phase_code: 0,
        level: 1,
        day: 84,
      },
    ]),
    works: rows<WorkRow>([
      {
        work_id: '9101',
        author: BEING_ID,
        author_name: null,
        domain: 'poetry',
        domain_code: 0,
        quality: 3,
        spread: 40,
        day: 85,
        live: true,
      },
      {
        work_id: '9102',
        author: BEING_ID,
        author_name: null,
        domain: 'craft',
        domain_code: 4,
        quality: 2,
        spread: 0,
        day: 86,
        live: false,
      },
    ]),
    festivals: rows<FestivalRow>([
      { festival_id: '9201', index: 1, year: 4, attendance: 120, day: 87 },
    ]),
  };
}

const VIEWS: Readonly<Record<LayerName, () => LayerView>> = {
  politics: politicsView,
  military: militaryView,
  exploration: explorationView,
  stage: stageView,
  industry: industryView,
  culture: cultureView,
};

/** One envelope for `layer`, at a fixed tick, with a fresh complete coverage. */
export function layerViewDto(layer: LayerName, worldId: string = WORLD_ID): WorldLayerViewDto {
  return {
    layer,
    world_id: worldId,
    tick: '412',
    coverage: coverage(),
    view: VIEWS[layer](),
  };
}

/**
 * A stub client holding one fixture per layer, for any test that mounts the panel
 * (the app shell does, and its production client would otherwise be a real IPC
 * call). Overrides replace a single layer's answer.
 */
export function fixtureLayerViewClient(
  worldId: string,
  overrides: Partial<Record<LayerName, WorldLayerViewDto>> = {},
): LayerViewClient {
  return createStubLayerViewClient({
    worldId,
    views: {
      politics: layerViewDto('politics', worldId),
      military: layerViewDto('military', worldId),
      exploration: layerViewDto('exploration', worldId),
      stage: layerViewDto('stage', worldId),
      industry: layerViewDto('industry', worldId),
      culture: layerViewDto('culture', worldId),
      ...overrides,
    },
  });
}
