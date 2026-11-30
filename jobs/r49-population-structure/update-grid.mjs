// R49：把 S6-E5 与 S7-E5 从 D1 改成 D2，并回填 code/test/data/calibration/replay/gap。
//
// 字段里绝不能出现英文逗号（CSV 15 列）：千分位一律不写（2000 而不是 2,000）。
import { readFileSync, writeFileSync } from "node:fs";

const path = "docs/15-144-grid-audit.csv";
const text = readFileSync(path, "utf8");
const nl = text.includes("\r\n") ? "\r\n" : "\n";
const lines = text.split(/\r?\n/);

const cohortTests = [
  "an_unregistered_species_reads_as_all_adults",
  "aging_moves_mass_from_juvenile_to_adult_to_elder",
  "an_all_adult_species_never_loses_mass_to_old_age_in_its_first_pass",
  "predation_prefers_juveniles_but_caps_at_sixty_percent",
  "a_capped_juvenile_bite_falls_through_to_elders_when_adults_are_gone",
  "a_drain_has_no_juvenile_cap",
  "succession_coefficient_runs_from_the_floor_to_full",
  "degradation_collapses_maturity_immediately_and_recovery_is_daily",
  "rescaling_keeps_the_target_total_and_the_shape",
  "an_empty_split_rescales_to_all_adults",
].join("/");

const rows = {
  "S6-E5": {
    design_status: "D",
    level: "D2",
    code: [
      "crates/world-sim/src/state.rs:421 Cohorts(juvenile/adult/elder)",
      "state.rs:466 Succession(maturity_bp 默认 10000)",
      "crates/world-sim/src/nature/ecology.rs RECRUIT_PER_DAY_BP/SENESCE_PER_DAY_BP/ELDER_MORTALITY_PER_DAY_BP",
      "ecology.rs JUVENILE_TAKE_BP",
      "ecology.rs aging_step/take_from_cohorts/drain_from_cohorts",
      "ecology.rs succession_coefficient_bp/next_maturity",
      "crates/world-sim/src/change.rs SetCohorts/SetSuccession",
    ].join(";"),
    test: [
      `crates/world-sim/src/nature/ecology.rs 内嵌 ${cohortTests}`,
      "crates/world-sim/tests/nature.rs 11 条（守恒断言已含老体死亡出口）",
    ].join(";"),
    data:
      "jobs/r49-population-structure/info-year1.json（cohorts_registered=128 succession_registered=7 lowest_maturity_bp=9085）;jobs/r49-population-structure/census-six-arms.json",
    calibration:
      "crates/world-sim/CALIBRATION.md §3.7（三条日率 300/40/120 bp 与演替 10 bp/日、下限 2000 都是作者设定；稳态形状 幼 9.1% / 成 68.2% / 老 22.7% 是解析解不是实测）",
    replay: "jobs/r49-population-structure/replay-year1.txt",
    gap:
      "R49 把「一个物种多少生物量」补成「这些生物量里有多少是幼体/成体/老体」，并给每个区域一个演替成熟度：只有成体能繁殖、捕食优先吃幼体（单次最多 60%）、老体按日自然死亡离开账本，成熟度乘在承载能力上、退化立刻压回、恢复 10 bp/日。仍缺：个体仍只是生物量的纯投影（CAP-032 明确「个体永不回写种群」）、**生境斑块判定不做**（docs/15 的 gap 保留）、没有食物网（仍是三级线性链）、没有真实种群统计校准（三条日率是作者设定，真实率在 E7a）、没有年龄别的繁殖力差异、没有迁徙对种群结构的选择效应",
    next: "—",
  },
  "S7-E5": {
    design_status: "D",
    level: "D2",
    code: [
      "crates/world-sim/src/systems/nature_life_system.rs:117 day_share_bp 按通路时长/日长折算",
      "nature_life_system.rs 捕食段 take_from_cohorts 与捕食者成体记账",
      "nature_life_system.rs 出生段 can_reproduce_cohorts 与 drain_from_cohorts",
      "nature_life_system.rs 演替段 next_maturity → SetSuccession",
      "nature_life_system.rs 老化段 aging_step → elder_deaths 进守恒断言",
      "crates/world-sim/src/nature/ecology.rs:209 producer_capacity 乘 succession_coefficient_bp",
      "crates/app-api/src/state_view/ecology.rs SpeciesRow 三列 + SuccessionRow",
      "tools/dev/worldctl/src/commands.rs ecology_wire（info.ecology）",
    ].join(";"),
    test: [
      "crates/world-sim/src/nature/ecology.rs 内嵌 10 条 R49 单测",
      "crates/world-sim/tests/nature.rs 11 条（真实状态上跑通路并核对守恒）",
      "crates/app-api/src/state_view/ecology.rs 内嵌视图测试",
    ].join(";"),
    data:
      "jobs/r49-population-structure/info-1000.json（986 alive / 1001 being / cohorts_registered=128 / succession_registered=6）;jobs/r49-population-structure/census-six-arms.json（六臂 alive/births/deaths 与 R48 逐位相同）",
    calibration:
      "crates/world-sim/CALIBRATION.md §3.7（演替系数 2000–10000 bp 乘在承载能力上；六臂只跑 41 个世界日所以看不到行为差异）",
    replay: "jobs/r49-population-structure/replay-1000.txt",
    gap:
      "R49 让文明层看到的生态第一次有结构：演替成熟度决定了这个区域能养多少生产者，退化（灾害/瘟疫/灭绝）把它立刻压回、安静下来再按日恢复；物种账目里能读出幼体/成体/老体的比例。仍缺：演替不进税收、地租、土地价格与林业/牧业产出、没有森林砍伐与放牧造成的显式退化（退化只来自环境事件）、没有生态服务估值、没有物种保护与猎杀政策、没有食物网与关键种",
    next: "—",
  },
};

let updated = 0;
for (const [cellId, row] of Object.entries(rows)) {
  const i = lines.findIndex((line) => line.startsWith(cellId + ","));
  if (i < 0) throw new Error(`没找到 ${cellId}`);
  const cells = lines[i].split(",");
  if (cells.length !== 15) throw new Error(`${cellId} 列数 ${cells.length}`);
  cells[5] = row.design_status;
  cells[6] = row.level;
  cells[7] = row.code;
  cells[8] = row.test;
  cells[9] = row.data;
  cells[10] = row.calibration;
  cells[11] = row.replay;
  cells[12] = row.gap;
  cells[13] = row.next;
  cells[14] = "2026-11-30";
  const joined = cells.join(",");
  if (joined.split(",").length !== 15) throw new Error(`${cellId} 写回后列数变了`);
  lines[i] = joined;
  updated += 1;
}

writeFileSync(path, lines.join(nl));
console.log(`updated ${updated} cells`);

const counted = lines
  .filter((line) => line && !line.startsWith("cell_id"))
  .reduce((acc, line) => {
    const level = line.split(",")[6];
    acc[level] = (acc[level] || 0) + 1;
    return acc;
  }, {});
console.log(counted);
