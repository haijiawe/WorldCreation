/**
 * 世界导出与导入（JOB-0053）：CAP-005 承诺的往返，可从 UI 触达。
 *
 * 面板刻意做薄——校验由宿主完成——所以这些测试钉住的是
 * 面板自己那部分：它发出的参数、它拒绝概括的数字，以及两个
 * 属于它自己的失败（空路径）相对属于宿主的失败（坏的导出目录）。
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
 * 一个会记录调用的客户端，其记录在覆盖实现后仍然保留。
 *
 * 把 `overrides` 放在最后展开会顶掉记录用的包装，于是某个先覆盖
 * `importWorld` 再断言记录参数的分支会读到 `undefined`。这正是
 * 本文件第一次运行时的情形：断言是对的，替身错了。现在包装会
 * 先记录，再委派给覆盖实现。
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
    // 卡片命令并未被本面板的分支执行；它们在这里是为了让被扩展的
    // 接口保持诚实。需要它们的面板会自己长出一个块和自己的一套测试。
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

    // 报告就是证据：目录、大小与哈希都按它们到达的样子被渲染。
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
    // 已修剪：带空白的路径是笔误，而不是另一个目录。
    expect(calls.import).toEqual({ source: 'D:/backups/my-world.wcexport' });
    expect(screen.getByTestId('world-import-world-id').textContent).toBe(WORLD_ID);
    expect(screen.getByTestId('world-import-position').textContent).toContain('48');
    // 读取者不能扫过的那一个字段：json 与 snapshot 不一致时，snapshot 胜出。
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
    // 已修剪：id 是精确的 base32，因此空白是笔误，而不是另一个人。
    expect(calls.chart).toEqual({ worldId: WORLD_ID, beingId: 'B'.repeat(26) });
    // 两个 digest 都会显示：一个绑定文件集，一个只绑定 chart.json，而一份只带其中一个的
    // 支持粘贴无法分辨「chart 变了」与「它旁边的某个文件变了」。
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

    // 空摘要意味着「没有」：宿主带有 `deny_unknown_fields` 的 `Option<String>` 会把
    // 存在但为空的值读成真实字符串，因此客户端必须把该键略去。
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
    // `created: false` 意味着由内容推导的 id 已经存在；声称写入会是假的。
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
    // 目标世界是面板自己的世界，而源是导出生出的卡片*目录*：
    // 两个冻结的 snake_case 参数 `import_world_card(world_id, source)`。
    expect(calls.worldCardImport).toEqual({
      worldId: WORLD_ID,
      source: 'D:/data/worlds/AAAA/cards/world-card',
    });
    expect(screen.getByTestId('world-card-import-id').textContent).toBe('C'.repeat(32));
    // 导入时 `created: false` 意味着该世界已持有的卡片被重新校验过，而
    // 不是被写入：声称写入会是假的。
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
    // 冻结原因词原样传递，而措辞说的是「另一个世界」
    // 而不是通用的 INVALID_ARGUMENT 文本，后者会怪罪这次查询。
    expect(error.textContent).toContain('card-world-mismatch');
    expect(error.textContent).toContain('另一个世界');
    expect(screen.queryByTestId('world-card-import-report')).toBeNull();
  });

  /**
   * 命盘导入：宿主没有注册这条命令，因此该控件被禁用，并说明
   * 缺的是哪条命令。实测依据是
   * `git grep -n "import_fate_chart\|importFateChart" -- crates apps/studio/src-tauri/src/lib.rs`,
   * 它什么都不返回；`lib.rs` 只注册了 `export_fate_chart`。
   */
  it('offers no fate-chart import, and says which command is missing instead of pretending', async () => {
    const { client: c, calls } = client();
    render(<WorldTransferPanel client={c} worldId={WORLD_ID} />);

    // 该控件存在，因此读取者能看到这道缺口，但它永远无法触发。
    const button = screen.getByTestId('fate-chart-import-button');
    expect(button).toBeTruthy();
    expect((button as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(button);
    // 什么都没有被调用，而导出分支的记录未被触碰。
    expect(calls.chart).toBeUndefined();

    // 原因指明了确切缺失的命令，而不是含糊的「不支持」。
    const reason = screen.getByTestId('fate-chart-import-reason');
    expect(reason.textContent).toContain('import_fate_chart');
    expect(reason.textContent).toContain(IMPORT_FATE_CHART_COMMAND);

    // 变通办法是一条真实路径，而不是耸肩：手动复制那个产物目录。
    const workaround = screen.getByTestId('fate-chart-import-workaround');
    expect(workaround.textContent).toContain('exports/fate-');
    expect(workaround.textContent).toContain(WORLD_ID);
  });

  /** 导出侧仍然可用：被禁用的兄弟控件不该已经取代了它。 */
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
