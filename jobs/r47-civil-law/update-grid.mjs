// R47：把 S7-E7 从 D1 改成 D2，并写清证据与剩余 gap。
import { readFileSync, writeFileSync } from "node:fs";

const path = "docs/15-144-grid-audit.csv";
const text = readFileSync(path, "utf8");
const newline = text.includes("\r\n") ? "\r\n" : "\n";
const lines = text.split(/\r?\n/);

const code =
  "crates/world-sim/src/rules.rs:220 CivilLaw/InheritanceRule/CivilLaw::validate;" +
  "crates/world-sim/src/family.rs:15 规则读取与 heirs 三档分层;" +
  "crates/world-sim/src/systems/aging_system.rs:597 遗产税;" +
  "crates/world-domain/src/command.rs:410 set_civil_law 载荷;" +
  "crates/world-sim/src/command.rs:206 evaluate_set_civil_law;" +
  "crates/world-sim/src/change.rs:714 Mutation::SetCivilLaw";

const tests =
  "crates/world-sim/src/rules.rs 内嵌 the_civil_law_validates_every_field/" +
  "inheritance_rules_round_trip_by_code/defaults_are_bit_for_bit_the_old_constants;" +
  "crates/world-sim/src/family.rs 内嵌 children_first_hands_the_estate_to_the_child/" +
  "equal_split_puts_spouse_and_children_in_one_layer/the_adulthood_threshold_comes_from_the_law;" +
  "crates/world-sim/src/systems/aging_system.rs 内嵌 an_inheritance_tax_lands_in_the_treasury_before_the_heirs;" +
  "crates/world-sim/src/command.rs 内嵌 a_civil_law_command_writes_the_field_and_two_facts/" +
  "a_civil_law_value_outside_the_range_is_refused/an_illegal_civil_law_is_refused_again_when_it_lands;" +
  "crates/world-domain/src/command.rs 内嵌载荷往返/未知字段/截断";

const data =
  "jobs/r47-civil-law/info-year1.json;" +
  "jobs/r47-civil-law/info-1000.json;" +
  "jobs/r47-civil-law/events-probe.txt;" +
  "jobs/r47-civil-law/info-probe.json";

const calibration =
  "crates/world-sim/CALIBRATION.md §3.5 文明法七字段（默认值逐位等于 R27 常量，范围是业务约束不是实测）";

const replay =
  "jobs/r47-civil-law/replay-year1.txt;jobs/r47-civil-law/replay-1000.txt;" +
  "jobs/r47-civil-law/replay-probe.txt";

const gap =
  "R47 把 R27 的家庭规则抬成世界状态里的文明法（`WorldRules.civil`，schema 34→35）：" +
  "成年年龄/婚配年龄差/每日婚配上上限/男女可婚上限/遗产税率/继承顺序第一层七个字段，" +
  "`set_civil_law` 命令 10 字节载荷 + `CIVIL_LAW_OUT_OF_RANGE` 拒绝码，" +
  "接受时写 `command.accepted` 与 `civil_law.changed`（带旧值与新值）；" +
  "继承三档 SpouseFirst/ChildrenFirst/EqualSplit，遗产先扣税再分。默认值逐位等于 R27 常量，" +
  "真实 28 人一年 71d64a86（28 alive / events 54,839 / mutations 1,856,564 / treasury 1758）、" +
  "1000 人 1000 tick b851fb86（986 alive / 1,001 being / events 7,843 / 41 活跃病例）与 R46 逐位相同；" +
  "两档 replay first_divergence=null，命令世界 replay 复现两代哈希。仍缺：" +
  "没有立法程序/议会/法官/判例，命令直接改法；没有离婚、再婚、收养、遗嘱、户主、住址、迁出；" +
  "税率与年龄范围是业务约束不是法律实证；未做「同一段死亡在两种税制下」的真实世界 A/B（world_id 全局唯一，" +
  "同 seed 的第二份目录会被 save 索引拒绝），遗产税只在单测与命令落地 / 读回上验证";

const row = [
  "S7-E7",
  "S7",
  "文明",
  "E7",
  "社会/人口/健康",
  "D",
  "D2",
  code,
  tests,
  data,
  calibration,
  replay,
  gap,
  "R48",
  "2026-11-30",
].join(",");

let replaced = false;
const next = lines.map((line) => {
  if (line.startsWith("S7-E7,")) {
    replaced = true;
    return row;
  }
  return line;
});
if (!replaced) throw new Error("S7-E7 行没找到");
writeFileSync(path, next.join(newline));
console.log("updated S7-E7 -> D2");
