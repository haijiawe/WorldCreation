#!/usr/bin/env node
// R84 生态生产者链的独立复算：只用 CSV 与 BigInt，不调用 Rust。
//
// 复算内容：
//   base_capacity = food*2 -> *output/10000 -> *coefficient/10000
//   growth = headroom*growth_bp/10000，至少 1 克，且不超过 headroom
//   参数界上扰动与两条弹性（含单边）
//
// 用法：node verify-ecology.mjs [csv...]
// 默认四份：默认点、退化点、饱和点、零值边界。

import { readFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const DEFAULT_FILES = [
  "ecology-default.csv",
  "ecology-degraded.csv",
  "ecology-saturated.csv",
  "ecology-barren.csv",
];
const HEADER = [
  "food_capacity_g",
  "output_bp",
  "maturity_bp",
  "growth_bp",
  "standing_crop_g",
  "delta_bp",
  "base_capacity_g",
  "base_growth_g",
  "parameter",
  "base_value",
  "low_value",
  "high_value",
  "low_capacity_g",
  "high_capacity_g",
  "capacity_elasticity_bp",
  "low_growth_g",
  "high_growth_g",
  "growth_elasticity_bp",
];
const PARAMETERS = ["food_capacity", "output", "maturity", "growth", "standing_crop"];
const MAX_CAPACITY_G = 1_000_000_000n;

const files = process.argv.slice(2).length > 0 ? process.argv.slice(2) : DEFAULT_FILES.map((name) => join(HERE, name));
let checks = 0;
let failures = 0;

function fail(file, row, message) {
  failures += 1;
  console.error(`FAIL ${basename(file)} row=${row}: ${message}`);
}

function expect(file, row, actual, expected, label) {
  checks += 1;
  const left = typeof actual === "bigint" ? actual.toString() : String(actual);
  const right = typeof expected === "bigint" ? expected.toString() : String(expected);
  if (left !== right) fail(file, row, `${label}: got ${left}, want ${right}`);
}

function parseInteger(text, file, row, label) {
  if (!/^-?\d+$/.test(text)) {
    fail(file, row, `${label} is not an integer: ${text}`);
    return 0n;
  }
  return BigInt(text);
}

// 与 Rust `scale_grams` 相同：i128 乘法后整数除法，向零截断。
function scale(value, numerator, denominator = 10_000n) {
  if (denominator <= 0n) return 0n;
  return (value * numerator) / denominator;
}

function coefficient(maturity) {
  const clamped = maturity < 0n ? 0n : maturity > 10_000n ? 10_000n : maturity;
  return 2_000n + (8_000n * clamped) / 10_000n;
}

function capacity(food, output, maturity) {
  const base = food * 2n;
  const afterOutput = scale(base, output);
  return scale(afterOutput, coefficient(maturity));
}

function growth(standing, cap, growthBp) {
  if (standing >= cap || growthBp <= 0n) return 0n;
  const headroom = cap - standing;
  const raw = scale(headroom, growthBp);
  return raw < 1n ? 1n : raw > headroom ? headroom : raw;
}

function clamp(value, low, high) {
  return value < low ? low : value > high ? high : value;
}

function perturb(base, delta, lowBound, highBound) {
  const low = clamp((base * (10_000n - delta)) / 10_000n, lowBound, highBound);
  const high = clamp((base * (10_000n + delta)) / 10_000n, lowBound, highBound);
  return [low, high];
}

// 与 world-hydro::sensitivity::elasticity_bp 相同，返回 BigInt 或 null。
function elasticity(baseValue, lowValue, highValue, baseOutput, lowOutput, highOutput, delta) {
  if (baseOutput <= 0n || delta <= 0n || lowValue === highValue) return null;
  if (highValue === baseValue && lowValue < baseValue) {
    const span = baseOutput - lowOutput;
    return (span * 100_000_000n) / (baseOutput * delta);
  }
  if (lowValue === baseValue && highValue > baseValue) {
    const span = highOutput - baseOutput;
    return (span * 100_000_000n) / (baseOutput * delta);
  }
  const span = highOutput - lowOutput;
  if (span === 0n) return null;
  return (span * 50_000_000n) / (baseOutput * delta);
}

function readRows(file) {
  const text = readFileSync(file, "utf8").replace(/\r\n/g, "\n").trimEnd();
  const lines = text.split("\n");
  return lines.map((line) => line.split(","));
}

function verifyFile(file) {
  let rows;
  try {
    rows = readRows(file);
  } catch (error) {
    fail(file, 0, `cannot read: ${error.message}`);
    return;
  }
  if (rows.length !== 6) {
    fail(file, 0, `expected header + 5 rows, got ${rows.length} lines`);
    return;
  }

  const header = rows[0];
  expect(file, 0, header.length, HEADER.length, "header column count");
  for (let i = 0; i < HEADER.length; i += 1) {
    expect(file, 0, header[i], HEADER[i], `header[${i}]`);
  }

  const base = {
    food: parseInteger(rows[1][0], file, 1, "food_capacity_g"),
    output: parseInteger(rows[1][1], file, 1, "output_bp"),
    maturity: parseInteger(rows[1][2], file, 1, "maturity_bp"),
    growthBp: parseInteger(rows[1][3], file, 1, "growth_bp"),
    standing: parseInteger(rows[1][4], file, 1, "standing_crop_g"),
    delta: parseInteger(rows[1][5], file, 1, "delta_bp"),
  };
  const baseCapacity = capacity(base.food, base.output, base.maturity);
  const baseGrowth = growth(base.standing, baseCapacity, base.growthBp);

  const bounds = [
    [0n, MAX_CAPACITY_G],
    [0n, 10_000n],
    [0n, 10_000n],
    [0n, 10_000n],
    [0n, MAX_CAPACITY_G],
  ];

  for (let rowIndex = 0; rowIndex < 5; rowIndex += 1) {
    const row = rows[rowIndex + 1];
    const line = rowIndex + 1;
    expect(file, line, row.length, HEADER.length, "column count");
    const parameter = row[8];
    expect(file, line, parameter, PARAMETERS[rowIndex], "parameter order");

    const values = [
      parseInteger(row[0], file, line, "row food_capacity_g"),
      parseInteger(row[1], file, line, "row output_bp"),
      parseInteger(row[2], file, line, "row maturity_bp"),
      parseInteger(row[3], file, line, "row growth_bp"),
      parseInteger(row[4], file, line, "row standing_crop_g"),
    ];
    const delta = parseInteger(row[5], file, line, "row delta_bp");
    expect(file, line, delta, base.delta, "delta matches report");
    expect(file, line, parseInteger(row[6], file, line, "base_capacity_g"), baseCapacity, "base capacity");
    expect(file, line, parseInteger(row[7], file, line, "base_growth_g"), baseGrowth, "base growth");
    expect(file, line, parseInteger(row[9], file, line, "base_value"), values[rowIndex], "base value");
    expect(file, line, values[0], base.food, "food matches report");
    expect(file, line, values[1], base.output, "output matches report");
    expect(file, line, values[2], base.maturity, "maturity matches report");
    expect(file, line, values[3], base.growthBp, "growth matches report");
    expect(file, line, values[4], base.standing, "standing matches report");

    const [lowValue, highValue] = perturb(values[rowIndex], delta, ...bounds[rowIndex]);
    expect(file, line, parseInteger(row[10], file, line, "low_value"), lowValue, "low value");
    expect(file, line, parseInteger(row[11], file, line, "high_value"), highValue, "high value");

    const lowValues = values.slice();
    lowValues[rowIndex] = lowValue;
    const highValues = values.slice();
    highValues[rowIndex] = highValue;
    const lowCapacity = capacity(lowValues[0], lowValues[1], lowValues[2]);
    const highCapacity = capacity(highValues[0], highValues[1], highValues[2]);
    const lowGrowth = growth(lowValues[4], lowCapacity, lowValues[3]);
    const highGrowth = growth(highValues[4], highCapacity, highValues[3]);

    expect(file, line, parseInteger(row[12], file, line, "low_capacity_g"), lowCapacity, "low capacity");
    expect(file, line, parseInteger(row[13], file, line, "high_capacity_g"), highCapacity, "high capacity");
    expect(file, line, parseInteger(row[15], file, line, "low_growth_g"), lowGrowth, "low growth");
    expect(file, line, parseInteger(row[16], file, line, "high_growth_g"), highGrowth, "high growth");

    const capacityElasticity = elasticity(
      values[rowIndex],
      lowValue,
      highValue,
      baseCapacity,
      lowCapacity,
      highCapacity,
      delta,
    );
    const growthElasticity = elasticity(
      values[rowIndex],
      lowValue,
      highValue,
      baseGrowth,
      lowGrowth,
      highGrowth,
      delta,
    );
    const expectedCapacity = capacityElasticity === null ? "" : capacityElasticity.toString();
    const expectedGrowth = growthElasticity === null ? "" : growthElasticity.toString();
    expect(file, line, row[14], expectedCapacity, "capacity elasticity");
    expect(file, line, row[17], expectedGrowth, "growth elasticity");
  }
}

for (const file of files) verifyFile(file);

console.log(`RESULT ${failures === 0 ? "PASS" : "FAIL"} checks=${checks} failures=${failures} files=${files.length}`);
process.exitCode = failures === 0 ? 0 : 1;
