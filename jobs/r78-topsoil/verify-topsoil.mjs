// R78 表层土数学的独立复核（只读，不链接 Rust）。
// 用法：node jobs/r78-topsoil/verify-topsoil.mjs
const INITIAL = 30_000;
const SHALLOW = 20_000;
const MIN = 5_000;
const BULK = 13;

let pass = 0;
let fail = 0;
function check(id, ok, detail) {
  console.log(`[${ok ? "PASS" : "FAIL"}] ${id} ${detail}`);
  ok ? pass++ : fail++;
}

// 1. 厚度 → 折产因子
function factor(depth) {
  if (depth >= SHALLOW) return 10_000;
  if (depth <= MIN) return 0;
  return Math.trunc(((depth - MIN) * 10_000) / (SHALLOW - MIN));
}
const shape = [
  [30_000, 10_000],
  [20_000, 10_000],
  [12_500, 5_000],
  [5_000, 0],
  [0, 0],
];
for (const [depth, want] of shape) {
  const got = factor(depth);
  check(`shape-${depth}`, got === want, `深度 ${depth} → ${got} bp（应为 ${want}）`);
}

// 2. 厚度与累计侵蚀互逆：lost = (initial - depth) * bulk
for (const depth of [30_000, 29_891, 27_150, 12_900, 5_000, 0]) {
  const lost = (INITIAL - depth) * BULK;
  const recovered = INITIAL - Math.trunc(lost / BULK);
  check(`inverse-${depth}`, recovered === depth, `深度 ${depth} → 累计 ${lost} → 回算 ${recovered}`);
}

// 3. USLE 年侵蚀 → 年厚度损失（整数除法与 Rust 一致：截断）
const annual = {
  mediterranean: 1_418,
  tropical_monsoon: 6_721,
  tropical_rainforest: 7_418,
  tropical_savanna: 1_294,
};
for (const [name, a] of Object.entries(annual)) {
  const loss = Math.trunc(a / BULK);
  check(`loss-${name}`, Number.isInteger(loss) && loss >= 0, `A=${a} → ${loss} mm_x100/年（${(loss / 100).toFixed(2)} mm/年）`);
}
const rainforest30 = INITIAL - Math.trunc(annual.tropical_rainforest / BULK) * 30;
check(
  "rainforest-30y",
  rainforest30 === 12_900 && factor(rainforest30) === 5_266,
  `雨林 30 年：${rainforest30} mm_x100，因子 ${factor(rainforest30)} bp`,
);

// 4. 地力合成：R77 地力 × 厚度因子 / 10_000
function farming(base, depth) {
  return Math.trunc((base * factor(depth)) / 10_000);
}
check("farming-300", farming(6_387, 30_000) === 6_387, `雨林 300 mm → ${farming(6_387, 30_000)} bp`);
check("farming-129", farming(6_387, 12_900) === 3_363, `雨林 129 mm → ${farming(6_387, 12_900)} bp`);
check(
  "monotone",
  farming(6_387, 30_000) >= farming(6_387, 20_000) &&
    farming(6_387, 20_000) > farming(6_387, 12_900) &&
    farming(6_387, 12_900) > farming(6_387, 5_000) &&
    farming(6_387, 5_000) === 0,
  "同一地力下薄土不会更高产，50 mm 归零",
);

console.log(`\n${fail === 0 ? "RESULT PASS" : "RESULT FAIL"} checks=${pass + fail} pass=${pass} fail=${fail}`);
process.exit(fail === 0 ? 0 : 1);
