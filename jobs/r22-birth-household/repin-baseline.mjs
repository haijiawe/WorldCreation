// R22 人口六臂基线重钉：只改 state_hash 与说明，不改任何带宽。
// 先逐字段核对 alive/births/deaths/地点/逐地点死亡/运输，再替换哈希。
import fs from 'node:fs';

const baselinePath = 'tests/population/baseline.json';
const logPath = 'jobs/r22-birth-household/test-population.txt';
const raw = fs.readFileSync(baselinePath, 'utf8');
const baseline = JSON.parse(raw);
const log = fs.readFileSync(logPath, 'utf8');

const arms = {};
for (const line of log.split(/\r?\n/)) {
  const match = line.match(
    /(trade_off|trade_on|movement_on|world_live|forage_only|nature_live)\/run1: alive=(\d+) births=(\d+) deaths=(\d+) identity="[^"]*" tick=(\d+) locations=(\d+) state_hash=([0-9a-f]{64}) deaths_by_location=(\{.*\}) transport=(\d+)\/(\d+)\/(\d+)\/(\d+)/,
  );
  if (!match) continue;
  arms[match[1]] = {
    alive: Number(match[2]),
    births: Number(match[3]),
    deaths: Number(match[4]),
    tick: Number(match[5]),
    locations: Number(match[6]),
    state_hash: match[7],
    deaths_by_location: JSON.parse(match[8]),
    transport: {
      shipped: Number(match[9]),
      delivered: Number(match[10]),
      burned: Number(match[11]),
      levy: Number(match[12]),
    },
  };
}

if (Object.keys(arms).length !== 6) throw new Error(`expected 6 arms, got ${Object.keys(arms).length}`);

const reasons = [];
for (const [name, measured] of Object.entries(arms)) {
  const recorded = baseline.arms[name];
  if (!recorded) throw new Error(`baseline has no arm ${name}`);
  for (const key of ['alive', 'births', 'deaths', 'tick', 'locations']) {
    if (measured[key] !== recorded[key]) throw new Error(`${name}.${key}: ${recorded[key]} -> ${measured[key]}`);
  }
  const recordedLocations = recorded.deaths_by_location;
  const measuredLocations = measured.deaths_by_location;
  const locationKeys = [...new Set([...Object.keys(recordedLocations), ...Object.keys(measuredLocations)])].sort();
  if (locationKeys.some((key) => recordedLocations[key] !== measuredLocations[key])) {
    throw new Error(`${name}.deaths_by_location changed`);
  }
  for (const key of ['shipped', 'delivered', 'burned', 'levy']) {
    if (recorded.transport[key] !== measured.transport[key]) {
      throw new Error(`${name}.transport.${key} changed: ${recorded.transport[key]} -> ${measured.transport[key]}`);
    }
  }
  reasons.push(`${name}: hash ${recorded.state_hash.slice(0, 8)} -> ${measured.state_hash.slice(0, 8)}`);
}

let next = raw;
for (const [name, measured] of Object.entries(arms)) {
  const oldHash = baseline.arms[name].state_hash;
  if (next.split(oldHash).length !== 2) throw new Error(`${name} hash not unique: ${oldHash}`);
  next = next.replace(oldHash, measured.state_hash);
}

const note =
  '\n\nR22（2026-11-29，出生户）：`BirthRecord` 末尾追加 `household_id`，`SchemaVersion` 26 → 27。六臂仍是 1,000 beings / 1,000 ticks；census 路径不经过 `materialise`，`Society.births` 为空，所以 alive/births/deaths、逐地点死亡、逐市场 GRAIN 与运输四项逐位未变，六条 `state_hash` 仅因 schema 27 换新。默认年的出生户另由 `app-api` 物化测试与真实 `worldctl` 快照审计守住。**没有一条 band 被放宽或收紧**。';
const oldReason = JSON.stringify(baseline.reason);
if (next.split(oldReason).length !== 2) throw new Error('reason string not unique');
next = next.replace(oldReason, JSON.stringify(baseline.reason + note));

const oldMeasured = JSON.stringify(baseline.measured_from);
if (next.split(oldMeasured).length !== 2) throw new Error('measured_from string not unique');
next = next.replace(
  oldMeasured,
  JSON.stringify(
    baseline.measured_from +
      '\nR22 的六臂由同一个 `worldctl::census::run` 在同一 build 上重测，原始输出在 `jobs/r22-birth-household/test-population.txt`，重钉脚本是 `jobs/r22-birth-household/repin-baseline.mjs`。',
  ),
);

next = next.replace('"job": "r19-birth-fate"', '"job": "r22-birth-household"');
fs.writeFileSync(baselinePath, next);

console.log(reasons.join('\n'));
console.log('re-pinned hash-only; all counters, deaths_by_location and transport matched the committed baseline');
