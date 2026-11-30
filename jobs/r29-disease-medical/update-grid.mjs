// R29 网格审计回填：S6-E7 保持 D2，S7-E7 保持 D1。
import { readFileSync, writeFileSync } from "node:fs";

const path = "docs/15-144-grid-audit.csv";
const lines = readFileSync(path, "utf8").split(/\r?\n/);

function appendField(fields, index, value) {
  fields[index] = fields[index] ? `${fields[index]};${value}` : value;
}

for (let i = 0; i < lines.length; i++) {
  if (lines[i].startsWith("S6-E7,")) {
    const f = lines[i].split(",");
    appendField(f, 7, "crates/world-sim/src/health.rs;crates/world-sim/src/systems/seir_system.rs;crates/world-sim/src/systems/aging_system.rs;crates/app-api/src/state_view/health.rs;tools/dev/worldctl/src/commands.rs");
    appendField(f, 8, "crates/world-sim/src/health.rs 内嵌单测;crates/world-sim/src/systems/seir_system.rs 内嵌治疗位/免疫/精力测试;crates/world-sim/src/systems/aging_system.rs 内嵌孕产妇/婴儿测试;crates/world-sim/tests/applier_validation.rs immunity_is_written_cleared_and_rejected_for_unknown_beings;crates/app-api/src/state_view/health.rs 内嵌单测");
    appendField(f, 9, "jobs/r29-disease-medical/info-28.txt;jobs/r29-disease-medical/archive-28.txt;jobs/r29-disease-medical/info-1000.txt;jobs/r29-disease-medical/archive-1000.txt");
    appendField(f, 10, "crates/world-sim/CALIBRATION.md:260 R29 疾病与医疗 v1");
    appendField(f, 11, "jobs/r29-disease-medical/replay-28-year1.txt;jobs/r29-disease-medical/replay-1000.txt;jobs/r29-disease-medical/test-all-final.txt;jobs/r29-disease-medical/test-population.txt;jobs/r29-disease-medical/verification.md;jobs/r29-disease-medical/contract.md");
    appendField(f, 12, "R29 已把疾病/医疗 v1 接进个体与地点层（免疫 180 天进状态、0.5%/日引入、分年龄 CFR 五档、每地点 1–5 治疗位、暴露降精力、孕产妇/婴儿死亡进账本），但默认 28 人一年无病例、孕产妇/婴儿路径只由诊断夹具证明；仍无医院/医生、医疗财政、药品/疫苗/隔离/多种疾病、接触网络与家庭内传播，也还没有真实年龄别 CFR/MMR/NMR 校准");
    f[13] = "R30/R31";
    f[14] = "2026-11-29";
    lines[i] = f.join(",");
  } else if (lines[i].startsWith("S7-E7,")) {
    const f = lines[i].split(",");
    appendField(f, 7, "crates/world-sim/src/health.rs;crates/world-sim/src/systems/seir_system.rs;crates/world-sim/src/systems/aging_system.rs;crates/app-api/src/state_view/health.rs");
    appendField(f, 8, "crates/world-sim/src/health.rs 内嵌单测;crates/world-sim/src/systems/seir_system.rs 内嵌单测;crates/world-sim/src/systems/aging_system.rs 内嵌单测;crates/app-api/src/state_view/health.rs 内嵌单测");
    appendField(f, 9, "jobs/r29-disease-medical/info-1000.txt;jobs/r29-disease-medical/archive-1000.txt");
    appendField(f, 10, "crates/world-sim/CALIBRATION.md:260 R29 疾病与医疗 v1");
    appendField(f, 11, "jobs/r29-disease-medical/replay-1000.txt;jobs/r29-disease-medical/test-all-final.txt");
    appendField(f, 12, "R29 已有个体/地点层疾病、免疫与 1–5 治疗位（1000 人 1,000 tick 有 41 活跃病例/98 免疫/1 在治），但文明层的公共卫生制度、医疗财政、医院/医护编制、药品供应链、疫苗/隔离政策、家庭制度和户主/住址/迁出仍未建；SEIR 接触结构仍按地点人口密度，不是家庭或真实接触网络");
    f[13] = "R31";
    f[14] = "2026-11-29";
    lines[i] = f.join(",");
  }
}

writeFileSync(path, lines.join("\n"));
console.log("grid rows updated");
