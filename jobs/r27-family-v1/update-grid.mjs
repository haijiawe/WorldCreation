import { readFileSync, writeFileSync } from "node:fs";

const path = "docs/15-144-grid-audit.csv";
const lines = readFileSync(path, "utf8").split(/\r?\n/);
const trailing = lines.pop();
const out = [];
for (const line of lines) {
  if (!line.startsWith("S6-E7,") && !line.startsWith("S7-E7,")) {
    out.push(line);
    continue;
  }
  const fields = line.split(",");
  if (fields.length !== 15) throw new Error(`bad field count ${fields.length} in ${fields[0]}`);
  if (fields[0] === "S6-E7") {
    fields[7] +=
      ";crates/world-sim/src/family.rs:26;crates/world-sim/src/family.rs:132;" +
      "crates/world-sim/src/family.rs:158;crates/world-sim/src/family.rs:201;" +
      "crates/world-sim/src/systems/family_system.rs:80;crates/world-sim/src/state.rs:827;" +
      "crates/world-sim/src/state.rs:832;crates/world-sim/src/change.rs:650;" +
      "crates/world-sim/src/change.rs:661;crates/world-sim/src/change.rs:669;" +
      "crates/world-sim/src/applier.rs:1063;crates/world-sim/src/systems/aging_system.rs:367";
    fields[8] +=
      ";crates/world-sim/src/family.rs:479;crates/world-sim/src/systems/family_system.rs:253;" +
      "crates/world-sim/src/systems/family_system.rs:280;" +
      "crates/world-sim/src/systems/aging_system.rs:1123;" +
      "crates/world-sim/src/systems/aging_system.rs:1160";
    fields[9] +=
      ";jobs/r27-family-v1/family-audit-28.txt;jobs/r27-family-v1/family-audit-1000.txt;" +
      "jobs/r27-family-v1/info-28-year1.txt;jobs/r27-family-v1/info-1000-1000ticks.txt";
    fields[10] += ";crates/world-sim/CALIBRATION.md:258 R27 家庭 v1";
    fields[11] +=
      ";jobs/r27-family-v1/replay-28-year1.txt;jobs/r27-family-v1/replay-1000.txt;" +
      "jobs/r27-family-v1/test-all.txt;jobs/r27-family-v1/test-population.txt;" +
      "jobs/r27-family-v1/gates.txt";
    fields[12] +=
      "；R27 已补基础婚姻/丧偶收口/孤儿监护/第一非空层无遗嘱继承，schema 29、50 系统、" +
      "28 人 1 段婚姻/3 监护、1000 人 247 段婚姻/163 监护，两档货币守恒；" +
      "仍无离婚/再婚/收养/遗嘱/遗产税/户主/住址/迁出/分家/合并，婚姻与 heirs 是作者规则，不是法律校准";
    fields[13] = "R28";
  } else {
    fields[12] =
      "R27 已建个体层家庭 v1（配偶/孤儿监护/无遗嘱继承）；文明层的家庭制度、婚姻法、" +
      "继承制度、户主/住址/迁出仍未建，SEIR 接触结构仍按地点人口密度而非户，医疗资源仍无。" +
      "后续 R28/R31。";
    fields[13] = "R31";
  }
  out.push(fields.join(","));
}
writeFileSync(path, out.join("\n") + "\n");
console.log(`updated ${out.length} lines`);
