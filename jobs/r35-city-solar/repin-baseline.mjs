import fs from 'node:fs';

const path = 'tests/population/baseline.json';
const baseline = JSON.parse(fs.readFileSync(path, 'utf8'));

const hashes = {
  trade_off: '968d8fc4256b8356d4aa05a9a30ae343cec0bb7d3ea6cce5c9df3aef877807c7',
  trade_on: 'e0b9ee69cfad8cedf60cd67e8f69319a61100a6bc30a1730cd248e13d8531e40',
  movement_on: 'f465d32f407519f9e606dd61614250cbe741e6e3896c133fcf5443dc15e9d5ab',
  world_live: 'c3a765278ae1800190e18ef4cb06c89e0fb80cd95b41e3b068d9cb9c5b6d9a62',
  forage_only: 'fa0ebe8557dba61078a440d1fc84f3bb9d1a262fef1a1d01c9ba4993d9af1363',
  nature_live: '43babede685faf00731b5de86d475076ade3a8094d692cce16693d08d9f03a8e',
};

for (const [arm, hash] of Object.entries(hashes)) {
  const before = baseline.arms[arm].state_hash;
  baseline.arms[arm].state_hash = hash;
  console.log(`${arm}: ${before.slice(0, 8)}… -> ${hash.slice(0, 8)}…`);
}

baseline.extended_by +=
  '\nR35 的六臂由同一个 `worldctl::census::run` 在同一 build 上重测，原始输出在 `jobs/r35-city-solar/test-population.txt`，重钉脚本是 `jobs/r35-city-solar/repin-baseline.mjs`。`CityReference` 末尾追加 `utc_offset_minutes`（schema 31→32），计数逐位不变（trade_off 746/0/254，其余 988/0/12），只有六条 `state_hash` 换新。';

fs.writeFileSync(path, `${JSON.stringify(baseline, null, 2)}\n`);
console.log('baseline.json updated');
