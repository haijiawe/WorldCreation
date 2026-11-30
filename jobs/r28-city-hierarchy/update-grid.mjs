#!/usr/bin/env node
// 更新 docs/15-144-grid-audit.csv 的 S6-E1/S7-E1 两行（R28 城市层级证据）。
// 用法：node jobs/r28-city-hierarchy/update-grid.mjs
// 解析器按 RFC 4180 处理引号与逗号，写回时统一 CRLF/LF 沿用原文件。

import { readFileSync, writeFileSync } from 'node:fs';

const path = 'docs/15-144-grid-audit.csv';

function parseCsv(text) {
  const rows = [];
  let row = [];
  let field = '';
  let quoted = false;
  for (let i = 0; i < text.length; i += 1) {
    const char = text[i];
    if (quoted) {
      if (char === '"') {
        if (text[i + 1] === '"') {
          field += '"';
          i += 1;
        } else {
          quoted = false;
        }
      } else {
        field += char;
      }
      continue;
    }
    if (char === '"') {
      quoted = true;
    } else if (char === ',') {
      row.push(field);
      field = '';
    } else if (char === '\n') {
      row.push(field.replace(/\r$/, ''));
      rows.push(row);
      row = [];
      field = '';
    } else {
      field += char;
    }
  }
  if (field.length > 0 || row.length > 0) {
    row.push(field.replace(/\r$/, ''));
    rows.push(row);
  }
  return rows;
}

function quote(value) {
  if (/[",\n\r]/.test(value)) {
    return `"${value.replaceAll('"', '""')}"`;
  }
  return value;
}

const text = readFileSync(path, 'utf8');
const eol = text.includes('\r\n') ? '\r\n' : '\n';
const rows = parseCsv(text);
const header = rows[0];
if (header.length !== 15 || header[0] !== 'cell_id') {
  throw new Error(`unexpected header: ${header.join(',')}`);
}

const code = [
  'crates/world-sim/src/state.rs:318',
  'crates/world-sim/src/state.rs:378',
  'crates/world-sim/src/geo.rs:32',
  'crates/app-api/src/materialise.rs:488',
  'crates/app-api/src/state_view/geography.rs:26',
].join(';');

const tests = [
  'crates/world-sim/src/geo.rs:59 内嵌单测',
  'crates/app-api/src/materialise.rs:1603 内嵌单测',
  'crates/app-api/tests/state_view.rs:361 cities_are_real_entities_and_locations_echo_their_city',
].join(';');

const data = 'crates/world-sim/src/geo.rs:26 15 个气候代表城市（整数微度，明确不是世界坐标）';
const replay = 'jobs/r28-city-hierarchy/replay-28-year1.txt;jobs/r28-city-hierarchy/replay-1000.txt';

const gap = [
  'R28 已补 Region→City→Location 三级：Physical.cities、schema 30、默认 7 城/14 地点、投影 CityRow 与 Studio 城市表、两档回放无分叉',
  '仍未解决真实地理：elevation_m 与 heightmap 在 crates 里零命中，跨区域路程仍是曼哈顿距离加一跳（crates/world-sim/src/systems/logistics_system.rs:392）',
  '城市无边界、政府、独立财政、人口普查、建城/拆城/迁城与真实经纬度；现实参照只是 15 个气候代表城市，不是世界坐标',
].join('。') + '。';

let changed = 0;
for (const row of rows) {
  if (row[0] !== 'S6-E1' && row[0] !== 'S7-E1') {
    continue;
  }
  if (row.length !== 15) {
    throw new Error(`${row[0]}: expected 15 fields, got ${row.length}`);
  }
  row[6] = 'D2';
  row[7] = code;
  row[8] = tests;
  row[9] = data;
  row[10] = 'none';
  row[11] = replay;
  row[12] = gap;
  row[13] = '后续';
  row[14] = '2026-11-29';
  changed += 1;
}

if (changed !== 2) {
  throw new Error(`expected to update 2 rows, updated ${changed}`);
}

writeFileSync(path, rows.map((row) => row.map(quote).join(',')).join(eol) + eol, 'utf8');
console.log(`updated ${changed} rows in ${path}`);
