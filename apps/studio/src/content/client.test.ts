/**
 * 内容包传输层的测试（JOB-0106）。
 *
 * 这一组的职责只有一个：钉住**线上形状**。面板测试注入的是桩，所以「界面能跑」并不
 * 等于「十条命令接对了」——命令名、snake_case 的载荷键、可省字段省掉之后长什么样，
 * 只有在这一层看得见。载荷键写错时宿主只会报「缺少参数」或干脆拿到 `null`，
 * 那种错误不应该在联调现场才被发现。
 *
 * 另一半是**解码**：宿主回来的数据与契约不符时（字节数不是十进制字符串、摘要不是
 * 十六进制、列表少了 rejected）必须报错，而不是把读不准的数据当成「包是好的」。
 */
import { invoke } from '@tauri-apps/api/core';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { ErrorCode } from '@worldcreation/contracts';

import {
  CREATE_CONTENT_PACK_COMMAND,
  CREATE_WORLD_COMMAND,
  DELETE_CONTENT_PACK_COMMAND,
  EXPORT_CONTENT_PACK_COMMAND,
  IMPORT_CONTENT_PACK_COMMAND,
  LIST_CONTENT_PACKS_COMMAND,
  READ_CONTENT_PACK_COMMAND,
  READ_CONTENT_PACK_FILE_COMMAND,
  REASON_INVALID_PACK_ID,
  REASON_INVALID_PACK_PATH,
  REASON_PACK_MANIFEST_READ_ONLY,
  VERIFY_CONTENT_PACK_COMMAND,
  WRITE_CONTENT_PACK_FILE_COMMAND,
  ContentPackDecodeError,
  ContentPackRequestError,
  createTauriContentPackClient,
  isValidPackId,
  parseContentPackFileContent,
  parseContentPackFileWriteResult,
  parseContentPackList,
} from './client';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const invokeMock = vi.mocked(invoke);

const DIGEST = 'a'.repeat(64);

function summary(packId = 'alpha-pack') {
  return {
    pack_id: packId,
    dataset_version: 1,
    content_hash: DIGEST,
    origin: 'user',
    file_count: 2,
    total_bytes: '1024',
  };
}

function detail(packId = 'alpha-pack') {
  return {
    summary: summary(packId),
    files: [{ path: 'manifest.json', sha256: DIGEST, bytes: '128' }],
    verification: {
      declared_content_hash: DIGEST,
      listing_content_hash: DIGEST,
      actual_content_hash: DIGEST,
      matches: true,
      listed_files: 2,
      actual_files: 2,
      declared_total_bytes: '1024',
      actual_total_bytes: '1024',
      problems: [],
    },
  };
}

beforeEach(() => {
  invokeMock.mockReset();
});

describe('内容包传输层 / 线上形状', () => {
  it('list_content_packs 不带任何参数', async () => {
    invokeMock.mockResolvedValue({ packs: [summary()], rejected: [] });

    const answer = await createTauriContentPackClient().list();

    expect(invokeMock).toHaveBeenCalledWith(LIST_CONTENT_PACKS_COMMAND);
    expect(answer.packs).toHaveLength(1);
  });

  it('read / delete / verify 只带 pack_id', async () => {
    invokeMock.mockResolvedValue(detail());
    await createTauriContentPackClient().read('alpha-pack');
    expect(invokeMock).toHaveBeenCalledWith(READ_CONTENT_PACK_COMMAND, { pack_id: 'alpha-pack' });

    invokeMock.mockResolvedValue(summary());
    await createTauriContentPackClient().remove('alpha-pack');
    expect(invokeMock).toHaveBeenCalledWith(DELETE_CONTENT_PACK_COMMAND, {
      pack_id: 'alpha-pack',
    });

    invokeMock.mockResolvedValue(detail().verification);
    await createTauriContentPackClient().verify('alpha-pack');
    expect(invokeMock).toHaveBeenCalledWith(VERIFY_CONTENT_PACK_COMMAND, {
      pack_id: 'alpha-pack',
    });
  });

  it('create_content_pack 带 pack_id 与 source', async () => {
    invokeMock.mockResolvedValue(detail('new-pack'));

    await createTauriContentPackClient().create({ packId: 'new-pack', source: 'blank' });

    expect(invokeMock).toHaveBeenCalledWith(CREATE_CONTENT_PACK_COMMAND, {
      pack_id: 'new-pack',
      source: 'blank',
    });
  });

  it('import 省略 pack_id 时不发这个键，省略时宿主用归档文件名', async () => {
    invokeMock.mockResolvedValue(detail('imported'));

    await createTauriContentPackClient().importArchive({ source: 'D:/a/b.wcpack.zip' });
    expect(invokeMock).toHaveBeenCalledWith(IMPORT_CONTENT_PACK_COMMAND, {
      source: 'D:/a/b.wcpack.zip',
    });

    invokeMock.mockClear();
    await createTauriContentPackClient().importArchive({
      source: 'D:/a/b.wcpack.zip',
      packId: 'named-pack',
    });
    expect(invokeMock).toHaveBeenCalledWith(IMPORT_CONTENT_PACK_COMMAND, {
      source: 'D:/a/b.wcpack.zip',
      pack_id: 'named-pack',
    });
  });

  it('export 带 pack_id 与 destination', async () => {
    invokeMock.mockResolvedValue({
      pack_id: 'alpha-pack',
      archive_path: 'D:/out/alpha-pack.wcpack.zip',
      file_count: 2,
      bytes_written: '1024',
      content_hash: DIGEST,
      correlation_id: 'corr-1',
    });

    await createTauriContentPackClient().exportArchive({
      packId: 'alpha-pack',
      destination: 'D:/out/alpha-pack.wcpack.zip',
    });

    expect(invokeMock).toHaveBeenCalledWith(EXPORT_CONTENT_PACK_COMMAND, {
      pack_id: 'alpha-pack',
      destination: 'D:/out/alpha-pack.wcpack.zip',
    });
  });

  it('create_world 只带四个可传字段，留空的 name 不发出去', async () => {
    invokeMock.mockResolvedValue({
      world_id: '00112233445566778899aabbccddeeff',
      name: '新大陆',
      tick: '0',
      revision: '1',
      directory: 'D:/w/0011',
      content_pack: 'alpha-pack',
      content_origin: 'user',
      state_hash: DIGEST,
      correlation_id: 'corr-world-1',
    });

    await createTauriContentPackClient().createWorld({
      archetype: 'realistic_earth',
      seed: '7',
      name: '   ',
      contentPack: 'alpha-pack',
    });

    expect(invokeMock).toHaveBeenCalledWith(CREATE_WORLD_COMMAND, {
      archetype: 'realistic_earth',
      seed: '7',
      content_pack: 'alpha-pack',
    });
  });

  it('内置包直接传 builtin，不用走包名规则', async () => {
    invokeMock.mockResolvedValue({
      world_id: '00112233445566778899aabbccddeeff',
      name: '新大陆',
      tick: '0',
      revision: '1',
      directory: 'D:/w/0011',
      content_pack: 'builtin',
      content_origin: 'builtin',
      state_hash: DIGEST,
      correlation_id: 'corr-world-2',
    });

    await createTauriContentPackClient().createWorld({
      archetype: 'custom',
      seed: 'seed-1',
      contentPack: 'builtin',
    });

    expect(invokeMock).toHaveBeenCalledWith(CREATE_WORLD_COMMAND, {
      archetype: 'custom',
      seed: 'seed-1',
      content_pack: 'builtin',
    });
  });

  it('不合法的包名在 invoke 之前就被拒绝，一次往返都不花', async () => {
    await expect(createTauriContentPackClient().read('中文包')).rejects.toBeInstanceOf(
      ContentPackRequestError,
    );
    await expect(createTauriContentPackClient().read('')).rejects.toBeInstanceOf(
      ContentPackRequestError,
    );
    // 超过 64 字节的名字同样拦在本地：宿主那边也是这条规则，先拦省一次日志噪音。
    await expect(
      createTauriContentPackClient().read('a'.repeat(65)),
    ).rejects.toBeInstanceOf(ContentPackRequestError);

    const refusal = await createTauriContentPackClient()
      .read('中文包')
      .catch((error: unknown) => error);
    expect(refusal).toBeInstanceOf(ContentPackRequestError);
    expect((refusal as ContentPackRequestError).reason).toBe(REASON_INVALID_PACK_ID);
    expect((refusal as ContentPackRequestError).code).toBe(ErrorCode.InvalidArgument);
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('包名规则与后端一致：字母数字连字符下划线，最长 64 字节', () => {
    expect(isValidPackId('my-pack_01')).toBe(true);
    expect(isValidPackId('A'.repeat(64))).toBe(true);
    expect(isValidPackId('A'.repeat(65))).toBe(false);
    expect(isValidPackId('has space')).toBe(false);
    expect(isValidPackId('has/slash')).toBe(false);
    expect(isValidPackId('has.dot')).toBe(false);
    expect(isValidPackId('')).toBe(false);
  });

  it('read_content_pack_file 带 pack_id 与 path，读回原文与字节事实', async () => {
    invokeMock.mockResolvedValue({
      pack_id: 'alpha-pack',
      path: 'rules/biosphere.json',
      content: '{\n  "dataset_version": 1\n}\n',
      bytes: '28',
      sha256: DIGEST,
    });

    const answer = await createTauriContentPackClient().readFile(
      'alpha-pack',
      'rules/biosphere.json',
    );

    expect(invokeMock).toHaveBeenCalledWith(READ_CONTENT_PACK_FILE_COMMAND, {
      pack_id: 'alpha-pack',
      path: 'rules/biosphere.json',
    });
    // 原文一个字符都不能被改写：界面上「只改一个字段」的保存要落回同一份字节。
    expect(answer.content).toBe('{\n  "dataset_version": 1\n}\n');
    expect(answer.bytes).toBe('28');
    expect(answer.sha256).toBe(DIGEST);
  });

  it('readRulesets 固定读 templates/rulesets.json，并按文档顺序给可选项', async () => {
    invokeMock.mockResolvedValue({
      pack_id: 'alpha-pack',
      path: 'templates/rulesets.json',
      content: JSON.stringify({
        dataset_version: 1,
        rulesets: [
          { id: 'standard', name_zh: '标准', rules: {} },
          { id: 'harsh', name_zh: '严酷', rules: { hunger_per_tick_bp: 100 } },
        ],
      }),
      bytes: '120',
      sha256: DIGEST,
    });

    const options = await createTauriContentPackClient().readRulesets('alpha-pack');

    expect(invokeMock).toHaveBeenCalledWith(READ_CONTENT_PACK_FILE_COMMAND, {
      pack_id: 'alpha-pack',
      path: 'templates/rulesets.json',
    });
    expect(options).toEqual([
      { id: 'standard', nameZh: '标准' },
      { id: 'harsh', nameZh: '严酷' },
    ]);
  });

  it('包里没有 rulesets 文档时返回空数组（老包是常态），其它读失败照常抛', async () => {
    invokeMock.mockRejectedValueOnce({
      code: 'INVALID_ARGUMENT',
      message: '包里没有这份文档',
      details: { reason: 'unknown-pack-file' },
    });

    await expect(createTauriContentPackClient().readRulesets('alpha-pack')).resolves.toEqual([]);

    invokeMock.mockRejectedValueOnce({
      code: 'INVALID_ARGUMENT',
      message: '没有这个内容包',
      details: { reason: 'unknown-content-pack' },
    });

    await expect(createTauriContentPackClient().readRulesets('alpha-pack')).rejects.toBeTruthy();
  });

  it('不给打开时的摘要时只带三个键（后写覆盖），并取回刚写回的那一行', async () => {
    invokeMock.mockResolvedValue({
      summary: summary(),
      files: [
        { path: 'manifest.json', sha256: DIGEST, bytes: '128' },
        { path: 'world.yaml', sha256: DIGEST, bytes: '17' },
      ],
      verification: detail().verification,
    });

    const answer = await createTauriContentPackClient().writeFile({
      packId: 'alpha-pack',
      path: 'world.yaml',
      content: '{"pack":"beta"}\n',
    });

    expect(invokeMock).toHaveBeenCalledWith(WRITE_CONTENT_PACK_FILE_COMMAND, {
      pack_id: 'alpha-pack',
      path: 'world.yaml',
      content: '{"pack":"beta"}\n',
    });
    expect(answer.file.path).toBe('world.yaml');
    expect(answer.file.bytes).toBe('17');
    expect(answer.detail.summary.pack_id).toBe('alpha-pack');
  });

  it('带了打开时的摘要就多一个 expected_sha256；空串当没给（JOB-0115）', async () => {
    invokeMock.mockResolvedValue({
      summary: summary(),
      files: [
        { path: 'manifest.json', sha256: DIGEST, bytes: '128' },
        { path: 'world.yaml', sha256: DIGEST, bytes: '2' },
      ],
      verification: detail().verification,
    });
    const client = createTauriContentPackClient();

    await client.writeFile({
      packId: 'alpha-pack',
      path: 'world.yaml',
      content: '{}',
      expectedSha256: DIGEST,
    });
    expect(invokeMock).toHaveBeenCalledWith(WRITE_CONTENT_PACK_FILE_COMMAND, {
      pack_id: 'alpha-pack',
      path: 'world.yaml',
      content: '{}',
      expected_sha256: DIGEST,
    });

    // 空串（或只有空白）等于「我不知道打开时是哪一份」：不该发一个永远对不上的摘要，
    // 否则这个功能会变成「谁都存不了」。
    invokeMock.mockClear();
    await client.writeFile({
      packId: 'alpha-pack',
      path: 'world.yaml',
      content: '{}',
      expectedSha256: '   ',
    });
    expect(invokeMock).toHaveBeenCalledWith(WRITE_CONTENT_PACK_FILE_COMMAND, {
      pack_id: 'alpha-pack',
      path: 'world.yaml',
      content: '{}',
    });
  });

  it('包内路径在本地就被拦：绝对路径、反斜杠、.. 段一次往返都不花', async () => {
    const escapes = ['../manifest.json', '/etc/passwd', 'names\\patterns.json', 'a/../b.json', ''] as const;
    for (const path of escapes) {
      const refusal = await createTauriContentPackClient()
        .readFile('alpha-pack', path)
        .catch((error: unknown) => error);
      expect(refusal, path).toBeInstanceOf(ContentPackRequestError);
      expect((refusal as ContentPackRequestError).reason, path).toBe(REASON_INVALID_PACK_PATH);
      expect((refusal as ContentPackRequestError).code, path).toBe(ErrorCode.InvalidArgument);
    }
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('manifest.json 不能在编辑器里保存：本地就拒，摘要是重算出来的', async () => {
    const refusal = await createTauriContentPackClient()
      .writeFile({ packId: 'alpha-pack', path: 'manifest.json', content: '{}' })
      .catch((error: unknown) => error);

    expect(refusal).toBeInstanceOf(ContentPackRequestError);
    expect((refusal as ContentPackRequestError).reason).toBe(REASON_PACK_MANIFEST_READ_ONLY);
    expect(invokeMock).not.toHaveBeenCalled();
  });
});

describe('内容包传输层 / 解码', () => {
  it('字节数必须是十进制字符串：`10.5 KB` 不是字节数', () => {
    expect(() =>
      parseContentPackList({ packs: [{ ...summary(), total_bytes: '10.5 KB' }], rejected: [] }),
    ).toThrow(ContentPackDecodeError);
  });

  it('摘要必须是十六进制：带盘符或空格的字符串不是摘要', () => {
    expect(() =>
      parseContentPackList({ packs: [{ ...summary(), content_hash: 'D:/x' }], rejected: [] }),
    ).toThrow(ContentPackDecodeError);
  });

  it('rejected 是契约的一部分：缺了它说明宿主与前端不是同一版', () => {
    expect(() => parseContentPackList({ packs: [summary()] })).toThrow(ContentPackDecodeError);
  });

  it('文档原文可以为空，但字节数仍必须是十进制字符串', () => {
    const empty = parseContentPackFileContent({
      pack_id: 'alpha-pack',
      path: 'templates/goods.json',
      content: '',
      bytes: '0',
      sha256: DIGEST,
    });
    expect(empty.content).toBe('');
    expect(empty.bytes).toBe('0');

    expect(() =>
      parseContentPackFileContent({
        pack_id: 'alpha-pack',
        path: 'templates/goods.json',
        content: '{}',
        bytes: '2 B',
        sha256: DIGEST,
      }),
    ).toThrow(ContentPackDecodeError);
  });

  it('写结果的详情里必须有刚写的那一行，否则说明回读的是另一份包', () => {
    const answer = parseContentPackFileWriteResult(
      {
        summary: summary(),
        files: [{ path: 'manifest.json', sha256: DIGEST, bytes: '128' }],
        verification: detail().verification,
      },
      'manifest.json',
    );
    expect(answer.file.path).toBe('manifest.json');

    expect(() =>
      parseContentPackFileWriteResult(
        {
          summary: summary(),
          files: [{ path: 'manifest.json', sha256: DIGEST, bytes: '128' }],
          verification: detail().verification,
        },
        'world.yaml',
      ),
    ).toThrow(ContentPackDecodeError);
  });
});
