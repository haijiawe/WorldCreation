// 自动更新链路验收：通过真实 WebView2/CDP 点击「应用信息 → 检查更新」。
//
// 不 mock Tauri IPC：宿主必须真的带 `WORLDCREATION_UPDATE_ENDPOINT` 启动，
// updater 插件必须真的请求 manifest、校验 minisign 签名并启动 MSI。
//
// 用法：
//   node tests/smoke/updater-e2e.mjs --port 9350 --out .tmp/updater --mode check
//   node tests/smoke/updater-e2e.mjs --port 9350 --out .tmp/updater --mode install
//
// `install` 模式下 Windows 更新器会启动 msiexec 并退出当前进程，因此 CDP
// 连接断开是预期结果；脚本只断言点击前已经看到 available。

import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

function arg(name, fallback) {
  const index = process.argv.indexOf(`--${name}`);
  return index >= 0 && index + 1 < process.argv.length ? process.argv[index + 1] : fallback;
}

const port = Number(arg('port', '9350'));
const outDir = arg('out', '.tmp/updater');
const mode = arg('mode', 'check');
const timeoutMs = Number(arg('timeout', '30000'));
mkdirSync(outDir, { recursive: true });

const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
const target = targets.find((item) => item.type === 'page');
if (!target) throw new Error(`no page target on port ${port}`);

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
  throw new Error(`timed out after ${budget} ms waiting for ${description}`);
}

async function click(selector) {
  const clicked = await evaluate(`(() => {
    const node = document.querySelector(${JSON.stringify(selector)});
    if (!node) return false;
    node.click();
    return true;
  })()`);
  if (!clicked) throw new Error(`selector not found: ${selector}`);
}

async function text(selector) {
  return await evaluate(`document.querySelector(${JSON.stringify(selector)})?.innerText ?? null`);
}

async function screenshot(slug) {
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
await waitFor(
  `document.querySelector('[data-testid="studio-app"]') !== null`,
  'the Studio shell to mount',
);

await click('[data-testid="nav-app-info"]');
await waitFor(
  `document.querySelector('[data-testid="update-panel"]') !== null`,
  'the update panel',
);

const before = await text('[data-testid="app-version"]');
console.log(`APP_VERSION_BEFORE=${before}`);

await click('[data-testid="update-check"]');
await waitFor(
  `document.querySelector('[data-testid="update-state"]') !== null || document.querySelector('[data-testid="update-error"]') !== null`,
  'an update check result',
  60000,
);

const error = await text('[data-testid="update-error"]');
if (error) {
  await screenshot('update-error');
  throw new Error(`update check failed: ${error}`);
}

const state = await text('[data-testid="update-state"]');
const version = await text('[data-testid="update-version"]');
const currentVersion = await text('[data-testid="update-current-version"]');
const endpoint = await text('[data-testid="update-endpoint"]');
console.log(`UPDATE_STATE=${state}`);
console.log(`UPDATE_VERSION=${version}`);
console.log(`UPDATE_CURRENT_VERSION=${currentVersion}`);
console.log(`UPDATE_ENDPOINT=${endpoint}`);
await screenshot(mode === 'current' ? 'update-current' : 'update-available');

if (currentVersion !== before) {
  throw new Error(
    `update panel reported current version ${JSON.stringify(currentVersion)}, host says ${JSON.stringify(before)}`,
  );
}
if (mode === 'current') {
  if (state !== 'current') {
    throw new Error(`expected current, got state=${JSON.stringify(state)} version=${JSON.stringify(version)}`);
  }
} else if (state !== 'available' || version !== '0.2.0') {
  throw new Error(`expected available 0.2.0, got state=${JSON.stringify(state)} version=${JSON.stringify(version)}`);
}

if (mode === 'install') {
  // 点击后插件会下载、验签、启动 msiexec 并退出宿主；这里不等 Promise 返回。
  click('[data-testid="update-install"]').catch(() => undefined);
  console.log('UPDATE_INSTALL_CLICKED');
  await sleep(1000);
}

console.log('UPDATER PAGES: PASS');
ws.close();
