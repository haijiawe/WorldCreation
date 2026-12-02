// R81 independent check: USDA AH-537 table 13 contour P, interpolation,
// table-domain fallback, and per-parcel area weighting.
// This does not link Rust; it re-derives the same integers from the contract.

const GENERIC = 0;
const CONTOUR = 1;
let checks = 0;
let failures = 0;

function eq(actual, expected, label) {
  checks += 1;
  if (actual !== expected) {
    failures += 1;
    console.error(`FAIL ${label}: got ${actual}, want ${expected}`);
  }
}

function contourP(slopeBp) {
  const s = Math.max(0, slopeBp);
  if (s >= 100 && s <= 299) return 6000;
  if (s >= 300 && s <= 899) return 5000;
  if (s >= 900 && s <= 1299) return 6000;
  if (s >= 1300 && s <= 1699) return 7000;
  if (s >= 1700 && s <= 2099) return 8000;
  if (s >= 2100 && s <= 2599) return 9000;
  return 10000;
}

function generic(improved) {
  return 10000 - Math.max(0, Math.min(10000, improved)) / 2;
}

function withPractice(improved, code, slopeBp) {
  if (code !== CONTOUR) return generic(improved);
  const base = contourP(slopeBp);
  if (base === 10000) return generic(improved); // table-domain fallback
  const reduction = ((10000 - base) * Math.max(0, Math.min(10000, improved))) / 10000;
  return 10000 - Math.floor(reduction);
}

// Table 13 boundaries.
for (const [slope, want] of [
  [-1, 10000], [0, 10000], [99, 10000],
  [100, 6000], [299, 6000],
  [300, 5000], [899, 5000],
  [900, 6000], [1299, 6000],
  [1300, 7000], [1699, 7000],
  [1700, 8000], [2099, 8000],
  [2100, 9000], [2599, 9000],
  [2600, 10000],
]) eq(contourP(slope), want, `contourP(${slope})`);

// Full-improvement table values.
for (const [slope, want] of [[100, 6000], [300, 5000], [900, 6000], [1300, 7000], [1700, 8000], [2100, 9000]]) {
  eq(withPractice(10000, CONTOUR, slope), want, `full contour at ${slope}bp`);
}

// Interpolation from P=1 to the table value.
eq(withPractice(0, CONTOUR, 300), 10000, 'no improvement');
eq(withPractice(5000, CONTOUR, 300), 7500, 'half improvement at 3%');
eq(withPractice(10000, CONTOUR, 300), 5000, 'full improvement at 3%');
eq(withPractice(2500, CONTOUR, 300), 8750, 'quarter improvement at 3%');
eq(withPractice(7500, CONTOUR, 300), 6250, 'three-quarter improvement at 3%');

// Out-of-domain falls back to generic, not P=1.
eq(withPractice(10000, CONTOUR, 99), 5000, 'flat fallback');
eq(withPractice(10000, CONTOUR, 2600), 5000, 'steep fallback');
eq(withPractice(5000, CONTOUR, 99), 7500, 'flat fallback at half');

// Generic is R79 bit-for-bit.
for (const improved of [-1, 0, 1, 2500, 5000, 7500, 10000, 20000]) {
  eq(withPractice(improved, GENERIC, 300), generic(improved), `generic ${improved}`);
}

// Area weighting: 2,500 area contour P=5,000 + 7,500 area generic P=10,000.
const weighted = Math.floor((2500 * 5000 + 7500 * 10000) / 10000);
eq(weighted, 8750, 'area weighted P');

// Unknown code is treated as generic by the math function.
eq(withPractice(10000, 99, 300), 5000, 'unknown code fallback');

if (failures !== 0) {
  console.error(`RESULT FAIL checks=${checks} failures=${failures}`);
  process.exit(1);
}
console.log(`RESULT PASS checks=${checks} failures=0`);
