// R48：把 S6-E4 与 S7-E4 从 D1 改成 D2，并回填 code/test/data/calibration/replay/gap。
import { readFileSync, writeFileSync } from "node:fs";

const path = "docs/15-144-grid-audit.csv";
const text = readFileSync(path, "utf8");
const nl = text.includes("\r\n") ? "\r\n" : "\n";
const lines = text.split(/\r?\n/);

const soilTests = [
  "every_climate_code_up_to_the_max_has_a_profile",
  "the_table_covers_all_five_textures",
  "rain_erosivity_rises_with_precipitation",
  "rain_erosivity_hits_the_table_nodes",
  "a_denser_cover_erodes_less",
  "the_erosion_penalty_is_capped_at_forty_percent",
  "dry_land_keeps_more_of_its_fertility_than_the_rainforest",
].join("/");

const rows = {
  "S6-E4": {
    design_status: "D",
    level: "D2",
    code: [
      "crates/world-hydro/src/soil.rs:1 SoilTexture/SoilProfile/SOIL_BY_CLIMATE(15 档)",
      "soil.rs rain_erosivity 8 节点插值",
      "soil.rs annual_loss_t_per_ha_x100(USLE 简化)",
      "soil.rs fertility_after_erosion_bp/farming_soil_bp",
      "crates/world-hydro/src/bin/hydroctl.rs:56 15 档土壤表",
    ].join(";"),
    test: `crates/world-hydro/src/soil.rs 内嵌 ${soilTests}`,
    data: "jobs/r48-soil-erosion/info-year1.json（soil 7 行）;jobs/r48-soil-erosion/census-six-arms.json",
    calibration:
      "crates/world-hydro/CALIBRATION.md §8 生物群区参照（年降水/质地/K 范围中点/肥力都是参照不是实测，LS 固定 0.3）",
    replay: "jobs/r48-soil-erosion/replay-year1.txt",
    gap:
      "R48 把土壤从「无」补到「15 档气候各一套质地、可蚀性与肥力，加 USLE 简化侵蚀率」：质地五类、K 300–4500、肥力 0–10000 bp、耕地侵蚀 32–14392（0.01 t/(ha·yr)）、地力折减封顶 40%，全部是 climate_code 的纯函数，不进快照（SchemaVersion 仍是 35）。仍缺：没有数字高程与坡度（LS 固定 0.3，山区与平原一样）、没有板块构造（docs/13 §9 明确不做）、土壤剖面不是这个世界的实测而是 Whittaker/FAO 的生物群区参照、侵蚀没有存量（没有表土厚度，只折当年地力）、没有水土保持措施（P=1）",
    next: "—",
  },
  "S7-E4": {
    design_status: "P",
    level: "D2",
    code: [
      "crates/world-sim/src/systems/farming_system.rs:203 按地块所在区域的气候取耕地地力并传进收成",
      "crates/world-sim/src/material.rs:646 harvest_grams 第 6 参数 soil_bp",
      "tools/dev/worldctl/src/commands.rs soil_wire（info.soil 每区域一条）",
    ].join(";"),
    test: [
      "crates/world-sim/src/systems/farming_system.rs 内嵌 a_farmer_harvests_into_the_ledger_and_clears_the_field/the_water_account_scales_the_harvest_by_its_supply_ratio（改读真实地力）",
      "crates/world-sim/src/material.rs 内嵌 4 条收成测试（soil_bp=10_000 时与 R47 逐位相同）",
    ].join(";"),
    data:
      "jobs/r48-soil-erosion/census-six-arms.json（六臂 grain_by_location 全线下移）;jobs/r48-soil-erosion/info-1000.json",
    calibration:
      "crates/world-sim/CALIBRATION.md §3.6 表（15 档耕地地力 0–8493 bp，六臂只动粮食不动人）",
    replay: "jobs/r48-soil-erosion/replay-1000.txt",
    gap:
      "R48 让文明层的收成第一次读「这块地的土好不好」：每块田的收成乘所在气候的耕地地力（3000–8500 bp），六臂 alive/births/deaths 与逐地点死亡、transport 逐位不变、grain_by_location 全线下移（savanna 两站点 −600 到 −1600 g 最明显）。仍缺：侵蚀不进税基/地租/土地价格、没有水土保持投资与梯田、没有土地退化导致的弃耕、agriculture_system 的容量口径不折地力（只折田块实际收成，避免双重打折）",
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
