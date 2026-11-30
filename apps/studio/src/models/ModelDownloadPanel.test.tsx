/**
 * 模型下载面板：它自己负责的那四件事，在这里被逐条钉住。
 *
 * 传输、续传、哈希与安装都由宿主完成，其中每一步
 * 都在 Rust 里测过。留给这个面板的部分——也正是
 * 这些测试钉住的东西——是：它发出的请求本身（字段去空白、`u64` 以
 * 十进制字符串表示、目标缺失而非空串），进度是
 * 靠轮询读到传输结束，而不是靠一次阻塞调用，
 * 取消确实会停掉轮询循环，以及失败时始终显示
 * 后端自己的稳定错误码而不是一句笼统的话。
 *
 * 这里用 `fireEvent` 而不是 `@testing-library/user-event`，因为
 * `user-event` 不是本项目的依赖（见 `apps/studio/package.json`）。
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import {
  ModelDownloadPanel,
  type ModelDownloadClient,
  type ModelDownloadRequest,
  type ModelDownloadStatus,
} from './ModelDownloadPanel';
import { clearActionLog } from '../diagnostics/ActionLog';

/** 确定性的摘要形态文本：面板只关心它是 64 位十六进制。 */
const SHA256 = 'a'.repeat(64);
const URL = 'https://example.invalid/models/qwen.gguf';

function status(overrides: Partial<ModelDownloadStatus> = {}): ModelDownloadStatus {
  return {
    state: 'running',
    downloaded_bytes: '0',
    total_bytes: '1000',
    fraction_milli: 0,
    target_path: null,
    sha256: null,
    resumed_from_bytes: '0',
    wire_code: null,
    message: null,
    correlation_id: 'studio-0099',
    ...overrides,
  };
}

/**
 * 一个会记录调用的客户端，其记录在覆盖实现后仍然保留。
 *
 * 负责记录的包装在委派给覆盖实现*之前*先运行，这正是
 * `WorldTransferPanel.test.tsx` 记录下的教训：把覆盖实现放在最后展开
 * 会悄悄顶掉记录器，于是随后的断言从
 * 一个本身正确的面板里读到 `undefined`。
 */
function client(overrides: Partial<ModelDownloadClient> = {}) {
  const calls: { start?: ModelDownloadRequest; status: number; cancel: number } = {
    status: 0,
    cancel: 0,
  };
  const stub: ModelDownloadClient = {
    async start(request) {
      calls.start = request;
      return overrides.start ? overrides.start(request) : status();
    },
    async status() {
      calls.status += 1;
      return overrides.status ? overrides.status() : status();
    },
    async cancel() {
      calls.cancel += 1;
      return overrides.cancel ? overrides.cancel() : status({ state: 'cancelled' });
    },
  };
  return { client: stub, calls };
}

/** 像用户那样只通过事件填好这四个字段。 */
function fill(
  options: {
    readonly url?: string;
    readonly sizeBytes?: string;
    readonly sha256?: string;
    readonly target?: string;
  } = {},
): void {
  if (options.url !== undefined) {
    fireEvent.change(screen.getByTestId('model-download-url'), { target: { value: options.url } });
  }
  if (options.sizeBytes !== undefined) {
    fireEvent.change(screen.getByTestId('model-download-size'), {
      target: { value: options.sizeBytes },
    });
  }
  if (options.sha256 !== undefined) {
    fireEvent.change(screen.getByTestId('model-download-sha256'), {
      target: { value: options.sha256 },
    });
  }
  if (options.target !== undefined) {
    fireEvent.change(screen.getByTestId('model-download-target'), {
      target: { value: options.target },
    });
  }
}

function stateText(): string {
  return screen.getByTestId('model-download-state').textContent ?? '';
}

describe('ModelDownloadPanel', () => {
  it('polls to 100% and shows the installed path and digest', async () => {
    // 每次读取都返回下一份快照，因此面板必须多次询问 *status*
    // 才能走到终点。单个阻塞调用无法产生
    // 这种效果：它要么永远返回 `running`，要么卡住 webview。
    const script: ModelDownloadStatus[] = [
      status({ fraction_milli: 250, downloaded_bytes: '250' }),
      status({ fraction_milli: 500, downloaded_bytes: '500' }),
      status({
        state: 'succeeded',
        fraction_milli: 1000,
        downloaded_bytes: '1000',
        total_bytes: '1000',
        sha256: SHA256,
        target_path: 'D:/models/qwen.gguf',
        resumed_from_bytes: '128',
      }),
    ];
    let index = 0;
    const { client: c, calls } = client({
      start: async () => status({ fraction_milli: 0, downloaded_bytes: '0' }),
      status: async () => {
        const next = script[Math.min(index, script.length - 1)]!;
        index += 1;
        return next;
      },
    });

    render(<ModelDownloadPanel client={c} pollIntervalMs={1} />);
    fill({ url: URL, sizeBytes: '1000', sha256: SHA256.toUpperCase(), target: '  D:/models/qwen.gguf  ' });
    fireEvent.click(screen.getByTestId('model-download-start'));

    await waitFor(() => expect(screen.getByTestId('model-download-result')).toBeTruthy());

    // 去空白、转小写、`u64` 以文本表示：请求的形状就是契约。
    expect(calls.start).toEqual({
      url: URL,
      expected_size_bytes: '1000',
      expected_sha256: SHA256,
      target_path: 'D:/models/qwen.gguf',
    });
    // 读取不止一次：进度来自轮询，而不是仅靠 `start`。
    expect(calls.status).toBeGreaterThan(1);

    expect(screen.getByTestId('model-download-progress').textContent).toContain('100%');
    expect(screen.getByTestId('model-download-path').textContent).toBe('D:/models/qwen.gguf');
    expect(screen.getByTestId('model-download-sha256-actual').textContent).toBe(SHA256);
    expect(screen.getByTestId('model-download-resumed').textContent).toContain('128');
    expect(stateText()).toContain('已完成');
    // 下载完成不算错误：不出现代码块，也没有笼统的失败文案。
    expect(screen.queryByTestId('model-download-error')).toBeNull();
  });

  it('refuses a hash mismatch and shows the backend code, not a generic failure', async () => {
    const { client: c } = client({
      start: async () =>
        status({
          state: 'failed',
          downloaded_bytes: '1000',
          total_bytes: '1000',
          fraction_milli: 1000,
          wire_code: 'hash_mismatch',
          message: 'the downloaded file did not verify (hash_mismatch)',
        }),
    });

    render(<ModelDownloadPanel client={c} pollIntervalMs={1} />);
    fill({ url: URL, sizeBytes: '1000', sha256: SHA256 });
    fireEvent.click(screen.getByTestId('model-download-start'));

    await waitFor(() => expect(screen.getByTestId('model-download-error')).toBeTruthy());

    // The code is rendered verbatim as its own element; "下载失败" would hide the
    // 一条能把拒绝与暂时性故障区分开的事实。
    expect(screen.getByTestId('model-download-error-code').textContent).toBe('hash_mismatch');
    expect(screen.getByTestId('model-download-error-explanation').textContent).toContain('sha256');
    expect(screen.getByTestId('model-download-error-detail').textContent).toContain('hash_mismatch');
    // 拒绝不得被呈现为已安装的模型。
    expect(screen.queryByTestId('model-download-result')).toBeNull();
    expect(stateText()).toContain('已失败');
  });

  it('cancels: the reply stops the transfer and the poll loop with it', async () => {
    let samples = 0;
    const { client: c, calls } = client({
      start: async () => status({ fraction_milli: 100, downloaded_bytes: '100' }),
      // 一个乐于永远报告进度的数据源。如果
      // cancel token were missing, the state would flip back to 下载中 below.
      status: async () => {
        samples += 1;
        const milli = Math.min(900, 100 + samples * 100);
        return status({ fraction_milli: milli, downloaded_bytes: String(milli) });
      },
      cancel: async () =>
        status({ state: 'cancelled', fraction_milli: 500, downloaded_bytes: '500' }),
    });

    render(<ModelDownloadPanel client={c} pollIntervalMs={1} />);
    fill({ url: URL, sizeBytes: '1000', sha256: SHA256 });
    fireEvent.click(screen.getByTestId('model-download-start'));

    await waitFor(() => expect(stateText()).toContain('下载中'));

    fireEvent.click(screen.getByTestId('model-download-cancel'));

    await waitFor(() => expect(screen.getByTestId('model-download-cancelled')).toBeTruthy());
    expect(calls.cancel).toBe(1);
    expect(stateText()).toContain('已取消');
    // 保留下来的 `.part` 字节正是取消不算失败的原因。
    expect(screen.getByTestId('model-download-cancelled').textContent).toContain('500');
    expect(screen.queryByTestId('model-download-error')).toBeNull();
    // 没有填写目标，因此该键必须缺失而不是空串：
    // 宿主会把存在但为空的路径当成一条真实（非法）路径。
    expect(calls.start).toBeTruthy();
    expect(Object.prototype.hasOwnProperty.call(calls.start, 'target_path')).toBe(false);

    // 给循环几个时间片，让它（错误地）复活传输。
    await new Promise((resolve) => {
      setTimeout(resolve, 30);
    });
    expect(screen.getByTestId('model-download-cancelled')).toBeTruthy();
    expect(stateText()).toContain('已取消');
  });

  it('refuses an empty URL locally and never calls the client', async () => {
    const { client: c, calls } = client();

    render(<ModelDownloadPanel client={c} pollIntervalMs={1} />);
    // 全部为空：这是面板自身的拒绝，发生在任何 IPC 之前。
    fireEvent.click(screen.getByTestId('model-download-start'));

    await waitFor(() => expect(screen.getByTestId('model-download-error')).toBeTruthy());
    expect(screen.getByTestId('model-download-error-code').textContent).toBe('invalid_url');
    expect(calls.start).toBeUndefined();
    expect(calls.status).toBe(0);
    expect(calls.cancel).toBe(0);
    expect(stateText()).toContain('已失败');
  });

  it('shows the code of a rejected command and normalises an upper-case code', async () => {
    const { client: c } = client({
      start: async () => {
        // `ApiError` 信封的形状：一个全大写蛇形的 `code`。而该
        // 错误码目录按不区分大小写匹配，于是一套词表同时覆盖
        // model-client 的错误码与契约里的错误码。
        throw {
          code: 'INSUFFICIENT_SPACE',
          message: 'not enough space for the download',
          correlation_id: 'studio-0099',
        };
      },
    });

    render(<ModelDownloadPanel client={c} pollIntervalMs={1} />);
    fill({ url: URL, sizeBytes: '1000', sha256: SHA256 });
    fireEvent.click(screen.getByTestId('model-download-start'));

    await waitFor(() => expect(screen.getByTestId('model-download-error')).toBeTruthy());
    // 原始错误码按收到的样子显示（保留大写），而文案
    // 取自 `insufficient_space` 那一条。
    expect(screen.getByTestId('model-download-error-code').textContent).toBe('INSUFFICIENT_SPACE');
    expect(screen.getByTestId('model-download-error-explanation').textContent).toContain('磁盘');
    expect(screen.getByTestId('model-download-error-correlation').textContent).toContain(
      'studio-0099',
    );
    expect(screen.queryByTestId('model-download-result')).toBeNull();
  });

  it('says "unreported" rather than inventing a code when the host sent none', async () => {
    const { client: c } = client({
      start: async () => {
        throw new Error('something went wrong');
      },
    });

    render(<ModelDownloadPanel client={c} pollIntervalMs={1} />);
    fill({ url: URL, sizeBytes: '1000', sha256: SHA256 });
    fireEvent.click(screen.getByTestId('model-download-start'));

    await waitFor(() => expect(screen.getByTestId('model-download-error')).toBeTruthy());
    // 不是“失败”：显示 `unreported` 指向的是缺失的
    // 宿主/面板契约，那是一个可修的 bug，而不是死路。
    expect(screen.getByTestId('model-download-error-code').textContent).toBe('unreported');
    expect(screen.getByTestId('model-download-error-detail').textContent).toContain(
      'something went wrong',
    );
  });
});

/**
 * 离线性、停滞检测、模型库与操作日志 —— 这次改造新增的四件事。
 *
 * 每一条都对应一种「界面看起来在工作、其实没有」的情形：
 *
 *   1. 离线时按下开始，只会在几秒后拿到一个注定的传输失败（流量、时间都白花）；
 *   2. 连接卡住时进度条停在某一格，不说明它是「还在慢慢走」还是「已经死了」；
 *   3. 「已安装」如果只是界面上的一句话，用户无法知道盘上到底有什么；
 *   4. 成功之后不留下任何可回看的记录，事后只能靠记忆复述「刚才装了什么」。
 *
 * 三条刻意的边界也一并钉住：面板**不假装**扫过磁盘（模型库只列本次会话真实发生过的下载）、
 * 量化是**从文件名推断**的（推不出就写未标注）、停滞时**不替用户取消**（取消是不可逆的选择）。
 */
describe('ModelDownloadPanel: offline, stall and the model library', () => {
  beforeEach(() => {
    clearActionLog();
  });

  afterEach(() => {
    // jsdom 默认在线；离线用例改的是 navigator.onLine，必须还原，否则会污染后面的文件。
    Object.defineProperty(navigator, 'onLine', { value: true, configurable: true });
  });

  function goOffline(): void {
    Object.defineProperty(navigator, 'onLine', { value: false, configurable: true });
  }

  it('refuses to start while offline and says why, instead of waiting for a doomed transfer', async () => {
    goOffline();
    const { client: c, calls } = client();

    render(<ModelDownloadPanel client={c} pollIntervalMs={1} />);

    const banner = await waitFor(() => screen.getByTestId('model-download-offline'));
    expect(banner.textContent).toContain('当前没有网络连接');
    // 说明里要写清「已经下来的字节还在盘上」，否则用户会以为进度被这次拒绝清掉了。
    expect(banner.textContent).toContain('续传');

    const start = screen.getByTestId('model-download-start') as HTMLButtonElement;
    expect(start.disabled).toBe(true);

    // 即使点上去，也不许到达宿主：一次注定失败的请求比一句提示更贵。
    fireEvent.click(start);
    expect(calls.start).toBeUndefined();
    expect(calls.status).toBe(0);
  });

  it('comes back by itself when the connection returns, without a reload', async () => {
    goOffline();
    const { client: c } = client();
    render(<ModelDownloadPanel client={c} pollIntervalMs={1} />);

    await waitFor(() => expect(screen.getByTestId('model-download-offline')).toBeTruthy());

    Object.defineProperty(navigator, 'onLine', { value: true, configurable: true });
    fireEvent(window, new Event('online'));

    await waitFor(() => expect(screen.queryByTestId('model-download-offline')).toBeNull());
    expect((screen.getByTestId('model-download-start') as HTMLButtonElement).disabled).toBe(false);
  });

  it('reports a stalled transfer instead of leaving the progress bar silently frozen', async () => {
    // 每次都回同一个字节数：这正是「连上了、但不动了」的形状。
    const { client: c, calls } = client({
      status: async () => status({ downloaded_bytes: '500', fraction_milli: 500 }),
    });

    render(<ModelDownloadPanel client={c} pollIntervalMs={1} />);
    fill({ url: URL, sizeBytes: '1000', sha256: SHA256 });
    fireEvent.click(screen.getByTestId('model-download-start'));

    await waitFor(() => expect(screen.getByTestId('model-download-stalled')).toBeTruthy());
    const stalled = screen.getByTestId('model-download-stalled').textContent ?? '';
    expect(stalled).toContain('500');
    expect(stalled).toContain('没有变化');
    // 提示必须给出两个可执行的选择，而不是只说「卡住了」。
    expect(screen.getByTestId('model-download-stalled-retry')).toBeTruthy();
    // 面板自己不取消：取消是不可逆的选择，要由用户按下。
    expect(calls.cancel).toBe(0);
    expect(calls.status).toBeGreaterThan(1);
  });

  it('lists a finished download under 已安装 with the quantization read from its file name', async () => {
    const sequence: ModelDownloadStatus[] = [
      status({ downloaded_bytes: '524288', fraction_milli: 500, total_bytes: '1048576' }),
      status({
        state: 'succeeded',
        downloaded_bytes: '1048576',
        total_bytes: '1048576',
        fraction_milli: 1000,
        target_path: 'D:/models/qwen2.5-7b-q4_k_m.gguf',
        sha256: SHA256,
        resumed_from_bytes: '128',
      }),
    ];
    let reads = 0;
    const { client: c } = client({
      start: async () => sequence[0],
      status: async () => sequence[Math.min(reads++, sequence.length - 1)],
    });

    render(<ModelDownloadPanel client={c} pollIntervalMs={1} />);
    fill({ url: URL, sizeBytes: '1048576', sha256: SHA256 });
    fireEvent.click(screen.getByTestId('model-download-start'));

    await waitFor(() => expect(screen.getByTestId('model-library-installed-0')).toBeTruthy());
    // 名字取的是真会落在盘上的那个文件名，而不是 URL 末段。
    expect(screen.getByTestId('model-library-installed-0-name').textContent).toBe(
      'qwen2.5-7b-q4_k_m.gguf',
    );
    const quant = screen.getByTestId('model-library-installed-0-quant').textContent ?? '';
    expect(quant).toContain('Q4_K_M');
    // 「由文件名推断」不是废话：它是这条信息的可信度来源。
    expect(quant).toContain('由文件名推断');
    expect(screen.getByTestId('model-library-installed-0-size').textContent).toContain('≈ 1.0 MiB');
    expect(screen.getByTestId('model-library-installed-0-status').textContent).toContain('已完成');
    expect(screen.queryByTestId('model-library-installed-empty')).toBeNull();

    // 成功之后留一条可回看的记录：事后不必靠记忆复述装了哪个文件。
    await waitFor(() =>
      expect(screen.getByTestId('action-log-entry-0-title').textContent).toContain('模型下载完成'),
    );
    expect(screen.getByTestId('action-log-entry-0-detail').textContent).toContain(
      'qwen2.5-7b-q4_k_m.gguf',
    );
  });

  it('keeps a failed download under 可下载 and retries it with the same fields', async () => {
    let starts = 0;
    const { client: c } = client({
      start: async () => {
        starts += 1;
        return status({ state: 'failed', wire_code: 'hash_mismatch', message: 'sha256 mismatch' });
      },
    });

    render(<ModelDownloadPanel client={c} pollIntervalMs={1} />);
    fill({ url: URL, sizeBytes: '1000', sha256: SHA256, target: 'D:/models/broken.gguf' });
    fireEvent.click(screen.getByTestId('model-download-start'));

    await waitFor(() => expect(screen.getByTestId('model-library-available-0')).toBeTruthy());
    expect(screen.getByTestId('model-library-available-0-status').textContent).toContain(
      'hash_mismatch',
    );
    // 文件名里没有量化标记时必须直说「未标注」，不能猜一个。
    expect(screen.getByTestId('model-library-available-0-quant').textContent).toContain('未标注');

    fireEvent.click(screen.getByTestId('model-library-retry-0'));
    await waitFor(() => expect(starts).toBe(2));
    // 重试走的是同一条下载路径，表单里仍然是那次失败的目标文件。
    expect(screen.getByTestId('model-download-state').textContent).toContain('已失败');
    expect((screen.getByTestId('model-download-target') as HTMLInputElement).value).toBe(
      'D:/models/broken.gguf',
    );
  });
});
