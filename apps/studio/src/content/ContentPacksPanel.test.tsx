/**
 * 内容包面板的测试（JOB-0106）。
 *
 * 钉住的都是「界面有没有说实话」这一类事：
 *
 *   * **列表**：文件数、字节数、来源与「能否载入」三件事必须同时出现在一行里；字节数用宿主给的
 *     十进制字符串，不由界面自己换算成另一个数字。
 *   * **空列表**：空的时候要告诉人下一步能做什么，而不是留一块空白。
 *   * **rejected**：读不成包的目录单独列出来，并原样带出宿主给的那句原因——不吞掉、不改写。
 *   * **失败翻译**：宿主拒绝的 `details.reason` 要变成中文（「同名的包已经存在」），而不是把
 *     `content-pack-exists` 这种词直接甩给用户；原因码只作为一行元数据保留。
 *   * **两步删除**：第一次点只换成确认按钮，不发命令；确认之后才真的发。
 *   * **建世界**：成功后必须显示 CreatedWorldReport 里的世界 id、名字与包名。
 *   * **文档编辑（JOB-0113）**：可编辑的行要写明「保存会重算摘要」，manifest.json 只读；
 *     保存失败时后端的中文原因必须落在行内，且编辑区的草稿不能被清掉。
 */
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { invoke } from '@tauri-apps/api/core';
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest';

import type {
  ContentPackDetail,
  ContentPackList,
  ContentPackSummary,
  ContentPackVerification,
  CreatedWorldReport,
} from '@worldcreation/contracts';

import { ContentPacksPage, ContentPacksPanel } from './ContentPacksPanel';
import {
  IMPORT_CONTENT_PACK_COMMAND,
  describeContentPackReason,
  type ContentPackClient,
} from './client';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const invokeMock = vi.mocked(invoke);

const DIGEST_A = 'a'.repeat(64);
const DIGEST_B = 'b'.repeat(64);

function summary(overrides: Partial<ContentPackSummary> = {}): ContentPackSummary {
  return {
    pack_id: 'alpha-pack',
    dataset_version: 1,
    content_hash: DIGEST_A,
    origin: 'user',
    file_count: 3,
    total_bytes: '4096',
    ...overrides,
  };
}

function verification(overrides: Partial<ContentPackVerification> = {}): ContentPackVerification {
  return {
    declared_content_hash: DIGEST_A,
    listing_content_hash: DIGEST_A,
    actual_content_hash: DIGEST_A,
    matches: true,
    listed_files: 3,
    actual_files: 3,
    declared_total_bytes: '4096',
    actual_total_bytes: '4096',
    problems: [],
    ...overrides,
  };
}

function detail(pack: ContentPackSummary, matches = true): ContentPackDetail {
  return {
    summary: pack,
    files: [
      { path: 'manifest.json', sha256: DIGEST_B, bytes: '128' },
      { path: 'world.yaml', sha256: DIGEST_B, bytes: '3968' },
    ],
    verification: verification({
      matches,
      listed_files: pack.file_count,
      actual_files: pack.file_count,
      declared_total_bytes: pack.total_bytes,
      actual_total_bytes: pack.total_bytes,
    }),
  };
}

function createdWorld(overrides: Partial<CreatedWorldReport> = {}): CreatedWorldReport {
  return {
    world_id: '00112233445566778899aabbccddeeff',
    name: '新大陆',
    tick: '0',
    revision: '1',
    directory: 'D:/WorldCreation/workspaces/00112233445566778899aabbccddeeff',
    content_pack: 'alpha-pack',
    content_origin: 'user',
    state_hash: DIGEST_A,
    correlation_id: 'corr-world-1',
    ...overrides,
  };
}

/** 宿主拒绝时的线上形状之一：序列化后的 `ApiError`。 */
function rejection(
  reason: string,
  code = 'INVALID_ARGUMENT',
  message = 'the content pack endpoint refused',
): string {
  return JSON.stringify({
    code,
    message,
    details: { reason },
    correlation_id: 'corr-content-1',
  });
}

interface Double {
  readonly client: ContentPackClient;
  readonly list: Mock<ContentPackClient['list']>;
  readonly read: Mock<ContentPackClient['read']>;
  readonly create: Mock<ContentPackClient['create']>;
  readonly remove: Mock<ContentPackClient['remove']>;
  readonly importArchive: Mock<ContentPackClient['importArchive']>;
  readonly exportArchive: Mock<ContentPackClient['exportArchive']>;
  readonly verify: Mock<ContentPackClient['verify']>;
  readonly createWorld: Mock<ContentPackClient['createWorld']>;
  readonly readFile: Mock<ContentPackClient['readFile']>;
  readonly readRulesets: Mock<ContentPackClient['readRulesets']>;
  readonly writeFile: Mock<ContentPackClient['writeFile']>;
}

/**
 * 记录型桩：每个方法都是 `vi.fn`。
 *
 * 默认行为是一个「一好一坏」的两包仓库：`alpha-pack` 校验通过（可载入），
 * `beta-pack` 三份摘要对不上（不可载入）。这样列表测试能一次看到两种徽章。
 */
function double(
  options: {
    list?: ContentPackList;
    listError?: unknown;
    readError?: unknown;
    importError?: unknown;
    createWorldReport?: CreatedWorldReport;
    readFileError?: unknown;
    writeFileError?: unknown;
    /** 重新读取时按调用次序给出的文本：第一次给磁盘旧内容，第二次给「别人改过」的新内容。 */
    fileContents?: readonly string[];
    /** 重新读取时按调用次序给出的摘要：与 fileContents 对齐，用来验证「重新读取」把摘要也刷新了。 */
    fileDigests?: readonly string[];
    /** 这个包里可以点名的规则集；不给就是「包没提供预设」。 */
    rulesets?: readonly { readonly id: string; readonly nameZh: string }[];
    rulesetsError?: unknown;
  } = {},
): Double {
  const alpha = summary();
  const beta = summary({
    pack_id: 'beta-pack',
    origin: 'builtin',
    file_count: 1,
    total_bytes: '512',
    content_hash: DIGEST_B,
  });

  const list = vi.fn<ContentPackClient['list']>(async () => {
    if (options.listError !== undefined) {
      throw options.listError;
    }
    return options.list ?? { packs: [alpha, beta], rejected: [] };
  });
  const read = vi.fn<ContentPackClient['read']>(async (packId) => {
    if (options.readError !== undefined) {
      throw options.readError;
    }
    if (packId === 'beta-pack') {
      return detail(beta, false);
    }
    return detail(alpha);
  });
  const create = vi.fn<ContentPackClient['create']>(async (input) =>
    detail(summary({ pack_id: input.packId, origin: 'user' })),
  );
  const remove = vi.fn<ContentPackClient['remove']>(async (packId) => summary({ pack_id: packId }));
  const importArchive = vi.fn<ContentPackClient['importArchive']>(async () => {
    if (options.importError !== undefined) {
      throw options.importError;
    }
    return detail(summary({ pack_id: 'imported-pack' }));
  });
  const exportArchive = vi.fn<ContentPackClient['exportArchive']>(async (input) => ({
    pack_id: input.packId,
    archive_path: input.destination,
    file_count: 3,
    bytes_written: '4096',
    content_hash: DIGEST_A,
    correlation_id: 'corr-archive-1',
  }));
  const verify = vi.fn<ContentPackClient['verify']>(async () => verification());
  const createWorld = vi.fn<ContentPackClient['createWorld']>(
    async () => options.createWorldReport ?? createdWorld(),
  );

  // 文档编辑的两条：默认读回一份「与路径同名」的小 JSON，写回则把详情里那一行的摘要与字节
  // 换成新值——面板显示的是详情里的数字，所以桩也要按真宿主的形状跟着变。
  let reads = 0;
  const readFile = vi.fn<ContentPackClient['readFile']>(async (packId, path) => {
    if (options.readFileError !== undefined) {
      throw options.readFileError;
    }
    const pick = <T,>(values: readonly T[] | undefined): T | undefined =>
      values?.[Math.min(reads, values.length - 1)];
    const given = pick(options.fileContents);
    const digest = pick(options.fileDigests) ?? DIGEST_B;
    reads += 1;
    const content = given ?? `{"path":"${path}"}\n`;
    return { pack_id: packId, path, content, bytes: String(content.length), sha256: digest };
  });
  const readRulesets = vi.fn<ContentPackClient['readRulesets']>(async () => {
    if (options.rulesetsError !== undefined) {
      throw options.rulesetsError;
    }
    return options.rulesets ?? [];
  });
  const writeFile = vi.fn<ContentPackClient['writeFile']>(async (input) => {
    if (options.writeFileError !== undefined) {
      throw options.writeFileError;
    }
    const base = detail(summary({ pack_id: input.packId }));
    const bytes = String(new TextEncoder().encode(input.content).length);
    const files = base.files.map((file) =>
      file.path === input.path ? { path: file.path, sha256: DIGEST_A, bytes } : file,
    );
    const file = files.find((item) => item.path === input.path);
    if (file === undefined) {
      throw new Error(`桩没有 ${input.path} 这一行`);
    }
    return { detail: { ...base, files }, file };
  });

  return {
    client: {
      list,
      read,
      create,
      remove,
      importArchive,
      exportArchive,
      verify,
      createWorld,
      readFile,
      writeFile,
      readRulesets,
    },
    list,
    read,
    create,
    remove,
    importArchive,
    exportArchive,
    verify,
    createWorld,
    readFile,
    writeFile,
    readRulesets,
  };
}

beforeEach(() => {
  invokeMock.mockReset();
});

describe('内容包面板', () => {
  it('正常列出：文件数、字节数、来源与是否可载入都在同一行里', async () => {
    const stub = double();
    render(<ContentPacksPanel client={stub.client} />);

    const list = await screen.findByTestId('content-packs-list');
    expect(list).toBeTruthy();

    const alpha = await screen.findByTestId('content-packs-row-alpha-pack');
    expect(within(alpha).getByText('alpha-pack')).toBeTruthy();
    // 字节数原样来自宿主的十进制字符串，界面只补一个「约」的参考值。
    expect(within(alpha).getByText(/4096 字节（约 4\.0 KB）/)).toBeTruthy();
    expect(within(alpha).getByText(/3 个文件/)).toBeTruthy();
    expect(within(alpha).getByText(/用户包/)).toBeTruthy();
    expect((await screen.findByTestId('content-packs-loadable-alpha-pack')).textContent).toBe(
      '可载入',
    );

    const beta = await screen.findByTestId('content-packs-row-beta-pack');
    expect(within(beta).getByText(/512 字节/)).toBeTruthy();
    expect(within(beta).getByText(/内置包/)).toBeTruthy();
    expect((await screen.findByTestId('content-packs-loadable-beta-pack')).textContent).toBe(
      '不可载入',
    );
    // 不可载入的行有视觉上的降级标记，不只靠一枚徽章。
    expect(beta.getAttribute('data-readable')).toBe('false');

    // 桩是注入的，这一页不该自己再去碰 IPC。
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('空列表时不是一块空白：说明现状并给出下一步', async () => {
    const stub = double({ list: { packs: [], rejected: [] } });
    render(<ContentPacksPanel client={stub.client} />);

    const empty = await screen.findByTestId('content-packs-empty');
    expect(empty.textContent).toContain('还没有任何内容包');
    expect(empty.textContent).toContain('新建一个空白包');
    expect(screen.queryByTestId('content-packs-list')).toBeNull();
  });

  it('读不成包的目录单独列出，并原样带出宿主给的原因', async () => {
    const stub = double({
      list: {
        packs: [summary()],
        rejected: [{ pack_id: 'broken-pack', message: '清单 world.yaml 缺失，读不出内容包' }],
      },
    });
    render(<ContentPacksPanel client={stub.client} />);

    const rejected = await screen.findByTestId('content-packs-rejected');
    expect(within(rejected).getByText('broken-pack')).toBeTruthy();
    expect(
      (await screen.findByTestId('content-packs-rejected-reason-broken-pack')).textContent,
    ).toBe('清单 world.yaml 缺失，读不出内容包');
    // 好的包不受影响，仍在列表里。
    expect(await screen.findByTestId('content-packs-row-alpha-pack')).toBeTruthy();
    // rejected 不参与补读校验。
    expect(stub.read).toHaveBeenCalledTimes(1);
  });

  it('导入失败时把原因码翻成中文，而不是显示 content-pack-exists', async () => {
    const stub = double({ importError: rejection('content-pack-exists') });
    render(<ContentPacksPanel client={stub.client} />);

    await screen.findByTestId('content-packs-list');
    fireEvent.change(screen.getByTestId('content-packs-import-source'), {
      target: { value: 'D:/exports/other-pack.wcpack.zip' },
    });
    fireEvent.click(screen.getByTestId('content-packs-import'));

    const card = await screen.findByTestId('content-packs-action-error');
    expect(card).toBeTruthy();
    expect(
      (await screen.findByTestId('content-packs-action-error-title')).textContent,
    ).toContain('同名的包已经存在');
    expect(
      (await screen.findByTestId('content-packs-action-error-explanation')).textContent,
    ).toContain('新建与导入都不会覆盖已有包');
    // 原因码只作为一行元数据保留，供报告问题用。
    expect(
      (await screen.findByTestId('content-packs-action-error-reason')).textContent,
    ).toBe('content-pack-exists');
    expect(
      (await screen.findByTestId('content-packs-action-error-code')).textContent,
    ).toBe('INVALID_ARGUMENT');

    // 校验过线上形状：真的发了 import_content_pack，且没给可省的 pack_id。
    expect(invokeMock).not.toHaveBeenCalled();
    expect(stub.importArchive).toHaveBeenCalledTimes(1);
    expect(IMPORT_CONTENT_PACK_COMMAND).toBe('import_content_pack');
  });

  it('页面入口自己提供 studio-main 与页头，外壳只负责把它挂上来', async () => {
    const stub = double();
    render(<ContentPacksPage contentClient={stub.client} />);

    const main = document.getElementById('studio-main');
    expect(main).not.toBeNull();
    expect(main?.getAttribute('data-testid')).toBe('content-page');
    // 跳转链接依赖 tabIndex=-1 才能把焦点交给主内容。
    expect(main?.getAttribute('tabindex')).toBe('-1');
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe('内容包');
    expect(await screen.findByTestId('content-packs-list')).toBeTruthy();
  });

  it('十六个原因码都有中文说法：每条都给出标题、解释与下一步', () => {
    const reasons = [
      'content-hash-mismatch',
      'dataset-version-incompatible',
      'content-pack-unreadable',
      'content-pack-exists',
      'unknown-content-pack',
      'invalid-pack-id',
      'unknown-pack-source',
      'destination-exists',
      'invalid-pack-path',
      'unknown-pack-file',
      'pack-file-too-large',
      'pack-file-not-utf8',
      'invalid-pack-json',
      'pack-content-rejected',
      'pack-manifest-read-only',
      'pack-file-changed-since-open',
    ] as const;

    for (const reason of reasons) {
      const copy = describeContentPackReason(reason);
      expect(copy, reason).not.toBeNull();
      // 标题里必须带中文（不是为了好看：只有英文码的标题等于没翻译）。
      expect(copy?.title, reason).toMatch(/[\u4e00-\u9fff]/);
      expect(copy?.explanation, reason).toMatch(/[\u4e00-\u9fff]/);
      expect(copy?.recovery, reason).toMatch(/[\u4e00-\u9fff]/);
      // 原因码本身仍留在标题里，方便对着日志报告问题。
      expect(copy?.title, reason).toContain(reason);
    }

    // 不认识的词不硬翻：返回 null，由失败卡落回错误码目录。
    expect(describeContentPackReason('something-brand-new')).toBeNull();
    expect(describeContentPackReason(null)).toBeNull();
  });

  it('删除要点两次：第一次只换成确认，确认之后才真的发命令', async () => {
    const stub = double();
    render(<ContentPacksPanel client={stub.client} />);

    await screen.findByTestId('content-packs-list');
    fireEvent.click(screen.getByTestId('content-packs-open-alpha-pack'));
    await screen.findByTestId('content-packs-detail');

    fireEvent.click(screen.getByTestId('content-packs-delete'));
    expect(await screen.findByTestId('content-packs-delete-confirm')).toBeTruthy();
    expect(stub.remove).not.toHaveBeenCalled();

    fireEvent.click(screen.getByTestId('content-packs-delete-confirmed'));
    await waitFor(() => {
      expect(stub.remove).toHaveBeenCalledWith('alpha-pack');
    });
  });

  it('用这个包建世界：成功后显示 CreatedWorldReport 的世界 id、名字与包名', async () => {
    const stub = double();
    render(<ContentPacksPanel client={stub.client} />);

    await screen.findByTestId('content-packs-list');
    fireEvent.click(screen.getByTestId('content-packs-open-alpha-pack'));
    await screen.findByTestId('content-packs-detail');

    fireEvent.change(screen.getByTestId('content-packs-world-seed'), { target: { value: '7' } });
    fireEvent.click(screen.getByTestId('content-packs-build-world'));

    const report = await screen.findByTestId('content-packs-world-report');
    expect(report).toBeTruthy();
    expect((await screen.findByTestId('content-packs-world-id')).textContent).toBe(
      '00112233445566778899aabbccddeeff',
    );
    expect((await screen.findByTestId('content-packs-world-title')).textContent).toBe('新大陆');
    expect((await screen.findByTestId('content-packs-world-content-pack')).textContent).toContain(
      'alpha-pack',
    );
    expect(stub.createWorld).toHaveBeenCalledWith({
      archetype: 'realistic_earth',
      seed: '7',
      name: null,
      contentPack: 'alpha-pack',
      ruleset: null,
    });
  });

  it('选了规则集就把它交给宿主：下拉框列出包里写的那几条', async () => {
    const stub = double({
      rulesets: [
        { id: 'standard', nameZh: '标准' },
        { id: 'harsh', nameZh: '严酷' },
      ],
    });
    render(<ContentPacksPanel client={stub.client} />);

    await screen.findByTestId('content-packs-list');
    fireEvent.click(screen.getByTestId('content-packs-open-alpha-pack'));
    await screen.findByTestId('content-packs-detail');

    const picker = (await screen.findByTestId('content-packs-world-ruleset')) as HTMLSelectElement;
    await waitFor(() => {
      expect(picker.options).toHaveLength(3);
    });
    expect(picker.options[0]?.value).toBe('');
    expect(picker.options[1]?.textContent).toContain('标准');
    expect(picker.options[2]?.textContent).toContain('严酷');

    fireEvent.change(picker, { target: { value: 'harsh' } });
    fireEvent.click(screen.getByTestId('content-packs-build-world'));

    await screen.findByTestId('content-packs-world-report');
    expect(stub.createWorld).toHaveBeenCalledWith({
      archetype: 'realistic_earth',
      seed: '1',
      name: null,
      contentPack: 'alpha-pack',
      ruleset: 'harsh',
    });
  });

  it('包里没有预设（或读失败）就只剩「不选」，建世界仍然照常进行', async () => {
    const stub = double({ rulesetsError: new Error('包读不出来') });
    render(<ContentPacksPanel client={stub.client} />);

    await screen.findByTestId('content-packs-list');
    fireEvent.click(screen.getByTestId('content-packs-open-alpha-pack'));
    await screen.findByTestId('content-packs-detail');

    const picker = (await screen.findByTestId('content-packs-world-ruleset')) as HTMLSelectElement;
    await waitFor(() => {
      expect(stub.readRulesets).toHaveBeenCalledWith('alpha-pack');
    });
    expect(picker.options).toHaveLength(1);
    expect(picker.options[0]?.value).toBe('');

    fireEvent.click(screen.getByTestId('content-packs-build-world'));
    await screen.findByTestId('content-packs-world-report');
    expect(stub.createWorld).toHaveBeenCalledWith(
      expect.objectContaining({ contentPack: 'alpha-pack', ruleset: null }),
    );
  });

  it('可编辑的行标明「保存会重算摘要」，manifest.json 那一行只读', async () => {
    const stub = double();
    render(<ContentPacksPanel client={stub.client} />);

    await screen.findByTestId('content-packs-list');
    fireEvent.click(screen.getByTestId('content-packs-open-alpha-pack'));
    await screen.findByTestId('content-packs-detail');

    // 可编辑的文档：有编辑按钮，并明说保存会连带重算摘要。
    expect(await screen.findByTestId('content-packs-file-edit-world.yaml')).toBeTruthy();
    expect((await screen.findByTestId('content-packs-file-digest-world.yaml')).textContent).toBe(
      '保存会重算摘要',
    );

    // manifest.json 由宿主重算，界面不给编辑按钮，只给一句只读说明。
    expect(screen.queryByTestId('content-packs-file-edit-manifest.json')).toBeNull();
    expect(
      (await screen.findByTestId('content-packs-file-readonly-manifest.json')).textContent,
    ).toContain('只读');
  });

  it('点开文档后编辑区显示原文；保存后详情里那一行的字节与摘要换成新值', async () => {
    const stub = double();
    render(<ContentPacksPanel client={stub.client} />);

    await screen.findByTestId('content-packs-list');
    fireEvent.click(screen.getByTestId('content-packs-open-alpha-pack'));
    await screen.findByTestId('content-packs-detail');

    fireEvent.click(screen.getByTestId('content-packs-file-edit-world.yaml'));
    const input = (await screen.findByTestId('content-packs-editor-input')) as HTMLTextAreaElement;
    expect(stub.readFile).toHaveBeenCalledWith('alpha-pack', 'world.yaml');
    expect(input.value).toBe('{"path":"world.yaml"}\n');
    expect((await screen.findByTestId('content-packs-editor-dirty')).textContent).toBe(
      '与磁盘一致',
    );

    const NEXT = '{"pack":"beta"}\n';
    fireEvent.change(input, { target: { value: NEXT } });
    expect((await screen.findByTestId('content-packs-editor-dirty')).textContent).toBe(
      '有未保存的修改',
    );
    fireEvent.click(screen.getByTestId('content-packs-editor-save'));

    await waitFor(() => {
      expect(stub.writeFile).toHaveBeenCalledWith({
        packId: 'alpha-pack',
        path: 'world.yaml',
        content: NEXT,
        // 打开时记下的摘要要原样带上：这是「别处改过」能被发现的唯一线索。
        expectedSha256: DIGEST_B,
      });
    });

    // 保存成功后，界面上显示的字节数是宿主回读的那一行，不是草稿的长度推算。
    const bytes = String(new TextEncoder().encode(NEXT).length);
    await waitFor(() => {
      expect((screen.getByTestId('content-packs-editor-bytes') as HTMLElement).textContent).toBe(
        bytes,
      );
    });
    expect(screen.getByTestId('content-packs-editor-dirty').textContent).toBe('与磁盘一致');
    expect((await screen.findByTestId('content-packs-notice')).textContent).toContain(
      '已保存 world.yaml',
    );
  });

  it('保存失败时后端的中文原因落在行内，草稿一个字都不丢', async () => {
    const refusal = rejection(
      'invalid-pack-json',
      'INVALID_ARGUMENT',
      'names/patterns.json 不是合法的 JSON：expected value at line 1 column 1',
    );
    const stub = double({ writeFileError: refusal });
    render(<ContentPacksPanel client={stub.client} />);

    await screen.findByTestId('content-packs-list');
    fireEvent.click(screen.getByTestId('content-packs-open-alpha-pack'));
    await screen.findByTestId('content-packs-detail');
    fireEvent.click(screen.getByTestId('content-packs-file-edit-world.yaml'));

    const input = (await screen.findByTestId('content-packs-editor-input')) as HTMLTextAreaElement;
    const DRAFT = '{ this is not json }';
    fireEvent.change(input, { target: { value: DRAFT } });
    fireEvent.click(screen.getByTestId('content-packs-editor-save'));

    // 行内问题：标题翻成中文，正文原样带出宿主那句话。
    const problem = await screen.findByTestId('content-packs-editor-problem');
    expect(problem.textContent).toContain('内容不是合法的 JSON');
    expect(
      (await screen.findByTestId('content-packs-editor-problem-detail')).textContent,
    ).toBe('names/patterns.json 不是合法的 JSON：expected value at line 1 column 1');

    // 被拒之后草稿还在（否则作者刚敲的内容就白敲了），编辑区也没关。
    expect(screen.getByTestId('content-packs-editor-input')).toBeTruthy();
    expect((screen.getByTestId('content-packs-editor-input') as HTMLTextAreaElement).value).toBe(
      DRAFT,
    );
    expect(screen.getByTestId('content-packs-editor-dirty').textContent).toBe('有未保存的修改');
  });

  it('打开后别处改过：保存整次取消、草稿留着，行内的「重新读取」把文本与摘要一起刷新（JOB-0115）', async () => {
    const refusal = rejection(
      'pack-file-changed-since-open',
      'INVALID_ARGUMENT',
      'world.yaml 在打开之后被别处改过，保存已取消；请重新读取之后再改。',
    );
    const stub = double({
      writeFileError: refusal,
      // 第一次是打开时磁盘上那一份，第二次是别人改过之后的那一份：摘要也一起换。
      fileContents: ['{"v":1}\n', '{"v":2}\n'],
      fileDigests: [DIGEST_B, DIGEST_A],
    });
    render(<ContentPacksPanel client={stub.client} />);

    await screen.findByTestId('content-packs-list');
    fireEvent.click(screen.getByTestId('content-packs-open-alpha-pack'));
    await screen.findByTestId('content-packs-detail');
    fireEvent.click(screen.getByTestId('content-packs-file-edit-world.yaml'));

    const input = (await screen.findByTestId('content-packs-editor-input')) as HTMLTextAreaElement;
    expect((screen.getByTestId('content-packs-editor-sha256') as HTMLElement).textContent).toBe(
      DIGEST_B,
    );

    const DRAFT = '{"v":99}\n';
    fireEvent.change(input, { target: { value: DRAFT } });
    fireEvent.click(screen.getByTestId('content-packs-editor-save'));

    // 行内要说清「是被别处改过」，而不是一句泛泛的保存失败。
    const problem = await screen.findByTestId('content-packs-editor-problem');
    expect(problem.textContent).toContain('这份文档在打开后被别处改过，保存已取消');
    // 被拒之后草稿还在、编辑区没关：作者刚敲的内容不能白敲。
    expect((screen.getByTestId('content-packs-editor-input') as HTMLTextAreaElement).value).toBe(
      DRAFT,
    );
    expect(screen.getByTestId('content-packs-editor-dirty').textContent).toBe('有未保存的修改');

    // 「重新读取」把磁盘现状与新摘要都拉回编辑区，问题框随之消失。
    fireEvent.click(screen.getByTestId('content-packs-editor-problem-reread'));
    await waitFor(() => {
      expect(
        (screen.getByTestId('content-packs-editor-input') as HTMLTextAreaElement).value,
      ).toBe('{"v":2}\n');
    });
    expect(stub.readFile).toHaveBeenCalledTimes(2);
    expect((screen.getByTestId('content-packs-editor-sha256') as HTMLElement).textContent).toBe(
      DIGEST_A,
    );
    expect(screen.queryByTestId('content-packs-editor-problem')).toBeNull();
  });
  it('还原把草稿退回磁盘那一份，重新读取则按磁盘现状重读', async () => {
    const stub = double({ fileContents: ['{"v":1}\n', '{"v":2}\n'] });
    render(<ContentPacksPanel client={stub.client} />);

    await screen.findByTestId('content-packs-list');
    fireEvent.click(screen.getByTestId('content-packs-open-alpha-pack'));
    await screen.findByTestId('content-packs-detail');
    fireEvent.click(screen.getByTestId('content-packs-file-edit-world.yaml'));

    const input = (await screen.findByTestId('content-packs-editor-input')) as HTMLTextAreaElement;
    expect(input.value).toBe('{"v":1}\n');

    fireEvent.change(input, { target: { value: '{"v":99}\n' } });
    fireEvent.click(screen.getByTestId('content-packs-editor-revert'));
    await waitFor(() => {
      expect(
        (screen.getByTestId('content-packs-editor-input') as HTMLTextAreaElement).value,
      ).toBe('{"v":1}\n');
    });

    // 重新读取：丢掉草稿，按磁盘现状重来一次（这里桩给的是被别人改过的第二份）。
    fireEvent.change(screen.getByTestId('content-packs-editor-input'), {
      target: { value: '{"v":98}\n' },
    });
    fireEvent.click(screen.getByTestId('content-packs-editor-reread'));
    await waitFor(() => {
      expect(
        (screen.getByTestId('content-packs-editor-input') as HTMLTextAreaElement).value,
      ).toBe('{"v":2}\n');
    });
    expect(stub.readFile).toHaveBeenCalledTimes(2);
    expect(stub.writeFile).not.toHaveBeenCalled();
  });
});
