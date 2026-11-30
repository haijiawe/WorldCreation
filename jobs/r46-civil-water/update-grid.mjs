// R46 收口：把 docs/15-144-grid-audit.csv 的 S7-E3 从 D1 提到 D2，并回填四列证据。
import fs from 'node:fs';

const path = 'docs/15-144-grid-audit.csv';
const raw = fs.readFileSync(path, 'utf8');
const eol = raw.includes('\r\n') ? '\r\n' : '\n';
const lines = raw.split(/\r?\n/);

const idx = lines.findIndex((l) => l.startsWith('S7-E3,'));
if (idx < 0) throw new Error('S7-E3 行没找到');

const f = lines[idx].split(',');
if (f.length !== 15) throw new Error(`字段数应为 15，实际 ${f.length}`);

f[6] = 'D2';
f[7] = [
  'crates/world-sim/src/civil_water.rs:1',
  'crates/world-sim/src/water.rs:284',
  'crates/world-sim/src/systems/hydrology_system.rs:145',
].join(';');
f[8] = [
  'crates/world-sim/src/civil_water.rs 内嵌 5 单测',
  'crates/world-sim/src/water.rs 内嵌 C/D/T 三条断言与调水账单测',
  'crates/world-sim/src/systems/hydrology_system.rs 内嵌调水接线单测',
].join(';');
f[9] = [
  'jobs/r46-civil-water/info-year1.json',
  'jobs/r46-civil-water/info-1000.txt',
  'jobs/r46-civil-water/events-1000-transfer.txt',
].join(';');
f[10] = 'crates/world-hydro/CALIBRATION.md（产流校准口径不变；调水三参数是 SEEDED 量级参照）';
f[11] = [
  'jobs/r46-civil-water/replay-year1.txt',
  'jobs/r46-civil-water/replay-1000.txt',
].join(';');
f[12] = [
  'R46 已建跨子流域调水 v1：crates/world-sim/src/civil_water.rs 的 UtilityTransfer/TransferPlan/plan_transfers/apply_transfers',
  'WaterNet 追加 transferred_in/out_ml_day、transfer_lost_ml_day 与三者年度累计（schema 33→34），closure_error 新增 T 断言「调出 == 调入 + 路上损失」',
  'hydrology_system 每天 plan→apply→重算缺口→发 water.transfer。口径是只补生活用水缺口、不补贴农业灌溉',
  '真实 28 人一年 8769b6d3（28 alive / treasury 1758）、1000 人 1000 tick 3a61927c（986 alive / 41 活跃病例）且 water.transfer 真实发生（tick 984、oceanic site 1）；两档 replay first_divergence=null',
  '仍缺：三参数是 SEEDED 量级参照不是真实调水工程成本/能耗/水质/输水时间；无跨流域工程实体/建设周期/输水能力上限；只补生活不补农业',
].join('；');
f[13] = 'R47';
f[14] = '2026-11-30';

lines[idx] = f.join(',');
fs.writeFileSync(path, lines.join(eol));

const check = fs.readFileSync(path, 'utf8').split(/\r?\n/).find((l) => l.startsWith('S7-E3,')).split(',');
console.log('fields=' + check.length);
console.log(check.slice(0, 7).join(' | '));
console.log(check[12]);
