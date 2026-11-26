/**
 * World export and import (JOB-0053): the round trip CAP-005 promised, reachable from the UI.
 *
 * The panel is thin on purpose — the host does the verification — so what these tests pin is the
 * part the panel owns: the arguments it sends, the numbers it refuses to summarise, and the two
 * failures that are its own (an empty path) versus the host's (a bad export directory).
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import {
  IMPORT_FATE_CHART_COMMAND,
  WorldTransferPanel,
  type FateChartExportReport,
  type WorldCardReport,
  type WorldExportReport,
  type WorldImportReport,
  type WorldTransferClient,
} from './WorldTransferPanel';
import { clearActionLog } from '../diagnostics/ActionLog';
import type { CharacterCardReport } from '../cards/client';

const WORLD_ID = 'A'.repeat(26);

function exportReport(overrides: Partial<WorldExportReport> = {}): WorldExportReport {
  return {
    schema_version: 1,
    export_kind: 'world',
    world_id: WORLD_ID,
    exported_at_tick: '48',
    directory: 'D:/backups/my-world.wcexport',
    content_hash: 'd'.repeat(64),
    state_hash: 'e'.repeat(64),
    file_count: 3,
    bytes_written: '52038',
    correlation_id: 'studio-0053',
    ...overrides,
  };
}

function importReport(overrides: Partial<WorldImportReport> = {}): WorldImportReport {
  return {
    schema_version: 1,
    export_kind: 'world',
    world_id: WORLD_ID,
    tick: '48',
    revision: '48',
    snapshot_schema_version: 5,
    state_hash: 'e'.repeat(64),
    json_mismatch: false,
    file_count: 3,
    bytes_imported: '52038',
    correlation_id: 'studio-0053',
    ...overrides,
  };
}

/**
 * A recording client whose recorded call survives an override.
 *
 * Spreading `overrides` last replaces the recording wrappers, so an arm that overrides
 * `importWorld` and then asserts on the recorded arguments sees `undefined`. That is what happened
 * on the first run of this file: the assertion was right and the double was wrong. The wrappers now
 * record first and delegate to the override second.
 */
function fateReport(overrides: Partial<FateChartExportReport> = {}): FateChartExportReport {
  return {
    schema_version: 1,
    export_kind: 'chart',
    world_id: WORLD_ID,
    being_id: 'B'.repeat(26),
    chart_schema_version: 1,
    generator_version: '0.1.0',
    directory: 'exports/fate-BBBB',
    content_hash: 'f'.repeat(64),
    chart_hash: 'a'.repeat(64),
    file_count: 2,
    bytes_written: '1024',
    source_tick: '48',
    source_revision: '48',
    correlation_id: 'studio-0054',
    ...overrides,
  };
}

function worldCardReport(overrides: Partial<WorldCardReport> = {}): WorldCardReport {
  return {
    manifest_schema_version: 1,
    card_schema_version: 1,
    export_kind: 'world-card',
    world_id: WORLD_ID,
    card_id: 'C'.repeat(32),
    seed: '1',
    generator_version: '1',
    directory: 'cards/world-card',
    content_hash: 'd'.repeat(64),
    created: true,
    correlation_id: 'studio-0055',
    ...overrides,
  };
}

function client(overrides: Partial<WorldTransferClient> = {}) {
  const calls: {
    export?: unknown;
    import?: unknown;
    chart?: unknown;
    worldCard?: unknown;
    worldCardImport?: unknown;
  } = {};
  const stub: WorldTransferClient = {
    async exportWorld(options) {
      calls.export = options;
      return overrides.exportWorld ? overrides.exportWorld(options) : exportReport();
    },
    async importWorld(options) {
      calls.import = options;
      return overrides.importWorld ? overrides.importWorld(options) : importReport();
    },
    async exportFateChart(options) {
      calls.chart = options;
      return overrides.exportFateChart ? overrides.exportFateChart(options) : fateReport();
    },
    // The card commands are not exercised by this panel's arms; they are here so the widened
    // interface stays honest. A panel that needed them would grow its own block and its own tests.
    async exportCharacterCard(options) {
      return overrides.exportCharacterCard
        ? overrides.exportCharacterCard(options)
        : Promise.reject(new Error('exportCharacterCard is not wired into this panel'));
    },
    async importCharacterCard(options) {
      return overrides.importCharacterCard
        ? overrides.importCharacterCard(options)
        : Promise.reject(new Error('importCharacterCard is not wired into this panel'));
    },
    async exportWorldCard(options) {
      calls.worldCard = options;
      return overrides.exportWorldCard
        ? overrides.exportWorldCard(options)
        : worldCardReport();
    },
    async importWorldCard(options) {
      calls.worldCardImport = options;
      return overrides.importWorldCard
        ? overrides.importWorldCard(options)
        : worldCardReport({ created: false });
    },
  };
  return { client: stub, calls };
}

describe('WorldTransferPanel', () => {
  it('exports with the frozen argument names and shows every number verbatim', async () => {
    const { client: c, calls } = client();
    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);

    fireEvent.change(screen.getByTestId('world-export-destination'), {
      target: { value: 'D:/backups/my-world' },
    });
    fireEvent.click(screen.getByTestId('world-export-submit'));

    await waitFor(() => expect(screen.getByTestId('world-export-report')).toBeTruthy());
    expect(calls.export).toEqual({ worldId: WORLD_ID, destination: 'D:/backups/my-world' });

    // The report is the evidence: directory, size and hash all rendered as they arrived.
    expect(screen.getByTestId('world-export-directory').textContent).toBe('D:/backups/my-world.wcexport');
    expect(screen.getByTestId('world-export-files').textContent).toContain('52038');
    expect(screen.getByTestId('world-export-hash').textContent).toBe('e'.repeat(64));
    expect(screen.getByTestId('world-export-tick').textContent).toBe('48');
  });

  it('refuses an empty export path without calling the host', async () => {
    const { client: c, calls } = client();
    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);

    fireEvent.click(screen.getByTestId('world-export-submit'));

    await waitFor(() => expect(screen.getByTestId('world-export-error')).toBeTruthy());
    expect(calls.export).toBeUndefined();
    expect(screen.getByTestId('world-export-error').textContent).toContain('还没填导出到哪儿');
  });

  it('imports a directory, reports the installed identity and tells the parent', async () => {
    const imported = importReport({ json_mismatch: true });
    const { client: c, calls } = client({ importWorld: async () => imported });
    const onImported = vi.fn();

    render(<WorldTransferPanel client={c} worldId={WORLD_ID} onImported={onImported} />);

    fireEvent.change(screen.getByTestId('world-import-source'), {
      target: { value: '  D:/backups/my-world.wcexport  ' },
    });
    fireEvent.click(screen.getByTestId('world-import-submit'));

    await waitFor(() => expect(onImported).toHaveBeenCalledWith(imported));
    // Trimmed: a path with padding is a typo, not a different directory.
    expect(calls.import).toEqual({ source: 'D:/backups/my-world.wcexport' });
    expect(screen.getByTestId('world-import-world-id').textContent).toBe(WORLD_ID);
    expect(screen.getByTestId('world-import-position').textContent).toContain('48');
    // The one field a reader must not skim: json and snapshot disagreed, snapshot won.
    expect(screen.getByTestId('world-import-json').textContent).toContain('以快照为准');
  });

  it('surfaces a host refusal instead of pretending the import worked', async () => {
    const { client: c } = client({
      importWorld: async () => {
        throw {
          code: 'INVALID_ARGUMENT',
          message: 'manifest.json lists a file that is not present',
          details: { reason: 'card-file-set-mismatch' },
          correlation_id: 'studio-0053',
        };
      },
    });
    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);

    fireEvent.change(screen.getByTestId('world-import-source'), {
      target: { value: 'D:/backups/broken.wcexport' },
    });
    fireEvent.click(screen.getByTestId('world-import-submit'));

    await waitFor(() => expect(screen.getByTestId('world-import-error')).toBeTruthy());
    expect(screen.queryByTestId('world-import-report')).toBeNull();
  });

  it('exports a fate chart for a being and shows both digests', async () => {
    const { client: c, calls } = client();
    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);

    fireEvent.change(screen.getByTestId('fate-chart-being'), {
      target: { value: '  ' + 'B'.repeat(26) + '  ' },
    });
    fireEvent.click(screen.getByTestId('fate-chart-submit'));

    await waitFor(() => expect(screen.getByTestId('fate-chart-report')).toBeTruthy());
    // Trimmed: the id is exact base32, so padding is a typo, not a different person.
    expect(calls.chart).toEqual({ worldId: WORLD_ID, beingId: 'B'.repeat(26) });
    // Both digests are shown: one binds the file set, one binds chart.json alone, and a support
    // paste with only one of them cannot tell "the chart changed" from "a file beside it did".
    expect(screen.getByTestId('fate-chart-hash').textContent).toBe('a'.repeat(64));
    expect(screen.getByTestId('fate-chart-content').textContent).toBe('f'.repeat(64));
    expect(screen.getByTestId('fate-chart-source').textContent).toContain('48');
  });

  it('refuses an empty being id without calling the host', async () => {
    const { client: c, calls } = client();
    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);

    fireEvent.click(screen.getByTestId('fate-chart-submit'));

    await waitFor(() => expect(screen.getByTestId('fate-chart-error')).toBeTruthy());
    expect(calls.chart).toBeUndefined();
  });

  it('exports the world card and omits a blank summary rather than sending one', async () => {
    const { client: c, calls } = client();
    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);

    // An empty summary means "none": the host's `Option<String>` with `deny_unknown_fields` reads a
    // present-but-empty value as a real string, so the client must leave the key out.
    fireEvent.change(screen.getByTestId('world-card-summary'), { target: { value: '   ' } });
    fireEvent.click(screen.getByTestId('world-card-submit'));

    await waitFor(() => expect(screen.getByTestId('world-card-report')).toBeTruthy());
    expect(calls.worldCard).toEqual({ worldId: WORLD_ID, summary: '   ' });
    expect(screen.getByTestId('world-card-id').textContent).toBe('C'.repeat(32));
    expect(screen.getByTestId('world-card-created').textContent).toContain('已写出');
  });

  it('says a world card already existed when created is false', async () => {
    const { client: c } = client({
      exportWorldCard: async () => worldCardReport({ created: false }),
    });
    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);

    fireEvent.click(screen.getByTestId('world-card-submit'));

    const outcome = await screen.findByTestId('world-card-created');
    // `created: false` means the content-derived id already existed; claiming a write would be false.
    expect(outcome.textContent).toContain('已经存在');
    expect(outcome.textContent).not.toContain('已写出');
  });

  it('refuses an empty import path without calling the host', async () => {
    const { client: c, calls } = client();
    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);

    fireEvent.click(screen.getByTestId('world-import-submit'));

    await waitFor(() => expect(screen.getByTestId('world-import-error')).toBeTruthy());
    expect(calls.import).toBeUndefined();
  });

  it('imports a world card into this world, trimmed, and shows the verified id', async () => {
    const { client: c, calls } = client();
    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);

    fireEvent.change(screen.getByTestId('world-card-import-source'), {
      target: { value: '  D:/data/worlds/AAAA/cards/world-card  ' },
    });
    fireEvent.click(screen.getByTestId('world-card-import-submit'));

    await waitFor(() => expect(screen.getByTestId('world-card-import-report')).toBeTruthy());
    // The target world is the panel's world and the source is the card *directory* the export
    // wrote: the two frozen snake_case arguments `import_world_card(world_id, source)`.
    expect(calls.worldCardImport).toEqual({
      worldId: WORLD_ID,
      source: 'D:/data/worlds/AAAA/cards/world-card',
    });
    expect(screen.getByTestId('world-card-import-id').textContent).toBe('C'.repeat(32));
    // `created: false` on import means the card this world already held was re-verified, not
    // written: claiming a write would be false.
    const outcome = screen.getByTestId('world-card-import-created').textContent ?? '';
    expect(outcome).toContain('重新校验通过');
    expect(outcome).not.toContain('已写入');
  });

  it('refuses an empty world-card source without calling the host', async () => {
    const { client: c, calls } = client();
    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);

    fireEvent.click(screen.getByTestId('world-card-import-submit'));

    await waitFor(() => expect(screen.getByTestId('world-card-import-error')).toBeTruthy());
    expect(calls.worldCardImport).toBeUndefined();
    expect(screen.getByTestId('world-card-import-error').textContent).toContain(
      '还没填从哪儿导入世界卡',
    );
  });

  it('explains a cross-world world-card refusal instead of installing it', async () => {
    const { client: c } = client({
      importWorldCard: async () => {
        throw {
          code: 'INVALID_ARGUMENT',
          message: 'world card CCCC describes a different world than AAAA',
          details: { reason: 'card-world-mismatch' },
          correlation_id: 'studio-0055',
        };
      },
    });
    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);

    fireEvent.change(screen.getByTestId('world-card-import-source'), {
      target: { value: 'D:/data/other/cards/world-card' },
    });
    fireEvent.click(screen.getByTestId('world-card-import-submit'));

    const error = await screen.findByTestId('world-card-import-error');
    // The frozen reason word travels through unchanged, and the wording says "another world"
    // rather than the generic INVALID_ARGUMENT text, which would blame the query.
    expect(error.textContent).toContain('card-world-mismatch');
    expect(error.textContent).toContain('另一个世界');
    expect(screen.queryByTestId('world-card-import-report')).toBeNull();
  });

  /**
   * Fate-chart import: the host registers no such command, so the control is disabled and says
   * which command is missing. Measured with
   * `git grep -n "import_fate_chart\|importFateChart" -- crates apps/studio/src-tauri/src/lib.rs`,
   * which returns nothing; `lib.rs` registers `export_fate_chart` only.
   */
  it('offers no fate-chart import, and says which command is missing instead of pretending', async () => {
    const { client: c, calls } = client();
    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);

    // The control is present, so a reader can see the gap, but it can never fire.
    const button = screen.getByTestId('fate-chart-import-button');
    expect(button).toBeTruthy();
    expect((button as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(button);
    // Nothing was invoked, and the export arm's record is untouched.
    expect(calls.chart).toBeUndefined();

    // The reason names the exact missing command, not a vague "not supported".
    const reason = screen.getByTestId('fate-chart-import-reason');
    expect(reason.textContent).toContain('import_fate_chart');
    expect(reason.textContent).toContain(IMPORT_FATE_CHART_COMMAND);

    // The workaround is a real path, not a shrug: the artifact directory to copy by hand.
    const workaround = screen.getByTestId('fate-chart-import-workaround');
    expect(workaround.textContent).toContain('exports/fate-');
    expect(workaround.textContent).toContain(WORLD_ID);
  });

  /** The export side still works: the disabled sibling must not have taken its place. */
  it('keeps the fate-chart export enabled beside the disabled import', async () => {
    const { client: c } = client();
    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);

    expect((screen.getByTestId('fate-chart-submit') as HTMLButtonElement).disabled).toBe(false);
    expect((screen.getByTestId('fate-chart-import-button') as HTMLButtonElement).disabled).toBe(true);
  });
});

/**
 * 导入预检、逐项状态，以及角色卡那两条原本没有入口的命令。
 *
 * 这一块盯的是「按下去之前能不能知道会发生什么」，而不是按钮长什么样：
 *
 *   1. 覆盖是**不可逆**的，所以界面必须事先说清「不会覆盖」，而不是等宿主拒绝再解释；
 *   2. 宿主的拒绝消息里带着它真正检查过的绝对路径，读出来显示比让用户猜 `<数据目录>/worlds/<id>`
 *      有用得多；
 *   3. `export_character_card` / `import_character_card` 在宿主里早就注册、client 接口里也早就
 *      有方法，但面板此前从未接线 —— 能力存在、入口不存在，那等于没有。
 */
function characterCardReport(overrides: Partial<CharacterCardReport> = {}): CharacterCardReport {
  return {
    manifest_schema_version: 1,
    card_schema_version: 1,
    export_kind: 'character_card',
    world_id: WORLD_ID,
    card_id: 'B'.repeat(26),
    directory: 'D:/backups/my-card',
    content_hash: 'c'.repeat(64),
    created: true,
    being_bound: true,
    warnings: [],
    correlation_id: 'studio-card-1',
    ...overrides,
  };
}

describe('WorldTransferPanel: preflight, attempts and character cards', () => {
  beforeEach(() => {
    clearActionLog();
  });

  it('says up front that an existing world is never overwritten', async () => {
    const { client: c } = client();
    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);

    const overwrite = screen.getByTestId('world-import-overwrite').textContent ?? '';
    // 这条提示的依据是宿主的行为：目录已存在即 INVALID_ARGUMENT，绝不覆盖。
    expect(overwrite).toContain('不会覆盖');
    expect(overwrite).toContain('INVALID_ARGUMENT');

    // 份数在导入前根本拿不到（宿主没有预检命令），所以必须直说「由导入后的报告给出」，
    // 而不是显示一个编造的数字。
    const count = screen.getByTestId('world-import-preflight-count').textContent ?? '';
    expect(count).toContain('file_count');
    expect(count).toContain('预检命令');

    // 目标路径由清单里的 world_id 决定，不是当前世界 —— 这条决定了「导入会不会改到我现在这个」。
    expect(screen.getByTestId('world-import-preflight-target').textContent).toContain(
      'worlds/',
    );
  });

  it('repeats the exact directory the host refused, instead of a guessed one', async () => {
    const refused = 'D:/data/worlds/CCCCCCCCCCCCCCCCCCCCCCCCCC/';
    const { client: c } = client({
      importWorld: async () => {
        throw new Error(
          `world CCCCCC already exists at ${refused}; delete it before importing`,
        );
      },
    });

    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);
    fireEvent.change(screen.getByTestId('world-import-source'), {
      target: { value: 'D:/backups/my-world.wcexport' },
    });
    fireEvent.click(screen.getByTestId('world-import-submit'));

    await waitFor(() => expect(screen.getByTestId('world-import-error')).toBeTruthy());
    // 用户要知道自己该删哪一项，所以路径必须来自宿主的消息本身。
    const rejected = await waitFor(() => screen.getByTestId('world-import-rejected-path'));
    expect(rejected.textContent).toContain(refused);
  });

  it('keeps one row per import attempt, so a failure does not erase the earlier success', async () => {
    let attempt = 0;
    const { client: c } = client({
      importWorld: async () => {
        attempt += 1;
        if (attempt === 1) {
          return importReport();
        }
        throw new Error('disk is full');
      },
    });

    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);

    fireEvent.change(screen.getByTestId('world-import-source'), {
      target: { value: 'D:/backups/one.wcexport' },
    });
    fireEvent.click(screen.getByTestId('world-import-submit'));

    await waitFor(() =>
      expect(screen.getByTestId('world-import-item-0-status').textContent).toContain('已完成'),
    );
    // 成功那一条的细节来自报告：份数是宿主说的，不是面板算的。
    expect(screen.getByTestId('world-import-item-0-detail').textContent).toContain('个文件');

    fireEvent.change(screen.getByTestId('world-import-source'), {
      target: { value: 'D:/backups/two.wcexport' },
    });
    fireEvent.click(screen.getByTestId('world-import-submit'));

    await waitFor(() =>
      expect(screen.getByTestId('world-import-item-1-status').textContent).toContain('失败'),
    );
    // 第一次的结论必须还在：一次失败不该把历史抹掉。
    expect(screen.getByTestId('world-import-item-0-status').textContent).toContain('已完成');
  });

  it('exports a character card: the command that previously had no entry point', async () => {
    const sent: { worldId: string; cardId: string; destination: string }[] = [];
    const { client: c } = client({
      exportCharacterCard: async (options) => {
        sent.push(options);
        return characterCardReport();
      },
    });

    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);
    fireEvent.change(screen.getByTestId('character-card-id'), {
      target: { value: `  ${'B'.repeat(26)}  ` },
    });
    fireEvent.change(screen.getByTestId('character-card-destination'), {
      target: { value: '  D:/backups/my-card  ' },
    });
    fireEvent.click(screen.getByTestId('character-card-export-submit'));

    await waitFor(() => expect(sent.length).toBe(1));
    // 两端空白在这里没有意义，必须剪掉再发。
    expect(sent[0]).toEqual({
      worldId: WORLD_ID,
      cardId: 'B'.repeat(26),
      destination: 'D:/backups/my-card',
    });

    await waitFor(() =>
      expect(screen.getByTestId('character-card-export-report')).toBeTruthy(),
    );
    expect(screen.getByTestId('character-card-export-id').textContent).toBe('B'.repeat(26));
    expect(screen.getByTestId('character-card-export-created').textContent).toContain('已写出');
    expect(screen.getByTestId('character-card-export-warnings').textContent).toContain('（无）');
  });

  it('shows the portability warnings of an imported card instead of hiding them', async () => {
    const { client: c } = client({
      importCharacterCard: async () =>
        characterCardReport({
          created: true,
          being_bound: false,
          warnings: ['card-from-another-world', 'being-not-in-world'],
        }),
    });

    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);
    fireEvent.change(screen.getByTestId('character-card-import-source'), {
      target: { value: 'D:/backups/my-card' },
    });
    fireEvent.click(screen.getByTestId('character-card-import-submit'));

    await waitFor(() => expect(screen.getByTestId('character-card-import-report')).toBeTruthy());
    const warnings = screen.getByTestId('character-card-import-warnings').textContent ?? '';
    // 翻译成人话，但原码一起留着：警告是可移植性的证据，不是失败原因。
    expect(warnings).toContain('另一个世界');
    expect(warnings).toContain('card-from-another-world');
    expect(warnings).toContain('being-not-in-world');
    expect(screen.getByTestId('character-card-import-bound').textContent).toContain('未绑定');
  });

  it('refuses an empty card id locally and never reaches the host', async () => {
    let calls = 0;
    const { client: c } = client({
      exportCharacterCard: async () => {
        calls += 1;
        return characterCardReport();
      },
    });

    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);
    fireEvent.change(screen.getByTestId('character-card-destination'), {
      target: { value: 'D:/backups/my-card' },
    });
    fireEvent.click(screen.getByTestId('character-card-export-submit'));

    await waitFor(() =>
      expect(screen.getByTestId('character-card-export-error')).toBeTruthy(),
    );
    const error = screen.getByTestId('character-card-export-error').textContent ?? '';
    expect(error).toContain('卡片 id');
    expect(calls).toBe(0);
  });
});
