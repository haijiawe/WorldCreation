/**
 * 下载的**状态机**：一次传输从「按下开始」到「成功 / 失败 / 取消」的全部时序与不变量。
 *
 * 为什么单列一个文件，而且它仍然是这一页最大的一个文件：这一段是一组**互相咬合的时序
 * 约束**，拆开就会失去可读性。具体来说，下面四件事必须同时成立才没有 bug：
 *
 *   1. 一次用户动作（开始 / 重试 / 取消 / 卸载）会作废所有在途的轮询答案 —— 靠
 *      `tokenRef` 单调递增。少了它，按下取消之后一个排队的 `running` 采样会让进度条
 *      继续爬（`ModelDownloadPanel.test.tsx` 里有一条用例专门钉这个）。
 *   2. 停滞判定需要跨采样携带「同一字节数连续出现几次」的游标 —— 属于 `stallRef`。
 *   3. 一次成功只能记一条操作日志，而 `start` 的返回值与第一次 `poll` 可能是同一份快照 ——
 *      靠 `loggedTokenRef` 去重。
 *   4. 模型库里的一条记录要在整个生命周期里被增量更新（状态、字节数、失败码、宿主报告的
 *      落盘路径），所以条目 id 与「当前这一轮是谁」是同一件事。
 *
 * 把它们放进一个 hook，是为了让「谁在什么时候可以写状态」只有一个答案；拆成几个 hook
 * 只会让这四个 ref 变成跨文件的约定。渲染一行都不在这里（`DownloadSourceForm.tsx` /
 * `DownloadStatus.tsx` / `ModelLibrary.tsx`），所以这个文件大的是**时序**，不是 JSX。
 *
 * 这里刻意**不用** `useCallback`：这几个函数都只写 ref 与稳定的 setter，没有需要缓存的身份，
 * 而不缓存就不存在「闭包里是上一帧的字段」这种要人推理的失效方式。
 *
 * 轮询而非事件、以及「失败必须带 wire code」这两条设计理由，写在 `ModelDownloadPanel.tsx`
 * 的文件头注释里（保持原样）。
 */
import { useEffect, useRef, useState } from 'react';

import { recordAction } from '../diagnostics/ActionLog';
import { explainModelFailure, failureFromStatus, UNREPORTED_CODE } from './failureCopy';
import type { ModelDownloadFailure } from './failureCopy';
import type { LibraryEntry } from './libraryEntry';
import { IDLE_STATUS } from './protocol';
import type { ModelDownloadClient, ModelDownloadRequest, ModelDownloadStatus } from './protocol';
import { EMPTY_FORM_FIELDS, validateDownloadFields } from './validation';
import type { DownloadFields, ModelFormFields } from './validation';

/**
 * 采样到多少次「字节数没变」才提示停滞。
 *
 * 默认 400ms 一次轮询，所以 20 次约等于 8 秒没有收到任何一个字节。选这个数的理由：
 * 一个几 GB 的下载在慢链路上掉到几 KB/s 是正常的，8 秒足以把「慢」和「卡死」分开，
 * 又短到用户不会在真正卡住时无所事事地等一分钟。
 */
export const STALL_SAMPLES = 20;

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => {
    setTimeout(resolve, ms);
  });
}

/**
 * 浏览器上下线状态。
 *
 * `navigator.onLine` 只表示「有没有网络接口」，不表示能不能连上模型源站 —— 所以它只
 * 用来避免一种确定的浪费：离线时按下开始，等一个注定的传输失败。真正的可达性仍然由
 * 传输结果说话。
 */
function useOnlineStatus(): boolean {
  const read = (): boolean => (typeof navigator === 'undefined' ? true : navigator.onLine);
  const [online, setOnline] = useState<boolean>(read);
  useEffect(() => {
    if (typeof window === 'undefined') {
      return;
    }
    const update = (): void => setOnline(read());
    window.addEventListener('online', update);
    window.addEventListener('offline', update);
    return () => {
      window.removeEventListener('online', update);
      window.removeEventListener('offline', update);
    };
  }, []);
  return online;
}

/** 表单值与已 trim 的请求值之间唯一的转换点。 */
function trimFields(fields: ModelFormFields): DownloadFields {
  return {
    url: fields.url.trim(),
    sizeBytes: fields.sizeBytes.trim(),
    // 小写化：`verify_model_file` 本来就会归一小写，发一种规范形式让支持粘贴与宿主
    // 日志可直接比对。
    sha256: fields.sha256.trim().toLowerCase(),
    targetPath: fields.targetPath.trim(),
  };
}

/** 面板需要的一切，一次给全 —— 渲染层不认识 ref，也不需要认识。 */
export interface ModelDownloadController {
  readonly fields: ModelFormFields;
  readonly setField: (name: keyof ModelFormFields, value: string) => void;
  readonly status: ModelDownloadStatus;
  readonly failure: ModelDownloadFailure | null;
  readonly library: readonly LibraryEntry[];
  readonly stalled: boolean;
  readonly online: boolean;
  /** 有一条传输正在进行：开始按钮与「重试这一条」都按它禁用。 */
  readonly busy: boolean;
  readonly start: () => Promise<void>;
  readonly retry: (entry: LibraryEntry) => Promise<void>;
  /** 停滞提示里那颗「重试」：先停掉卡住的那一次，再用同一条记录重来。 */
  readonly restartStalled: () => Promise<void>;
  readonly cancel: () => Promise<void>;
}

export function useModelDownload(
  client: ModelDownloadClient,
  pollIntervalMs: number,
): ModelDownloadController {
  const [fields, setFields] = useState<ModelFormFields>(EMPTY_FORM_FIELDS);
  const [status, setStatus] = useState<ModelDownloadStatus>(IDLE_STATUS);
  const [failure, setFailure] = useState<ModelDownloadFailure | null>(null);
  const [library, setLibrary] = useState<readonly LibraryEntry[]>([]);
  const [stalled, setStalled] = useState(false);
  const online = useOnlineStatus();

  /**
   * 让「我这一轮是谁」显式化的令牌。
   *
   * 轮询循环是向 React state 写入的异步代码，三件事会让迟到的答案变错：取消、第二次
   * 开始、卸载。它们各自 bump 令牌，所以用户动作发生时已在途的状态会被丢掉，而不是
   * 覆盖较新的真相。没有它，按下停止之后一个排队的 `running` 采样会让进度条继续爬。
   */
  const tokenRef = useRef(0);
  const aliveRef = useRef(true);
  /** 当前这一轮对应的模型库条目 id；`null` 表示还没有开始过。 */
  const entryIdRef = useRef<number | null>(null);
  const nextEntryIdRef = useRef(1);
  /** 已经记过日志的那一轮，避免 start 与第一次 poll 为同一次成功记两条。 */
  const loggedTokenRef = useRef<number | null>(null);
  /** 停滞检测的游标：上一次的字节数 + 连续未变的次数。 */
  const stallRef = useRef<{ readonly bytes: string | null; readonly count: number }>({
    bytes: null,
    count: 0,
  });

  useEffect(() => {
    aliveRef.current = true;
    return () => {
      aliveRef.current = false;
      tokenRef.current += 1;
    };
  }, []);

  const isCurrent = (token: number): boolean => aliveRef.current && tokenRef.current === token;

  const upsertEntry = (id: number, patch: Partial<LibraryEntry>): void => {
    setLibrary((previous) =>
      previous.map((entry) => (entry.id === id ? { ...entry, ...patch } : entry)),
    );
  };

  const applyStatus = (token: number, next: ModelDownloadStatus): void => {
    if (!isCurrent(token)) {
      return;
    }
    setStatus(next);
    // 成功或取消的清空上一次解释；失败一定自带码，所以错误块永远不会没有码。
    setFailure(next.state === 'failed' ? failureFromStatus(next) : null);

    const entryId = entryIdRef.current;
    if (entryId !== null) {
      upsertEntry(entryId, {
        state: next.state,
        downloadedBytes: next.downloaded_bytes,
        sha256: next.sha256,
        failureCode: next.state === 'failed' ? (next.wire_code ?? UNREPORTED_CODE) : null,
        // 宿主报告的落盘路径比表单里那个更权威：表单留空时是宿主自己挑的名字；即使填了，
        // 也只有宿主知道最后写到哪。不吸收它，「已安装」栏就会显示 URL 末段 —— 一个盘上
        // 并不存在的文件名。
        ...(next.target_path === null ? {} : { targetPath: next.target_path }),
      });
    }

    // 停滞：同一字节数连着来太多次，说明链路没有在推进。只提示，不自动取消 ——
    // 自动放弃一个传了几 GB 的下载，比让用户多等一会儿更糟。
    if (next.state === 'running') {
      const previous = stallRef.current;
      if (previous.bytes === next.downloaded_bytes) {
        const count = previous.count + 1;
        stallRef.current = { bytes: next.downloaded_bytes, count };
        if (count + 1 >= STALL_SAMPLES) {
          setStalled(true);
        }
      } else {
        stallRef.current = { bytes: next.downloaded_bytes, count: 0 };
        setStalled(false);
      }
    } else {
      stallRef.current = { bytes: null, count: 0 };
      setStalled(false);
    }

    if (next.state === 'succeeded' && loggedTokenRef.current !== token) {
      loggedTokenRef.current = token;
      recordAction({
        scope: 'models',
        title: '模型下载完成并通过 sha256 校验',
        detail: `${next.target_path ?? '（后端没有报告路径）'} · ${next.downloaded_bytes} 字节`,
      });
    }
  };

  /**
   * 读状态直到传输不再是 running。
   *
   * 第一次读是立即发生的（不是等一个间隔）：`start` 返回时就已经完成的下载要马上渲染
   * 结果。一次**状态读取**失败也报成失败 —— 另一个选择是一根冻在最后一格的进度条，
   * 那和「挂住的传输」无法区分，用户没有任何可动作的信息。
   */
  const poll = async (token: number): Promise<void> => {
    for (;;) {
      let next: ModelDownloadStatus;
      try {
        next = await client.status();
      } catch (error: unknown) {
        if (!isCurrent(token)) {
          return;
        }
        tokenRef.current += 1;
        const explained = explainModelFailure(error);
        setFailure(explained);
        setStatus((current) => ({ ...current, state: 'failed' }));
        const entryId = entryIdRef.current;
        if (entryId !== null) {
          upsertEntry(entryId, { state: 'failed', failureCode: explained.code });
        }
        return;
      }
      applyStatus(token, next);
      if (next.state !== 'running') {
        return;
      }
      await delay(pollIntervalMs);
      if (!isCurrent(token)) {
        return;
      }
    }
  };

  /**
   * 真正开始一次下载：先本地校验、再看在线状态，最后才碰宿主。
   *
   * `entryId` 为 `null` 时新建一条模型库记录，否则复用那一条（重试）。重试复用而不是
   * 新建，是因为同一个模型失败两次不该在栏里堆成两个条目。
   */
  const begin = async (values: DownloadFields, entryId: number | null): Promise<void> => {
    const local = validateDownloadFields(values.url, values.sizeBytes, values.sha256);
    if (local !== null) {
      // 完全不动宿主：一个空字段或坏摘要是面板自己的拒绝，假装问一趟就是伪造往返。
      setFailure(local);
      setStatus({ ...IDLE_STATUS, state: 'failed' });
      return;
    }

    if (!online) {
      // 离线时也走本地拒绝，而不是让宿主去撞一个注定的传输失败：错误码仍然是后端
      // 词汇表里的 `offline`，不编一个新词。
      setFailure(
        explainModelFailure({ wire_code: 'offline', message: 'navigator.onLine is false' }),
      );
      setStatus({ ...IDLE_STATUS, state: 'failed' });
      return;
    }

    const token = tokenRef.current + 1;
    tokenRef.current = token;
    stallRef.current = { bytes: null, count: 0 };
    setStalled(false);
    setFailure(null);
    setStatus({ ...IDLE_STATUS, state: 'running' });

    let id = entryId;
    if (id === null) {
      id = nextEntryIdRef.current;
      nextEntryIdRef.current += 1;
    }
    entryIdRef.current = id;
    const entry: LibraryEntry = {
      id,
      url: values.url,
      expectedSize: values.sizeBytes,
      expectedSha: values.sha256,
      targetPath: values.targetPath.length === 0 ? null : values.targetPath,
      state: 'running',
      downloadedBytes: '0',
      sha256: null,
      failureCode: null,
    };
    setLibrary((previous) =>
      previous.some((item) => item.id === id)
        ? previous.map((item) => (item.id === id ? entry : item))
        : [entry, ...previous],
    );

    const request: ModelDownloadRequest = {
      url: values.url,
      expected_size_bytes: values.sizeBytes,
      expected_sha256: values.sha256,
      ...(values.targetPath.length === 0 ? {} : { target_path: values.targetPath }),
    };

    let first: ModelDownloadStatus;
    try {
      first = await client.start(request);
    } catch (error: unknown) {
      if (!isCurrent(token)) {
        return;
      }
      const explained = explainModelFailure(error);
      setFailure(explained);
      setStatus((current) => ({ ...current, state: 'failed' }));
      upsertEntry(id, { state: 'failed', failureCode: explained.code });
      return;
    }

    applyStatus(token, first);
    if (first.state === 'running') {
      await poll(token);
    }
  };

  const setField = (name: keyof ModelFormFields, value: string): void => {
    setFields((current) => ({ ...current, [name]: value }));
  };

  const start = async (): Promise<void> => {
    if (status.state === 'running') {
      return;
    }
    await begin(trimFields(fields), null);
  };

  /** 从模型库重试一条：把它的四个输入填回表单，并用同一条记录继续。 */
  const retry = async (entry: LibraryEntry): Promise<void> => {
    if (status.state === 'running') {
      return;
    }
    const restored: ModelFormFields = {
      url: entry.url,
      sizeBytes: entry.expectedSize,
      sha256: entry.expectedSha,
      targetPath: entry.targetPath ?? '',
    };
    setFields(restored);
    await begin(trimFields(restored), entry.id);
  };

  /**
   * 停滞提示里的「重试」。
   *
   * 必须先停掉卡住的那一次：宿主一个进程只接受一次下载（`model_download` 的注释写明了
   * 第二次开始会被拒绝），所以「直接再 start 一次」只会拿到一个拒绝，而用户按下这颗按钮
   * 想要的是「别再等了，重来一次」。取消失败也继续重来 —— 面板不该因为一次 cancel 拒绝
   * 就把用户锁在停滞状态里；随后 `begin` 会用新令牌接管所有状态写入。
   */
  const restartStalled = async (): Promise<void> => {
    // 先作废在途轮询，否则它可能在取消之后、重来之前写进一个 running 采样。
    tokenRef.current += 1;
    try {
      await client.cancel();
    } catch {
      // 有意吞掉：这次取消只是一次「让开」，真正的结果由下面的 begin 报告。
    }
    await begin(trimFields(fields), entryIdRef.current);
  };

  const cancel = async (): Promise<void> => {
    if (status.state !== 'running') {
      return;
    }
    // 先 bump 令牌，阻止轮询循环写入一个已在途的 `running` 采样；下面的回复才是权威
    // 答案，它在新令牌下落盘。
    const token = tokenRef.current + 1;
    tokenRef.current = token;
    setStalled(false);

    try {
      applyStatus(token, await client.cancel());
    } catch (error: unknown) {
      if (!isCurrent(token)) {
        return;
      }
      // 取消本身失败了，所以传输的真实状态未知；面板如实说出来，而不是假定它停了。
      const explained = explainModelFailure(error);
      setFailure(explained);
      setStatus((current) => ({ ...current, state: 'failed' }));
      const entryId = entryIdRef.current;
      if (entryId !== null) {
        upsertEntry(entryId, { state: 'failed', failureCode: explained.code });
      }
    }
  };

  return {
    fields,
    setField,
    status,
    failure,
    library,
    stalled,
    online,
    busy: status.state === 'running',
    start,
    retry,
    restartStalled,
    cancel,
  };
}
