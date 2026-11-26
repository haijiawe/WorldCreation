#!/usr/bin/env node
// Guard against a vacuous green from `pnpm -r run <script>`.
//
// `pnpm -r run typecheck` (and any other missing script name) prints
//   "None of the selected packages has a 'typecheck' script"
// and still EXITS 0. A CI job that just calls `pnpm -r typecheck` would therefore report
// success while checking nothing at all. This script asserts that at least one real
// workspace package defines each requested script before CI runs it.
//
// The workspace *root* package does not count: its scripts only delegate
// (`"typecheck": "pnpm -r run typecheck"`), and `pnpm -r` already excludes the root, so
// counting it would recreate exactly the vacuous green this guard exists to prevent.
//
// Usage:  node .github/scripts/assert-workspace-scripts.mjs typecheck lint test
// Exit:   0 all requested scripts are defined somewhere; 1 otherwise.

import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const wanted = process.argv.slice(2);
if (wanted.length === 0) {
  console.error('::error::assert-workspace-scripts: no script names given');
  process.exit(1);
}

const root = resolve(process.cwd());
const pnpmBin = process.platform === 'win32' ? 'pnpm.cmd' : 'pnpm';

/** Enumerate workspace packages (the root package included) via pnpm itself. */
function listPackages() {
  let stdout;
  try {
    // On Windows pnpm is a .cmd shim, and since Node 20 a .cmd cannot be spawned without
    // a shell (spawnSync fails with EINVAL). Passing a single pre-composed command string
    // (rather than args + shell:true, which Node 24 deprecates as DEP0190) keeps the
    // argument escaping explicit; every token here is a constant, so there is nothing to
    // escape. On POSIX the executable is spawned directly with an argv array.
    const pnpmArgs = ['ls', '-r', '--depth', '-1', '--json'];
    stdout = process.platform === 'win32'
      ? execFileSync([pnpmBin, ...pnpmArgs].join(' '), { encoding: 'utf8', shell: true })
      : execFileSync(pnpmBin, pnpmArgs, { encoding: 'utf8' });
  } catch (error) {
    console.error(`::error::assert-workspace-scripts: could not enumerate pnpm workspace packages: ${error.message}`);
    process.exit(1);
  }

  // Be tolerant of any banner/preamble pnpm might add: parse the JSON array itself.
  const start = stdout.indexOf('[');
  const end = stdout.lastIndexOf(']');
  if (start === -1 || end === -1 || end < start) {
    console.error(`::error::assert-workspace-scripts: unexpected \`pnpm ls -r --json\` output: ${stdout.slice(0, 400)}`);
    process.exit(1);
  }

  try {
    return JSON.parse(stdout.slice(start, end + 1));
  } catch (error) {
    console.error(`::error::assert-workspace-scripts: could not parse \`pnpm ls -r --json\` output: ${error.message}`);
    process.exit(1);
  }
}

const members = listPackages().filter((pkg) => resolve(pkg.path) !== root);

if (members.length === 0) {
  console.error('::error::assert-workspace-scripts: no workspace packages besides the root; `pnpm -r` would have nothing to run');
  process.exit(1);
}

console.log(`${members.length} workspace package(s): ${members.map((pkg) => pkg.name).join(', ')}`);

const missing = [];
for (const script of wanted) {
  const definers = members.filter((pkg) => {
    try {
      const manifest = JSON.parse(readFileSync(join(pkg.path, 'package.json'), 'utf8'));
      return Boolean(manifest?.scripts?.[script]);
    } catch {
      return false;
    }
  });

  const list = definers.map((pkg) => pkg.name).join(', ');
  console.log(`${script}: ${definers.length} definer(s)${definers.length > 0 ? ` [${list}]` : ''}`);

  if (definers.length === 0) {
    missing.push(script);
  }
}

if (missing.length > 0) {
  for (const script of missing) {
    console.error(`::error::no workspace package defines a "${script}" script; \`pnpm -r run ${script}\` would exit 0 and check nothing`);
  }
  process.exit(1);
}

console.log('assert-workspace-scripts: OK');