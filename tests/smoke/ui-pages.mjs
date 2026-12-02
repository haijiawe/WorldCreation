// 逐页 UI 点击回归：通过 WebView2 的 CDP 端口操作真实窗口。
//
// 这里刻意不引入 Playwright：Node 26 自带 WebSocket，CDP 的
// Runtime.evaluate / Page.captureScreenshot 足够完成「点导航 → 等页面根节点
// → 读顶栏文字 → 截图」这条链路，而且不会额外下载浏览器。
//
// 用法：node tests/smoke/ui-pages.mjs --port 9333 --out .tmp/ui-pages

import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

function arg(name, fallback) {
  const index = process.argv.indexOf(`--${name}`);
  return index >= 0 && index + 1 < process.argv.length ? process.argv[index + 1] : fallback;
}

const port = Number(arg('port', '9333'));
const outDir = arg('out', '.tmp/ui-pages');
const timeoutMs = Number(arg('timeout', '30000'));
const worldName = arg('world-name', 'UI Regression');

mkdirSync(outDir, { recursive: true });

const navPages = [
  { testId: 'nav-world', pageTestId: 'studio-world', label: '世界', slug: 'world' },
  { testId: 'nav-content', pageTestId: 'content-page', label: '内容包', slug: 'content' },
  { testId: 'nav-media', pageTestId: 'media-page', label: '媒体', slug: 'media' },
  { testId: 'nav-universe', pageTestId: 'studio-universe', label: '星图', slug: 'universe' },
  { testId: 'nav-approvals', pageTestId: 'approvals-page', label: '审批队列', slug: 'approvals' },
  { testId: 'nav-app-info', pageTestId: 'app-info', label: '应用信息', slug: 'app-info' },
];

const worldSections = [
  { id: 'pulse', label: '此刻', ready: `document.querySelector('[data-testid="world-pulse-verdict-line"]')?.innerText.trim().length > 0` },
  { id: 'map', label: '地图', ready: `document.querySelector('[data-testid="map-crumbs"]') !== null` },
  { id: 'beings', label: '生灵', ready: `document.querySelector('[data-testid="being-filter-count"]')?.innerText.includes('当前页 24 条') === true` },
  { id: 'events', label: '事件', ready: `document.querySelector('[data-testid="panel-event-feed"]') !== null` },
  { id: 'layers', label: '分层', ready: `document.querySelector('[data-testid="panel-layers-section"]') !== null` },
  { id: 'outputs', label: '产出', ready: `document.querySelector('[data-testid="panel-narrative"]') !== null && document.querySelector('[data-testid="panel-cards"]') !== null` },
  { id: 'ops', label: '运维', ready: `document.querySelector('[data-testid="panel-diagnostics"]') !== null && document.querySelector('[data-testid="panel-world-transfer"]') !== null` },
];

const checks = [];
const exceptions = [];

function record(name, detail) {
  checks.push({ name, ok: true, detail });
  console.log(`PASS ${name}${detail ? ` — ${detail}` : ''}`);
}

function fail(name, detail) {
  checks.push({ name, ok: false, detail });
  console.error(`FAIL ${name} — ${detail}`);
  throw new Error(`${name}: ${detail}`);
}

const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
const target = targets.find((item) => item.type === 'page');
if (!target) {
  fail('cdp-target', `no page target on port ${port}`);
}

const ws = new WebSocket(target.webSocketDebuggerUrl);
let seq = 0;
const pending = new Map();

ws.onmessage = (event) => {
  const message = JSON.parse(event.data);
  if (message.id && pending.has(message.id)) {
    const { resolve, reject } = pending.get(message.id);
    pending.delete(message.id);
    if (message.error) reject(new Error(JSON.stringify(message.error)));
    else resolve(message.result);
    return;
  }
  if (message.method === 'Runtime.exceptionThrown') {
    const text = message.params?.exceptionDetails?.exception?.description
      ?? message.params?.exceptionDetails?.text
      ?? 'uncaught exception';
    exceptions.push(text);
  }
};

await new Promise((resolve, reject) => {
  ws.onopen = resolve;
  ws.onerror = () => reject(new Error(`cannot connect to ${target.webSocketDebuggerUrl}`));
});

function send(method, params = {}) {
  const id = ++seq;
  return new Promise((resolve, reject) => {
    pending.set(id, { resolve, reject });
    ws.send(JSON.stringify({ id, method, params }));
  });
}

async function evaluate(expression) {
  const result = await send('Runtime.evaluate', {
    expression,
    returnByValue: true,
    awaitPromise: true,
  });
  if (result.exceptionDetails) {
    throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
  }
  return result.result?.value;
}

async function waitFor(expression, description, budget = timeoutMs) {
  const deadline = Date.now() + budget;
  while (Date.now() < deadline) {
    if (await evaluate(expression)) return;
    await sleep(100);
  }
  fail('wait', `timed out after ${budget} ms waiting for ${description}`);
}

async function click(selector) {
  const clicked = await evaluate(`(() => {
    const node = document.querySelector(${JSON.stringify(selector)});
    if (!node) return false;
    node.click();
    return true;
  })()`);
  if (!clicked) fail('click', `selector not found: ${selector}`);
}

async function text(selector) {
  return await evaluate(`document.querySelector(${JSON.stringify(selector)})?.innerText ?? null`);
}

async function screenshot(slug) {
  // WebView2 在隐藏/后台切换页签时，DOM 已经更新但合成器还没提交新帧；
  // 等两个 rAF 再截，避免截图仍停在上一页（这会让证据看起来像没点）。
  await evaluate('new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))');
  const shot = await send('Page.captureScreenshot', {
    format: 'png',
    captureBeyondViewport: true,
    fromSurface: true,
  });
  writeFileSync(join(outDir, `${slug}.png`), Buffer.from(shot.data, 'base64'));
}

await send('Runtime.enable');
await send('Page.enable');
await send('Log.enable');

await waitFor(
  `document.querySelector('[data-testid="studio-app"]') !== null`,
  'the Studio shell to mount',
);
record('shell-mounted');

for (const page of navPages) {
  await click(`[data-testid="${page.testId}"]`);
  await waitFor(
    `document.querySelector('[data-testid="${page.pageTestId}"]') !== null`,
    `${page.label} page root`,
  );
  const label = await text('[data-testid="topbar-page"]');
  if (label !== page.label) {
    fail(`nav-${page.slug}`, `topbar says ${JSON.stringify(label)}, expected ${JSON.stringify(page.label)}`);
  }
  await screenshot(`nav-${page.slug}`);
  record(`nav-${page.slug}`, `topbar=${label}`);
}

// 世界页：先证明真实世界列表可用，再切换一次世界，最后逐个点七个分区。
await click('[data-testid="nav-world"]');
await waitFor(
  `document.querySelector('[data-testid="world-selector"]') !== null`,
  'the world selector after seeding a world',
);
const worlds = await evaluate(`(() => {
  const select = document.querySelector('[data-testid="world-selector"]');
  return [...select.options].map((option) => ({ value: option.value, text: option.textContent }));
})()`);
if (!Array.isArray(worlds) || worlds.length < 2) {
  fail('world-list', `expected at least two seeded worlds, got ${JSON.stringify(worlds)}`);
}
const current = await evaluate(`document.querySelector('[data-testid="world-selector"]').value`);
const other = worlds.find((world) => world.value !== current);
if (!other) fail('world-switch', 'no second world option to switch to');
await evaluate(`(() => {
  const select = document.querySelector('[data-testid="world-selector"]');
  select.value = ${JSON.stringify(other.value)};
  select.dispatchEvent(new Event('change', { bubbles: true }));
  return true;
})()`);
await waitFor(
  `document.querySelector('[data-testid="world-selected-id"]')?.innerText === ${JSON.stringify(other.value)}`,
  `world switch to ${other.value}`,
);
record('world-switch', `${current} -> ${other.value}`);

// 世界条上的 tick / 生灵数来自 world_overview；等它真的落下来，后面的页签
// 才算是在“有数据的世界”上点击，而不是在一张还在加载的骨架上点击。
await waitFor(
  `(() => {
    const tick = document.querySelector('[data-testid="world-bar-tick"]')?.innerText.trim() ?? '';
    const beings = Number.parseInt(document.querySelector('[data-testid="world-bar-beings"]')?.innerText ?? '', 10);
    return tick === '0' && Number.isFinite(beings) && beings > 0;
  })()`,
  'world overview tick/beings to load after switching world',
);
record('world-overview-loaded');

function visible(selector) {
  return `(() => {
    const node = document.querySelector(${JSON.stringify(selector)});
    if (!node) return false;
    const rect = node.getBoundingClientRect();
    return rect.width > 0 && rect.height > 0;
  })()`;
}

for (const section of worldSections) {
  await click(`[data-testid="world-tab-button-${section.id}"]`);
  await waitFor(
    `(() => {
      const panel = document.querySelector('[data-testid="world-tab-panel-${section.id}"]');
      return panel !== null && panel.dataset.active === 'true' && !panel.hidden;
    })()`,
    `${section.label} panel to become active`,
  );
  await waitFor(
    `document.querySelector('[data-testid="world-tab-button-${section.id}"]')?.getAttribute('aria-selected') === 'true'`,
    `${section.label} tab aria-selected`,
  );
  await waitFor(
    `(${visible(`[data-testid="world-tab-panel-${section.id}"]`)}) && (${section.ready})`,
    `${section.label} content to render`,
  );
  const label = await text(`[data-testid="world-tab-button-${section.id}"]`);
  if (label !== section.label) {
    fail(`world-tab-${section.id}`, `tab label ${JSON.stringify(label)} != ${JSON.stringify(section.label)}`);
  }
  await screenshot(`world-${section.id}`);
  record(`world-tab-${section.id}`, label);
}

// 允许应用启动时打印业务性 console.error（例如某个可选端点未配置），
// 但未捕获异常一律算失败：那说明页面的点击路径真的崩了。
if (exceptions.length > 0) {
  fail('uncaught-exceptions', `${exceptions.length} uncaught exception(s): ${exceptions.join(' | ')}`);
}
record('no-uncaught-exceptions');

const report = {
  port,
  target: { id: target.id, url: target.url, title: target.title },
  worldName,
  worlds,
  checks,
  exceptions,
  screenshots: checks.map((check) => check.name),
  finishedAt: new Date().toISOString(),
};
writeFileSync(join(outDir, 'ui-pages.json'), JSON.stringify(report, null, 2));
console.log(`UI PAGES: PASS ${checks.length}/${checks.length}`);
ws.close();
