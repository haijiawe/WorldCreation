/**
 * 媒体面板与传输层的测试（CAP-096）。
 *
 * 两组各有自己的重点：
 *
 *   * **传输组**钉住线上形状——参数是 snake_case、图像只带 `size`、语音只带 `voice`/`speed_milli`、
 *     解码拒绝不可能是真实产物的数据（非 `worldmedia://` 的地址、含盘符的地址、不是十进制的字节数、
 *     种类与请求不一致）。
 *   * **面板组**钉住诚实的那几条：未配置时按钮写「未配置」且点不动、点击次数为零；配置好时一次点击
 *     只调一次 `generate`；成功时地址/字节/摘要都显示出来，「复制 URL」真的写剪贴板；失败时显示的是
 *     `details.reason` 翻出来的那句话，而不是「未配置」或者一句泛泛的「出错了」。
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { invoke } from '@tauri-apps/api/core';
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';

import { REASON_MEDIA_NOT_CONFIGURED } from './client';
import {
  MEDIA_GENERATE_COMMAND,
  MEDIA_STATUS_COMMAND,
  MediaDecodeError,
  MediaRequestError,
  createTauriMediaClient,
  parseMediaAsset,
  parseMediaStatus,
  type MediaAssetDto,
  type MediaClient,
  type MediaStatusDto,
} from './client';
import { MediaPanel } from './MediaPanel';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

const invokeMock = vi.mocked(invoke);

const WORLD_ID = '00112233445566778899aabbccddeeff';
const REQUEST_DIGEST = 'a'.repeat(64);
const CONTENT_DIGEST = 'b'.repeat(64);

function asset(overrides: Partial<MediaAssetDto> = {}): MediaAssetDto {
  return {
    kind: 'image',
    url: `worldmedia://${WORLD_ID}/image/${REQUEST_DIGEST}.png`,
    request_digest: REQUEST_DIGEST,
    content_digest: CONTENT_DIGEST,
    media_type: 'image/png',
    extension: 'png',
    bytes: '20480',
    ...overrides,
  };
}

function readyStatus(overrides: Partial<MediaStatusDto> = {}): MediaStatusDto {
  return {
    ready: true,
    provider: 'api.example.test',
    detail: '媒体端点已配置：api.example.test',
    reason: null,
    ...overrides,
  };
}

function unconfiguredStatus(): MediaStatusDto {
  return {
    ready: false,
    provider: null,
    detail: '没有读到媒体端点地址或密钥',
    reason: REASON_MEDIA_NOT_CONFIGURED,
  };
}

interface Double {
  readonly client: MediaClient;
  readonly status: Mock<MediaClient['status']>;
  readonly generate: Mock<MediaClient['generate']>;
}

/** 记录型桩：每个方法都是 `vi.fn`，测试只写它关心的那一条行为。 */
function double(
  options: {
    status?: MediaStatusDto;
    statusError?: unknown;
    generated?: MediaAssetDto;
    generateError?: unknown;
  } = {},
): Double {
  const status = vi.fn<MediaClient['status']>(async () => {
    if (options.statusError !== undefined) {
      throw options.statusError;
    }
    return options.status ?? readyStatus();
  });
  const generate = vi.fn<MediaClient['generate']>(async () => {
    if (options.generateError !== undefined) {
      throw options.generateError;
    }
    return options.generated ?? asset();
  });
  return { client: { status, generate }, status, generate };
}

/** 宿主拒绝时的那三种形状之一：序列化后的 `ApiError`。 */
function rejection(reason: string, code = 'INVALID_ARGUMENT'): string {
  return JSON.stringify({
    code,
    message: 'the media endpoint refused',
    details: { reason },
    correlation_id: 'corr-media-1',
  });
}

beforeEach(() => {
  invokeMock.mockReset();
});

describe('media client / the wire shape', () => {
  it('status 只调用 media_status，并把答案解成三态', async () => {
    invokeMock.mockResolvedValue(unconfiguredStatus());

    const status = await createTauriMediaClient().status();

    expect(invokeMock).toHaveBeenCalledWith(MEDIA_STATUS_COMMAND);
    expect(status.ready).toBe(false);
    expect(status.reason).toBe(REASON_MEDIA_NOT_CONFIGURED);
  });

  it('图像请求只带 world_id / kind / prompt / size，绝不带语音字段', async () => {
    invokeMock.mockResolvedValue(asset());

    const result = await createTauriMediaClient().generate({
      worldId: WORLD_ID,
      kind: 'image',
      prompt: '雨夜的霓虹街道',
      size: '1536x1024',
      voice: 'ignored',
    });

    expect(invokeMock).toHaveBeenCalledWith(MEDIA_GENERATE_COMMAND, {
      world_id: WORLD_ID,
      kind: 'image',
      prompt: '雨夜的霓虹街道',
      size: '1536x1024',
    });
    expect(result.url.startsWith('worldmedia://')).toBe(true);
  });

  it('语音请求带 voice 与 speed_milli，且不把尺寸发过去', async () => {
    invokeMock.mockResolvedValue(
      asset({ kind: 'speech', media_type: 'audio/mpeg', extension: 'mp3', url: `worldmedia://${WORLD_ID}/speech/${REQUEST_DIGEST}.mp3` }),
    );

    await createTauriMediaClient().generate({
      worldId: WORLD_ID,
      kind: 'speech',
      prompt: '天亮了。',
      voice: 'alloy',
      speedMilli: 1200,
      size: 'ignored',
    });

    expect(invokeMock).toHaveBeenCalledWith(MEDIA_GENERATE_COMMAND, {
      world_id: WORLD_ID,
      kind: 'speech',
      prompt: '天亮了。',
      voice: 'alloy',
      speed_milli: 1200,
    });
  });

  it('空提示词在 invoke 之前就被拒绝', async () => {
    await expect(
      createTauriMediaClient().generate({ worldId: WORLD_ID, kind: 'image', prompt: '   ' }),
    ).rejects.toBeInstanceOf(MediaRequestError);
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('越界语速在 invoke 之前就被拒绝', async () => {
    await expect(
      createTauriMediaClient().generate({
        worldId: WORLD_ID,
        kind: 'speech',
        prompt: '一句话',
        speedMilli: 9000,
      }),
    ).rejects.toBeInstanceOf(MediaRequestError);
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it('拒绝一个不是 worldmedia:// 的地址', async () => {
    invokeMock.mockResolvedValue(asset({ url: 'file:///D:/WorldCreation/artifacts/image.png' }));

    await expect(
      createTauriMediaClient().generate({ worldId: WORLD_ID, kind: 'image', prompt: 'x' }),
    ).rejects.toBeInstanceOf(MediaDecodeError);
  });

  it('拒绝一个夹了盘符的地址：绝对路径不该出现在界面数据里', async () => {
    expect(() => parseMediaAsset(asset({ url: 'worldmedia://D:/media/a.png' }))).toThrow(
      MediaDecodeError,
    );
  });

  it('拒绝不是十进制字符串的字节数', () => {
    expect(() => parseMediaAsset(asset({ bytes: '20.48 KB' }))).toThrow(MediaDecodeError);
    expect(() => parseMediaAsset(asset({ bytes: '18446744073709551616' }))).toThrow(
      MediaDecodeError,
    );
  });

  it('拒绝与请求种类不一致的产物', () => {
    expect(() => parseMediaAsset(asset({ kind: 'speech' }), 'image')).toThrow(MediaDecodeError);
  });

  it('未配置却不给 reason 的状态不是「未配置」，而是读不懂', () => {
    expect(() => parseMediaStatus({ ready: false, provider: null, detail: '什么也没读到', reason: null })).toThrow(
      MediaDecodeError,
    );
  });
});

describe('media panel / 未配置时不许装作能生成', () => {
  it('端点未配置时按钮写「未配置」、禁用，且一次 generate 都不发', async () => {
    const stub = double({ status: unconfiguredStatus() });
    render(<MediaPanel client={stub.client} worldId={WORLD_ID} />);

    const button = await screen.findByTestId('media-image-generate');
    await waitFor(() => {
      expect(button.textContent).toBe('未配置');
    });
    expect(button.hasAttribute('disabled')).toBe(true);
    expect(screen.getByTestId('media-not-configured').textContent).toContain('未配置');

    fireEvent.click(button);
    fireEvent.click(screen.getByTestId('media-speech-generate'));

    expect(stub.generate).not.toHaveBeenCalled();
    expect(stub.status).toHaveBeenCalledTimes(1);
  });

  it('状态读不出来时显示失败卡，而不是把「未知」写成「未配置」', async () => {
    const stub = double({ statusError: new Error('agent store exploded') });
    render(<MediaPanel client={stub.client} worldId={WORLD_ID} />);

    await screen.findByTestId('media-status-error');
    expect(screen.queryByTestId('media-not-configured')).toBeNull();
    expect(screen.getByTestId('media-status-badge').textContent).toBe('状态读取失败');
    expect(screen.getByTestId('media-image-generate').textContent).toBe('状态未知');
  });

  it('没有选中世界时按钮禁用', async () => {
    const stub = double();
    render(<MediaPanel client={stub.client} worldId={null} />);

    const button = await screen.findByTestId('media-image-generate');
    await waitFor(() => {
      expect(button.textContent).toBe('生成图像');
    });
    expect(button.hasAttribute('disabled')).toBe(true);
    expect(screen.getByTestId('media-no-world')).toBeTruthy();
  });
});

describe('media panel / 一次点击只生成一次', () => {
  it('生成图像时把提示词与尺寸交给 client，并显示地址、字节与两个摘要', async () => {
    const stub = double();
    render(<MediaPanel client={stub.client} worldId={WORLD_ID} />);

    fireEvent.change(screen.getByTestId('media-image-prompt'), {
      target: { value: '雨夜的霓虹街道' },
    });
    fireEvent.change(screen.getByTestId('media-image-size'), { target: { value: '1536x1024' } });
    fireEvent.click(await screen.findByTestId('media-image-generate'));

    await screen.findByTestId('media-image-result');
    expect(stub.generate).toHaveBeenCalledTimes(1);
    expect(stub.generate).toHaveBeenCalledWith({
      worldId: WORLD_ID,
      kind: 'image',
      prompt: '雨夜的霓虹街道',
      size: '1536x1024',
    });
    expect(screen.getByTestId('media-image-url').textContent).toBe(asset().url);
    expect(screen.getByTestId('media-image-bytes').textContent).toContain('20480');
    expect(screen.getByTestId('media-image-request-digest').textContent).toBe(REQUEST_DIGEST);
    expect(screen.getByTestId('media-image-content-digest').textContent).toBe(CONTENT_DIGEST);
    expect(screen.getByTestId('media-image-media-type').textContent).toBe('image/png');
  });

  it('生成语音时把文本、音色与语速（数字）交给 client', async () => {
    const stub = double({
      generated: asset({
        kind: 'speech',
        media_type: 'audio/mpeg',
        extension: 'mp3',
        url: `worldmedia://${WORLD_ID}/speech/${REQUEST_DIGEST}.mp3`,
      }),
    });
    render(<MediaPanel client={stub.client} worldId={WORLD_ID} />);

    fireEvent.change(screen.getByTestId('media-speech-text'), { target: { value: '天亮了。' } });
    fireEvent.change(screen.getByTestId('media-speech-voice'), { target: { value: 'alloy' } });
    fireEvent.change(screen.getByTestId('media-speech-speed'), { target: { value: '1200' } });
    fireEvent.click(await screen.findByTestId('media-speech-generate'));

    await screen.findByTestId('media-speech-result');
    expect(stub.generate).toHaveBeenCalledWith({
      worldId: WORLD_ID,
      kind: 'speech',
      prompt: '天亮了。',
      voice: 'alloy',
      speedMilli: 1200,
    });
    expect(screen.getByTestId('media-speech-url').textContent).toContain('/speech/');
  });

  it('语速留空时交 null，让端点用默认值', async () => {
    const stub = double();
    render(<MediaPanel client={stub.client} worldId={WORLD_ID} />);

    fireEvent.change(screen.getByTestId('media-speech-text'), { target: { value: '一句话' } });
    fireEvent.click(await screen.findByTestId('media-speech-generate'));

    await waitFor(() => {
      expect(stub.generate).toHaveBeenCalledTimes(1);
    });
    expect(stub.generate.mock.calls[0]?.[0]).toMatchObject({ speedMilli: null });
  });
});

describe('media panel / 「复制 URL」与人的说明', () => {
  const original = Object.getOwnPropertyDescriptor(navigator, 'clipboard');

  afterEach(() => {
    if (original === undefined) {
      delete (navigator as { clipboard?: unknown }).clipboard;
    } else {
      Object.defineProperty(navigator, 'clipboard', original);
    }
  });

  function stubClipboard(value: unknown): void {
    Object.defineProperty(navigator, 'clipboard', { value, configurable: true });
  }

  it('「复制 URL」把地址写进剪贴板，并说已复制', async () => {
    const writeText = vi.fn(async () => undefined);
    stubClipboard({ writeText });

    const stub = double();
    render(<MediaPanel client={stub.client} worldId={WORLD_ID} />);
    fireEvent.change(screen.getByTestId('media-image-prompt'), { target: { value: '一个杯子' } });
    fireEvent.click(await screen.findByTestId('media-image-generate'));
    await screen.findByTestId('media-image-result');

    fireEvent.click(screen.getByTestId('media-image-copy'));

    await waitFor(() => {
      expect(writeText).toHaveBeenCalledWith(asset().url);
    });
    expect(screen.getByTestId('media-image-copy-state').textContent).toContain('已复制');
  });

  it('剪贴板不可用时说「请手动复制」，不假装复制成功', async () => {
    stubClipboard({
      writeText: async () => {
        throw new Error('clipboard is not allowed in this context');
      },
    });

    const stub = double();
    render(<MediaPanel client={stub.client} worldId={WORLD_ID} />);
    fireEvent.change(screen.getByTestId('media-image-prompt'), { target: { value: '一个杯子' } });
    fireEvent.click(await screen.findByTestId('media-image-generate'));
    await screen.findByTestId('media-image-result');

    fireEvent.click(screen.getByTestId('media-image-copy'));

    await waitFor(() => {
      expect(screen.getByTestId('media-image-copy-state').textContent).toContain('手动');
    });
  });

  it('未配置的拒绝显示的是原因词翻出来的那句话', async () => {
    const stub = double({ generateError: rejection(REASON_MEDIA_NOT_CONFIGURED) });
    render(<MediaPanel client={stub.client} worldId={WORLD_ID} />);

    fireEvent.change(screen.getByTestId('media-image-prompt'), { target: { value: '一个杯子' } });
    fireEvent.click(await screen.findByTestId('media-image-generate'));

    const card = await screen.findByTestId('media-image-error');
    await waitFor(() => {
      expect(card.textContent).toContain('media_provider_not_configured');
    });
    expect(screen.getByTestId('media-image-error-explanation').textContent).toContain('密钥');
    // 可重试与否要照原因词来：未配置不是「等会儿再试就好」。
    expect(screen.getByTestId('media-image-not-retryable')).toBeTruthy();
  });

  it('超时的拒绝是可重试的，并说明没有产物落盘', async () => {
    const stub = double({ generateError: rejection('media_generation_timeout', 'BACKPRESSURE') });
    render(<MediaPanel client={stub.client} worldId={WORLD_ID} />);

    fireEvent.change(screen.getByTestId('media-speech-text'), { target: { value: '一句话' } });
    fireEvent.click(await screen.findByTestId('media-speech-generate'));

    await screen.findByTestId('media-speech-error');
    expect(screen.getByTestId('media-speech-error-explanation').textContent).toContain('deadline');
    expect(screen.getByTestId('media-speech-retry')).toBeTruthy();
  });
});
