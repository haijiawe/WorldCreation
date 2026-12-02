#!/usr/bin/env node
// R82 独立复算：只读 hydroctl 生成的 CSV，不调用 Rust、不读世界状态。
// 用 BigInt 重算 USLE 的整数公式，浮点只用于最后的比值检查。
//
// 用法：
//   node jobs/r82-sensitivity/verify-sensitivity.mjs [csv...]
// 默认复算 sensitivity-all.csv 与三个代表档；每个 CSV 逐行检查。

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));

const HEADER = [
  "climate_code", "texture", "slope_bp", "cover_bp", "practice_code", "practice",
  "improved_bp", "practice_bp", "topsoil_mm_x100", "delta_bp", "profile_fertility_bp",
  "base_loss_x100", "base_fertility_bp", "base_farming_soil_bp",
  "annual_topsoil_loss_mm_x100", "years_to_shallow", "years_to_minimum",
  "parameter", "base_value", "low_value", "high_value", "low_loss_x100",
  "high_loss_x100", "loss_elasticity_bp", "low_fertility_bp", "high_fertility_bp",
  "fertility_elasticity_bp",
];

const DEFAULTS = [
  "sensitivity-all.csv",
  "sensitivity-0.csv",
  "sensitivity-8.csv",
  "sensitivity-13.csv",
];

let checks = 0;
let failures = 0;
const details = [];

function fail(file, line, message) {
  failures += 1;
  details.push(`${file}:${line}: ${message}`);
}

function check(file, line, label, actual, expected, tolerance = 0) {
  checks += 1;
  const delta = Math.abs(Number(actual) - Number(expected));
  if (delta > tolerance) {
    fail(file, line, `${label}: 期望 ${expected}，实得 ${actual}（差 ${delta}）`);
  }
}

function parseIntField(value) {
  if (value === "") return null;
  if (!/^-?\d+$/.test(value)) throw new Error(`不是整数：${value}`);
  return Number(value);
}

function lossFromFactors(R, K, LS, C, P) {
  // 与 Rust 的 annual_loss_from_factors 同式：C/P 先夹到 0…10,000，
  // 再算 product / 1e14（整数向下取整）。
  const covered = Math.min(10000, Math.max(0, C));
  const practice = Math.min(10000, Math.max(0, P));
  const product = BigInt(R) * BigInt(K) * BigInt(LS) * BigInt(covered) * BigInt(practice);
  return Number(product / 100000000000000n);
}

function fertility(profileFertility, loss) {
  const penalty = Math.min(4000, Math.floor(loss / 5));
  return Math.floor((profileFertility * (10000 - penalty)) / 10000);
}

function depthFactor(topsoil) {
  if (topsoil >= 20000) return 10000;
  if (topsoil <= 5000) return 0;
  return Math.floor(((topsoil - 5000) * 10000) / 15000);
}

function elasticity(baseValue, lowValue, highValue, baseOutput, lowOutput, highOutput, deltaBp) {
  if (baseOutput <= 0 || deltaBp <= 0 || lowValue === highValue) return null;
  const denominator = BigInt(baseOutput) * BigInt(deltaBp);
  if (highValue === baseValue && lowValue < baseValue) {
    const span = BigInt(baseOutput) - BigInt(lowOutput);
    return Number((span * 100000000n) / denominator);
  }
  if (lowValue === baseValue && highValue > baseValue) {
    const span = BigInt(highOutput) - BigInt(baseOutput);
    return Number((span * 100000000n) / denominator);
  }
  const span = BigInt(highOutput) - BigInt(lowOutput);
  if (span === 0n) return null;
  return Number((span * 50000000n) / denominator);
}

function yearsToDepth(current, target, annualLoss) {
  if (current <= target) return 0;
  if (annualLoss <= 0) return null;
  return Math.ceil((current - target) / annualLoss);
}

function sameNullableNumber(actual, expected) {
  if (actual === null || expected === null) return actual === expected;
  return actual === expected;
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

  const byClimate = new Map();
  for (const row of rows) {
    const code = parseIntField(row.climate_code);
    if (!byClimate.has(code)) byClimate.set(code, []);
    byClimate.get(code).push(row);
  }

  for (const [code, climateRows] of byClimate) {
    checks += 1;
    if (climateRows.length !== 5) {
      fail(file, climateRows[0].line, `气候 ${code} 不是 5 个参数，而是 ${climateRows.length}`);
      continue;
    }
    const parameters = climateRows.map((row) => row.parameter);
    checks += 1;
    if (parameters.join(",") !== "R,K,LS,C,P") {
      fail(file, climateRows[0].line, `参数顺序不是 R,K,LS,C,P：${parameters.join(",")}`);
    }

    const base = {};
    for (const row of climateRows) {
      base[row.parameter] = parseIntField(row.base_value);
    }
    const missing = ["R", "K", "LS", "C", "P"].filter((name) => !(name in base));
    checks += 1;
    if (missing.length > 0) {
      fail(file, climateRows[0].line, `缺少参数基准值：${missing.join(",")}`);
      continue;
    }

    for (const row of climateRows) {
      const topsoil = parseIntField(row.topsoil_mm_x100);
      const delta = parseIntField(row.delta_bp);
      const profileFertility = parseIntField(row.profile_fertility_bp);
      const baseLoss = parseIntField(row.base_loss_x100);
      const baseFertility = parseIntField(row.base_fertility_bp);
      const baseFarming = parseIntField(row.base_farming_soil_bp);
      const annualLoss = parseIntField(row.annual_topsoil_loss_mm_x100);
      const parameter = row.parameter;

      const baseComputed = lossFromFactors(base.R, base.K, base.LS, base.C, base.P);
      check(file, row.line, "base_loss", baseLoss, baseComputed);

      const low = { ...base, [parameter]: parseIntField(row.low_value) };
      const high = { ...base, [parameter]: parseIntField(row.high_value) };
      const lowComputed = lossFromFactors(low.R, low.K, low.LS, low.C, low.P);
      const highComputed = lossFromFactors(high.R, high.K, high.LS, high.C, high.P);
      check(file, row.line, "low_loss", parseIntField(row.low_loss_x100), lowComputed);
      check(file, row.line, "high_loss", parseIntField(row.high_loss_x100), highComputed);

      const lossElasticity = parseIntField(row.loss_elasticity_bp);
      const expectedLossElasticity = elasticity(
        base[parameter],
        low[parameter],
        high[parameter],
        baseLoss,
        lowComputed,
        highComputed,
        delta,
      );
      checks += 1;
      if (!sameNullableNumber(lossElasticity, expectedLossElasticity)) {
        fail(file, row.line,
          `loss_elasticity: 期望 ${expectedLossElasticity}，实得 ${lossElasticity}`);
      }

      const baseFertilityComputed = fertility(profileFertility, baseLoss);
      const lowFertilityComputed = fertility(profileFertility, lowComputed);
      const highFertilityComputed = fertility(profileFertility, highComputed);
      check(file, row.line, "base_fertility", baseFertility, baseFertilityComputed);
      check(file, row.line, "low_fertility", parseIntField(row.low_fertility_bp), lowFertilityComputed);
      check(file, row.line, "high_fertility", parseIntField(row.high_fertility_bp), highFertilityComputed);

      const fertilityElasticity = parseIntField(row.fertility_elasticity_bp);
      const expectedFertilityElasticity = elasticity(
        base[parameter],
        low[parameter],
        high[parameter],
        baseFertility,
        lowFertilityComputed,
        highFertilityComputed,
        delta,
      );
      checks += 1;
      if (!sameNullableNumber(fertilityElasticity, expectedFertilityElasticity)) {
        fail(file, row.line,
          `fertility_elasticity: 期望 ${expectedFertilityElasticity}，实得 ${fertilityElasticity}`);
      }

      const annualComputed = Math.floor(baseLoss / 13);
      check(file, row.line, "annual_topsoil_loss", annualLoss, annualComputed);
      check(file, row.line, "base_farming_soil", baseFarming,
        Math.floor((baseFertilityComputed * depthFactor(topsoil)) / 10000));

      const yearsShallow = parseIntField(row.years_to_shallow);
      const yearsMinimum = parseIntField(row.years_to_minimum);
      checks += 1;
      if (!sameNullableNumber(yearsShallow, yearsToDepth(topsoil, 20000, annualComputed))) {
        fail(file, row.line, `years_to_shallow: 期望 ${yearsToDepth(topsoil, 20000, annualComputed)}，实得 ${yearsShallow}`);
      }
      checks += 1;
      if (!sameNullableNumber(yearsMinimum, yearsToDepth(topsoil, 5000, annualComputed))) {
        fail(file, row.line, `years_to_minimum: 期望 ${yearsToDepth(topsoil, 5000, annualComputed)}，实得 ${yearsMinimum}`);
      }
    }
  }

  checks += 1;
  if (rows.length !== byClimate.size * 5) {
    fail(file, 1, `总行数 ${rows.length} != 气候数 ${byClimate.size} × 5`);
  }
}

const fileArguments = process.argv.slice(2);
const files = fileArguments.length > 0
  ? fileArguments
  : DEFAULTS.map((name) => path.join(__dirname, name));

for (const file of files) {
  verifyFile(file);
}

if (details.length > 0) {
  for (const detail of details) console.log(`FAIL ${detail}`);
}
console.log(`RESULT ${failures === 0 ? "PASS" : "FAIL"} checks=${checks} failures=${failures} files=${files.length}`);
process.exit(failures === 0 ? 0 : 1);
