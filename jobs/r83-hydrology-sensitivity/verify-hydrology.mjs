#!/usr/bin/env node
// R83 独立复算：只读 hydroctl hydrology-sensitivity 生成的 CSV，不调用 Rust。
// 用 BigInt 重算整数日账（产流、入渗、蒸散、深层下渗、土壤末值）与 OAT 弹性。
//
// 用法：
//   node jobs/r83-hydrology-sensitivity/verify-hydrology.mjs [csv...]
// 默认复算 hydrology-default.csv 与 hydrology-wet.csv。

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));

const HEADER = [
  "rain_um", "coefficient_ppm", "capacity_um", "initial_um", "et_um", "delta_bp",
  "base_runoff_um", "base_runoff_ml", "base_soil_end_um", "base_deep_percolation_um",
  "parameter", "base_value", "low_value", "high_value", "low_runoff_ml",
  "high_runoff_ml", "runoff_elasticity_bp", "low_soil_end_um", "high_soil_end_um",
  "soil_end_elasticity_bp",
];

const PARAMETERS = ["rain", "coefficient", "capacity", "initial", "et"];
const DEFAULTS = [
  "hydrology-default.csv",
  "hydrology-wet.csv",
  "hydrology-dry.csv",
  "hydrology-boundary.csv",
];
const CELLS = 1000n;
const CELL_AREA_M2 = 10000n;
const MAX_UM = 1000000n;
const MAX_PPM = 1000000n;

let checks = 0;
let failures = 0;
const details = [];

function fail(file, line, message) {
  failures += 1;
  details.push(`${file}:${line}: ${message}`);
}

function check(file, line, label, actual, expected, tolerance = 0) {
  checks += 1;
  if (actual === null || expected === null) {
    if (actual !== expected) {
      fail(file, line, `${label}: 期望 ${expected}，实得 ${actual}`);
    }
    return;
  }
  const delta = Math.abs(Number(actual) - Number(expected));
  if (delta > tolerance) {
    fail(file, line, `${label}: 期望 ${expected}，实得 ${actual}（差 ${delta}）`);
  }
}

function parseIntField(value) {
  if (value === "") return null;
  if (!/^-?\d+$/.test(value)) throw new Error(`不是整数：${value}`);
  return value;
}

function clamp(value, low, high) {
  return value < low ? low : value > high ? high : value;
}

function perturb(base, factorBp, low, high) {
  const factor = BigInt(clamp(factorBp, 0, 20000));
  const raw = (BigInt(base) * factor) / 10000n;
  return clamp(raw, low, high);
}

function hydrologyOutputs(rain, coefficient, capacity, initial, et) {
  const rainUm = rain < 0n ? 0n : rain;
  const coefficientPpm = clamp(coefficient, 0n, MAX_PPM);
  const capacityUm = capacity < 1n ? 1n : capacity;
  const initialUm = clamp(initial, 0n, capacityUm);
  const etUm = et < 0n ? 0n : et;

  const runoffUm = (rainUm * coefficientPpm) / MAX_PPM;
  const infiltration = rainUm - runoffUm;
  const afterInfiltration = initialUm + infiltration;
  const etActual = afterInfiltration < etUm ? afterInfiltration : etUm;
  const afterEt = afterInfiltration - etActual;
  const deep = afterEt > capacityUm ? afterEt - capacityUm : 0n;
  const soilEnd = afterEt - deep;
  const runoffMl = runoffUm * CELL_AREA_M2 * CELLS;

  return { runoffUm, runoffMl, soilEnd, deep };
}

function elasticity(baseValue, lowValue, highValue, baseOutput, lowOutput, highOutput, deltaBp) {
  if (baseOutput <= 0n || deltaBp <= 0 || lowValue === highValue) return null;
  const denominator = baseOutput * BigInt(deltaBp);
  if (highValue === baseValue && lowValue < baseValue) {
    return (baseOutput - lowOutput) * 100000000n / denominator;
  }
  if (lowValue === baseValue && highValue > baseValue) {
    return (highOutput - baseOutput) * 100000000n / denominator;
  }
  const span = highOutput - lowOutput;
  if (span === 0n) return null;
  return span * 50000000n / denominator;
}

function sameInteger(actual, expected) {
  if (actual === null || expected === null) return actual === expected;
  return BigInt(actual) === BigInt(expected);
}

function verifyFile(file) {
  const text = fs.readFileSync(file, "utf8").replace(/\r\n/g, "\n").trimEnd();
  const lines = text.split("\n");
  if (lines.length < 2) {
    fail(file, 1, "CSV 只有表头或为空");
    return;
  }
  const header = lines[0].split(",");
  checks += 1;
  if (header.join(",") !== HEADER.join(",")) {
    fail(file, 1, `表头不匹配：${header.join(",")}`);
    return;
  }

  const rows = lines.slice(1).map((line, index) => {
    const fields = line.split(",");
    if (fields.length !== HEADER.length) {
      fail(file, index + 2, `列数 ${fields.length} != ${HEADER.length}`);
    }
    const row = { line: index + 2 };
    for (let i = 0; i < HEADER.length; i += 1) row[HEADER[i]] = fields[i];
    return row;
  });

  const groups = new Map();
  for (const row of rows) {
    const key = [row.rain_um, row.coefficient_ppm, row.capacity_um, row.initial_um, row.et_um].join(",");
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(row);
  }

  for (const [key, group] of groups) {
    const [rainText, coefficientText, capacityText, initialText, etText] = key.split(",");
    const rainBase = BigInt(rainText);
    const coefficientBase = BigInt(coefficientText);
    const capacityBase = BigInt(capacityText);
    const initialBase = BigInt(initialText);
    const etBase = BigInt(etText);
    const line = group[0].line;

    checks += 1;
    if (group.length !== PARAMETERS.length) {
      fail(file, line, `基准 ${key} 不是 5 个参数，而是 ${group.length}`);
      continue;
    }
    checks += 1;
    if (group.map((row) => row.parameter).join(",") !== PARAMETERS.join(",")) {
      fail(file, line, `参数顺序不是 ${PARAMETERS.join(",")}`);
      continue;
    }

    const delta = Number(group[0].delta_bp);
    checks += 1;
    if (group.some((row) => Number(row.delta_bp) !== delta)) {
      fail(file, line, "同一基准下的 delta_bp 不一致");
    }
    checks += 1;
    if (initialBase * 11n > capacityBase * 9n) {
      fail(file, line, "基准过湿：initial × 11 > capacity × 9");
      continue;
    }

    const base = hydrologyOutputs(rainBase, coefficientBase, capacityBase, initialBase, etBase);
    check(file, line, "base_runoff_um", parseIntField(group[0].base_runoff_um), base.runoffUm);
    check(file, line, "base_runoff_ml", parseIntField(group[0].base_runoff_ml), base.runoffMl);
    check(file, line, "base_soil_end_um", parseIntField(group[0].base_soil_end_um), base.soilEnd);
    check(file, line, "base_deep_percolation_um",
      parseIntField(group[0].base_deep_percolation_um), base.deep);
    for (const row of group.slice(1)) {
      check(file, row.line, "base_runoff_um（重复列）", parseIntField(row.base_runoff_um), base.runoffUm);
      check(file, row.line, "base_runoff_ml（重复列）", parseIntField(row.base_runoff_ml), base.runoffMl);
      check(file, row.line, "base_soil_end_um（重复列）", parseIntField(row.base_soil_end_um), base.soilEnd);
      check(file, row.line, "base_deep_percolation_um（重复列）",
        parseIntField(row.base_deep_percolation_um), base.deep);
    }

    const bounds = {
      rain: [0n, MAX_UM],
      coefficient: [0n, MAX_PPM],
      capacity: [1n, MAX_UM],
      initial: [0n, capacityBase],
      et: [0n, MAX_UM],
    };
    const baseValues = {
      rain: rainBase,
      coefficient: coefficientBase,
      capacity: capacityBase,
      initial: initialBase,
      et: etBase,
    };

    for (const row of group) {
      const name = row.parameter;
      const [lowBound, highBound] = bounds[name];
      const lowValue = perturb(baseValues[name], 10000 - delta, lowBound, highBound);
      const highValue = perturb(baseValues[name], 10000 + delta, lowBound, highBound);
      check(file, row.line, `${name}.base_value`, parseIntField(row.base_value), baseValues[name]);
      check(file, row.line, `${name}.low_value`, parseIntField(row.low_value), lowValue);
      check(file, row.line, `${name}.high_value`, parseIntField(row.high_value), highValue);

      const low = { ...baseValues, [name]: lowValue };
      const high = { ...baseValues, [name]: highValue };
      const lowOutput = hydrologyOutputs(low.rain, low.coefficient, low.capacity, low.initial, low.et);
      const highOutput = hydrologyOutputs(high.rain, high.coefficient, high.capacity, high.initial, high.et);

      check(file, row.line, `${name}.low_runoff_ml`,
        parseIntField(row.low_runoff_ml), lowOutput.runoffMl);
      check(file, row.line, `${name}.high_runoff_ml`,
        parseIntField(row.high_runoff_ml), highOutput.runoffMl);
      check(file, row.line, `${name}.low_soil_end_um`,
        parseIntField(row.low_soil_end_um), lowOutput.soilEnd);
      check(file, row.line, `${name}.high_soil_end_um`,
        parseIntField(row.high_soil_end_um), highOutput.soilEnd);

      const expectedRunoff = elasticity(
        baseValues[name], lowValue, highValue, base.runoffMl, lowOutput.runoffMl, highOutput.runoffMl, delta,
      );
      const expectedSoil = elasticity(
        baseValues[name], lowValue, highValue, base.soilEnd, lowOutput.soilEnd, highOutput.soilEnd, delta,
      );
      const actualRunoff = parseIntField(row.runoff_elasticity_bp);
      const actualSoil = parseIntField(row.soil_end_elasticity_bp);
      checks += 1;
      if (!sameInteger(actualRunoff, expectedRunoff)) {
        fail(file, row.line, `${name}.runoff_elasticity_bp: 期望 ${expectedRunoff}，实得 ${actualRunoff}`);
      }
      checks += 1;
      if (!sameInteger(actualSoil, expectedSoil)) {
        fail(file, row.line, `${name}.soil_end_elasticity_bp: 期望 ${expectedSoil}，实得 ${actualSoil}`);
      }
    }
  }

  checks += 1;
  if (rows.length !== groups.size * PARAMETERS.length) {
    fail(file, 1, `总行数 ${rows.length} != 基准数 ${groups.size} × 5`);
  }
}

const argumentsList = process.argv.slice(2);
const files = argumentsList.length > 0
  ? argumentsList
  : DEFAULTS.map((name) => path.join(__dirname, name));

for (const file of files) verifyFile(file);

for (const detail of details) console.log(`FAIL ${detail}`);
console.log(`RESULT ${failures === 0 ? "PASS" : "FAIL"} checks=${checks} failures=${failures} files=${files.length}`);
process.exit(failures === 0 ? 0 : 1);
