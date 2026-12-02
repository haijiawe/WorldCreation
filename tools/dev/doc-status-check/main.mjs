import fs from 'node:fs';
import path from 'node:path';

const root = process.cwd();
const status = JSON.parse(fs.readFileSync(path.join(root, 'docs/status.json'), 'utf8'));
const fmt = n => String(n).replace(/\B(?=(\d{3})+(?!\d))/g, ',');
const norm = s => s.replace(/\s+/g, '').replace(/[`*]/g, '').replace(/，/g, ',').replace(/／/g, '/');

// 源码是真源：文档里的计数不能只和 status.json 互相抄，必须和实际注册表对账。
const libSource = fs.readFileSync(path.join(root, 'apps/studio/src-tauri/src/lib.rs'), 'utf8');
const handler = libSource.match(/generate_handler!\[([\s\S]*?)\]\)/);
const actualIpc = handler
  ? handler[1].split(',').map(s => s.trim()).filter(Boolean).length
  : -1;
const systemsSource = fs.readFileSync(path.join(root, 'crates/world-sim/src/systems/mod.rs'), 'utf8');
const meta = systemsSource.match(/pub const ALL_META: \[SystemMetaDescriptor; (\d+)\]/);
const actualSystems = meta ? Number(meta[1]) : -1;

const tests = `${status.tests.sections}段/${fmt(status.tests.passed)}passed`;
const population = `${status.test_population.seconds}秒/${status.test_population.passed}passed`;
const grid = `D1${status.grid.d1}/D2${status.grid.d2}/D3${status.grid.d3}/N/A${status.grid.na}`;

const expected = {
  members: t => t.includes(`${status.workspace_members}个workspace成员`) || t.includes(`${status.workspace_members}个成员`),
  crates: t => t.includes(`${status.product_crates}个产品crate`) || t.includes(`${status.product_crates}个crate`),
  systems: t => t.includes(`${status.shipped_systems}个出货系统`) || t.includes(`${status.shipped_systems}个系统`),
  schema: t => t.includes(`SchemaVersion${status.schema_version}`),
  generator: t => t.includes(`GeneratorVersion${status.generator_version}`),
  tests: t => t.includes(tests),
  population: t => t.includes(population),
  grid: t => t.includes(grid),
  conflicts: t => t.includes(`${status.registry_conflicts}条`),
  ipc: t => t.includes(`${status.tauri_ipc}条Tauri`) || t.includes(`TauriIPC${status.tauri_ipc}条`) || t.includes(`IPC${status.tauri_ipc}条`) || t.includes(`${status.tauri_ipc}条已注册IPC`),
  caps: t => t.includes(`CAP${status.caps}条`) || t.includes(`CAP总数${status.caps}`) || t.includes(`${status.caps}条CAP`),
};

const files = {
  'README.md': ['members', 'systems', 'tests', 'population', 'grid', 'conflicts', 'ipc'],
  'AGENTS.md': ['crates', 'systems', 'schema', 'tests', 'population', 'grid', 'conflicts', 'ipc', 'caps'],
  'HANDOVER.md': ['crates', 'systems', 'schema', 'tests', 'population', 'grid', 'conflicts', 'ipc', 'caps'],
  'docs/01-architecture.md': ['members', 'crates', 'systems', 'schema', 'generator'],
  'docs/07-studio-ui-and-projection.md': ['ipc'],
  'docs/14-execution-spec-v2.md': ['crates', 'systems', 'schema', 'tests'],
  'docs/16-remaining-work-queue.md': ['systems', 'tests', 'population', 'grid', 'caps'],
  'docs/20-current-implementation-map.md': ['ipc', 'systems', 'caps', 'grid'],
};

const forbidden = {
  'README.md': ['24个成员', '47个出货系统', '887条', '四十二条已注册IPC', '42条Tauri', '43条Tauri', '四十三条已注册IPC', '四面板', '18个冻结', 'R0–R18批次', '12字段WorldState'],
  'docs/07-studio-ui-and-projection.md': ['42条Tauri', '四十二条', '43条Tauri', '四十三条'],
  'docs/20-current-implementation-map.md': ['43条Tauri', '四十三条', '48个出货系统'],
  'docs/01-architecture.md': ['24个成员', '47个出货系统'],
  'docs/14-execution-spec-v2.md': ['47个出货系统'],
};

const failures = [];
let checks = 0;
for (const [file, keys] of Object.entries(files)) {
  const text = norm(fs.readFileSync(path.join(root, file), 'utf8'));
  for (const key of keys) {
    checks++;
    if (!expected[key](text)) failures.push(`${file}: missing ${key}`);
  }
}
for (const [file, patterns] of Object.entries(forbidden)) {
  const text = norm(fs.readFileSync(path.join(root, file), 'utf8'));
  for (const pattern of patterns) {
    checks++;
    if (text.includes(pattern)) failures.push(`${file}: stale "${pattern}"`);
  }
}

// status.json 也不能和源码脱节：把两个最容易漂的计数直接对账。
checks++;
if (actualIpc !== status.tauri_ipc) {
  failures.push(`docs/status.json: tauri_ipc=${status.tauri_ipc}, generate_handler=${actualIpc}`);
}
checks++;
if (actualSystems !== status.shipped_systems) {
  failures.push(`docs/status.json: shipped_systems=${status.shipped_systems}, ALL_META=${actualSystems}`);
}

if (failures.length) {
  console.error(`check-doc-status: FAIL (${failures.length}/${checks})`);
  for (const f of failures) console.error(`- ${f}`);
  process.exit(1);
}
console.log(`check-doc-status: PASS (${checks} checks across ${Object.keys(files).length} files; baseline ${status.baseline}, updated ${status.updated})`);