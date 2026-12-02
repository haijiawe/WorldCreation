// R76 路线证据：从 `worldctl info` 的 terrain 投影复算默认世界的跨区路线。
//
// 这里只验证「地形接线确实改变了至少一条默认跨区路线」，不声称这些路线是现实道路。
// 公式与 `crates/world-sim/src/terrain.rs` / `trade_system::hops_between` 一致：
//   extra = min(2, floor(|Δelevation| / 250))
//   trade = 1 + clamp(manhattan + extra, 1, trade_max_extra_hops=3)
//   logistics = clamp(1 + manhattan + extra, 1, 3)
import { readFileSync } from "node:fs";

const info = JSON.parse(
  readFileSync("jobs/r76-terrain/info-seed1.json", "utf8"),
);
const terrain = info.terrain ?? [];
if (terrain.length !== 7) {
  throw new Error(`expected 7 regions, got ${terrain.length}`);
}

const pairs = [];
for (let i = 0; i < terrain.length; i += 1) {
  for (let k = i + 1; k < terrain.length; k += 1) {
    const a = terrain[i];
    const b = terrain[k];
    const manhattan = Math.abs(a.x - b.x) + Math.abs(a.y - b.y);
    const extra = Math.min(
      2,
      Math.floor(Math.abs(a.elevation_m - b.elevation_m) / 250),
    );
    const tradeFlat = 1 + Math.max(1, Math.min(3, manhattan));
    const tradeTerrain = 1 + Math.max(1, Math.min(3, manhattan + extra));
    const logisticsFlat = Math.max(1, Math.min(3, 1 + manhattan));
    const logisticsTerrain = Math.max(
      1,
      Math.min(3, 1 + manhattan + extra),
    );
    if (extra > 0 && manhattan <= 2) {
      pairs.push({
        from: a.region,
        to: b.region,
        manhattan,
        extra,
        tradeFlat,
        tradeTerrain,
        logisticsFlat,
        logisticsTerrain,
      });
    }
  }
}

const short = pairs.find(
  (p) =>
    p.from === "continental_dry 6" &&
    p.to === "tropical_savanna 4" &&
    p.tradeFlat === 2 &&
    p.tradeTerrain === 4 &&
    p.logisticsFlat === 2 &&
    p.logisticsTerrain === 3,
);
if (!short) {
  throw new Error(
    `expected continental_dry 6 -> tropical_savanna 4 to gain terrain hops; got ${JSON.stringify(pairs)}`,
  );
}

console.log(
  `PASS regions=${terrain.length} short_pairs=${pairs.length} ` +
    `continental_dry->tropical_savanna trade=${short.tradeFlat}->${short.tradeTerrain} ` +
    `logistics=${short.logisticsFlat}->${short.logisticsTerrain}`,
);
for (const pair of pairs) {
  console.log(
    `${pair.from} -> ${pair.to}: manhattan=${pair.manhattan} extra=${pair.extra} ` +
      `trade=${pair.tradeFlat}->${pair.tradeTerrain} logistics=${pair.logisticsFlat}->${pair.logisticsTerrain}`,
  );
}
