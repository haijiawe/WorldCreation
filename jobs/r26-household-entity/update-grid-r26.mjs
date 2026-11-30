// 更新 144 格审计中 S6-E7 的 R26 证据，不改其他行与统计。
import { readFileSync, writeFileSync } from "node:fs";

const path = "docs/15-144-grid-audit.csv";
const lines = readFileSync(path, "utf8").split("\n");
const header = lines[0].split(",");
const idx = Object.fromEntries(header.map((name, i) => [name, i]));
const rowIndex = lines.findIndex((line) => line.startsWith("S6-E7,"));
if (rowIndex < 0) throw new Error("S6-E7 row missing");
const fields = lines[rowIndex].split(",");
if (fields.length !== header.length) throw new Error(`S6-E7 has ${fields.length} fields`);

const append = (name, text) => {
  const i = idx[name];
  fields[i] = fields[i] === "none" || fields[i] === "-" ? text : `${fields[i]};${text}`;
};

append(
  "code_evidence",
  [
    "crates/world-sim/src/birth.rs:224 内嵌 Household 实体",
    "crates/world-sim/src/birth.rs:247 内嵌 assign_founder_households 建户",
    "crates/world-sim/src/birth.rs:364 内嵌 enroll_in_household",
    "crates/world-sim/src/state.rs:820 内嵌 Society.households",
    "crates/world-sim/src/applier.rs:2235 内嵌 SetBeingBirth 入籍",
    "crates/app-api/src/projection.rs:890 内嵌 household_summaries 实体优先",
  ].join(";"),
);
append(
  "test_evidence",
  [
    "crates/world-sim/src/birth.rs:774 内嵌单测 founders_are_split_by_the_household_size_cycle",
    "crates/world-sim/src/birth.rs:818 内嵌单测 a_newborn_is_enrolled_into_its_household",
    "crates/app-api/tests/projection.rs:469 内嵌单测 birth_household_summary_uses_the_oldest_living_member_as_head",
    "crates/app-api/src/materialise.rs:1631 内嵌单测 every_founder_carries_a_birth_record_without_parents",
  ].join(";"),
);
append(
  "data_evidence",
  [
    "jobs/r26-household-entity/world-28/worldctl.json",
    "jobs/r26-household-entity/beings-28.json",
    "jobs/r26-household-entity/world-1000/worldctl.json",
    "jobs/r26-household-entity/households-1000.json",
    "jobs/r26-household-entity/households-1000-after-1000ticks.json",
  ].join(";"),
);
append(
  "replay_evidence",
  [
    "jobs/r26-household-entity/replay-28-year1.txt",
    "jobs/r26-household-entity/test-all.txt",
    "jobs/r26-household-entity/test-population.txt",
    "jobs/r26-household-entity/gates.txt",
  ].join(";"),
);

const gap = fields[idx.gap];
fields[idx.gap] = gap
  .replace(
    "但每户尺寸是作者设定，仍无 Household 实体/户主/住址/婚姻/抚养/继承",
    "但每户尺寸是作者设定；R26 已补 Household 实体（户号/成立 tick/成员表），仍无户主/住址/婚姻/抚养/继承",
  )
  .replace(
    "R24 已给 BirthRow 追加只读 household 摘要（成员数含死者、存活数、推定户主、当前最常见地点），28 人一年 28 行全部有摘要、14 户各 2 人，不改 schema/快照/RNG/tick，仍无 Household 实体/户主/住址/婚姻/继承",
    "R24 已给 BirthRow 追加只读 household 摘要；R26 已补 Household 实体与 schema 28，摘要改读实体成员表，仍无户主/住址/婚姻/抚养/继承",
  )
  .replace(
    "下一步 R26 Household 实体 v1（schema 28）",
    "R26 已 passed：28 人 14 户、1000 人 462 户、schema 28、旧快照拒绝、一年 replay 无分叉；下一步 R27 婚姻/抚养/继承",
  );
fields[idx.gap] +=
  "；R26 证据：28 人初始 926e947b… / 一年 9c5e244b… / 28 alive / 28 being / 14 户；1000 人初始 18eaa3c8… / 1000 tick 8f11bf47… / 1001 being / 986 alive / 462 户 / 1001 行有摘要；全量 201 段 / 3905 passed；六臂只重钉 hash。";

fields[idx.next_batch] = "R27";
fields[idx.updated_on] = "2026-11-29";
lines[rowIndex] = fields.join(",");
writeFileSync(path, lines.join("\n"));
console.log("updated S6-E7 -> R27");
