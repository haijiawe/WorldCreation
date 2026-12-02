// R79 水土保持 v1 的独立数学复核：不链接 Rust，按契约 §3 重算。
// 读数是 worldctl info.soil 的雨林区（profile 0，slope_bp=17，LS=1,550）。
const checks = [];
function check(name, actual, expected) {
  const ok = actual === expected;
  checks.push({ name, actual, expected, ok });
  if (!ok) console.error(`FAIL ${name}: ${actual} != ${expected}`);
}

const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
const pBp = (improved) => 10_000 - Math.trunc(clamp(improved, 0, 10_000) / 2);

// 1. P 因子映射与夹取
check("P(0)", pBp(0), 10_000);
check("P(2500)", pBp(2_500), 8_750);
check("P(5000)", pBp(5_000), 7_500);
check("P(10000)", pBp(10_000), 5_000);
check("P(-1) clamps", pBp(-1), 10_000);
check("P(20000) clamps", pBp(20_000), 5_000);

// 2. 区域耕地面积加权改良度
const weighted = (parcels) => {
  let sum = 0n;
  let area = 0n;
  for (const p of parcels) {
    if (p.kind !== "arable") continue;
    const a = BigInt(Math.max(0, p.area_bp));
    sum += a * BigInt(clamp(p.improved_bp, 0, 10_000));
    area += a;
  }
  return area <= 0n ? 0 : Number(sum / area);
};
check("weighted 1:1", weighted([
  { kind: "arable", area_bp: 10_000, improved_bp: 10_000 },
  { kind: "arable", area_bp: 10_000, improved_bp: 0 },
]), 5_000);
check("weighted 2500:7500", weighted([
  { kind: "arable", area_bp: 2_500, improved_bp: 10_000 },
  { kind: "arable", area_bp: 7_500, improved_bp: 0 },
]), 2_500);
check("non-arable ignored", weighted([
  { kind: "arable", area_bp: 10_000, improved_bp: 0 },
  { kind: "pasture", area_bp: 10_000, improved_bp: 10_000 },
]), 0);
check("zero area", weighted([{ kind: "arable", area_bp: 0, improved_bp: 10_000 }]), 0);

// 3. USLE：R(2400) 插值 → 13,294；K=1,800；LS=1,550；C=0.20。
//    产品 × P / 1e14，整数向下取整（与 Rust 的 i128 除法同号）。
const R = 10_073n + (14_100n - 10_073n) * 400n / 500n; // 2000→2500 mm 段
check("R(2400)", Number(R), 13_294);
const product = R * 1_800n * 1_550n * 2_000n;
const annual = (practiceBp) => Number(product * BigInt(practiceBp) / 100_000_000_000_000n);
check("A(P=1)", annual(10_000), 7_418);
check("A(P=0.75)", annual(7_500), 5_563);
check("A(P=0.50)", annual(5_000), 3_709);

// 4. 表土：1 mm = 13 t/ha；300 mm 初始
const mmLoss = (a) => Math.trunc(a / 13);
check("mm(P=1)", mmLoss(7_418), 570);
check("mm(P=0.50)", mmLoss(3_709), 285);
check("depth default", 30_000 - mmLoss(7_418), 29_430);
check("depth improved", 30_000 - mmLoss(3_709), 29_715);

// 5. 地力：penalty=min(4000, A/5)，base=7,500；300 mm 以上不折厚度
const fertility = (a, base = 7_500) => {
  const penalty = Math.min(4_000, Math.trunc(a / 5));
  return Math.trunc(base * (10_000 - penalty) / 10_000);
};
check("fertility(P=1)", fertility(7_418), 6_387);
check("fertility(P=0.50)", fertility(3_709), 6_944);
check("depth factor >=200mm", 29_715 >= 20_000 ? 10_000 : -1, 10_000);

const failed = checks.filter((c) => !c.ok);
for (const c of checks) console.log(`${c.ok ? "PASS" : "FAIL"} ${c.name}: ${c.actual}`);
console.log(`RESULT ${failed.length === 0 ? "PASS" : "FAIL"} checks=${checks.length} pass=${checks.length - failed.length} fail=${failed.length}`);
process.exit(failed.length === 0 ? 0 : 1);
