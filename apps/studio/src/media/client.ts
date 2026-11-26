/**
 * `media_status` / `media_generate` 的传输层（CAP-096）：先问端点配没配，再生成一次。
 *
 * # 为什么要有 `status`
 *
 * 生成是真的花钱、真的等上几十秒的调用。如果面板只能「点一下才知道没配密钥」，那它就是在
 * 假装自己能生成——按钮看起来可用，点下去换来一条错误。所以宿主另外提供了一条只做**配置
 * 检查**的命令 `media_status`（读 `MediaHealth`，不碰网络），面板挂载时读一次，据此决定
 * 按钮上写「生成图像」还是「未配置」。这不是探测端点是否活着，只回答「地址和密钥读到了吗」。
 *
 * # 本地 DTO，不用生成的 bindings
 *
 * `MediaAssetDto` / `MediaStatusDto` 是宿主内部类型，`packages/contracts` 的冻结类型表里没有
 * 它们（那是生成物，有 `contract.test.ts` 钉住）。这里像 `growth/client.ts` 一样自己声明接口。
 *
 * # 线上是 snake_case
 *
 * 宿主命令带 `rename_all = "snake_case"`，参数名是 `world_id` 而不是 `worldId`。camelCase 的键
 * 不会当场报错：它会以「缺少参数」的形式到宿主，换回一条 `INVALID_ARGUMENT`。所以这里的请求
 * 对象按线上写法命名。
 *
 * # 字节数为什么是字符串
 *
 * `bytes` 在宿主侧是 `u64`，超过 2^53 的值用 JS 的 `number` 已经不精确了。尺寸可以大到一个
 * 语音包几十 MB 也远没到上限，但接口不能只在「碰巧不大」的时候正确，所以线上传十进制字符串，
 * 这里只做格式校验，不把它转成 `number`（`approxByteSize` 也只在能安全转换时才给参考值）。
 */
import { ErrorCode } from '@worldcreation/contracts';
import { invoke } from '@tauri-apps/api/core';

import { explainProjectionError, type ProjectionFailure } from '../projection/errors';

/** 已注册的命令名；宿主里的钉住测试保证它们在 `generate_handler!` 中。 */
export const MEDIA_STATUS_COMMAND = 'media_status';
export const MEDIA_GENERATE_COMMAND = 'media_generate';

/** 未配置端点时 `details.reason` 的词，与 `model-client` 共用同一个字面量。 */
export const REASON_MEDIA_NOT_CONFIGURED = 'media_provider_not_configured';
/** 端点自己在 deadline 内没有返回（端口负责超时，宿主不再套一层）。 */
export const REASON_MEDIA_TIMEOUT = 'media_generation_timeout';
/** 端点拒绝服务或连不上：429/5xx/IO，属于「现在不行，等会儿再试」。 */
export const REASON_MEDIA_UNAVAILABLE = 'media_provider_unavailable';
/** 端点明确拒绝了这次请求（4xx 而不是 429）：提示词、尺寸或语速的问题。 */
export const REASON_MEDIA_REJECTED = 'media_request_rejected';
/** 端点回了 200，但内容不是能用的媒体。 */
export const REASON_MEDIA_BAD_PAYLOAD = 'media_bad_payload';
/** 返回体超过宿主允许的上限，没落盘也没记账。 */
export const REASON_MEDIA_TOO_LARGE = 'media_response_too_large';
/** 生成过程被取消（当前命令不暴露取消，保留给将来的可取消调用）。 */
export const REASON_MEDIA_CANCELLED = 'media_generation_cancelled';
/** 请求本身不合格（世界 id、种类、提示词、语速），在离开页面之前就被拒。 */
export const REASON_MEDIA_BAD_REQUEST = 'media_bad_request';
/** 生成成功但写盘失败：文件系统的问题，不是端点的问题。 */
export const REASON_MEDIA_WRITE_FAILED = 'media_write_failed';

/** 语速取值范围（千分数），与 `app_api::media::SPEED_MILLI_MIN/MAX` 一致。 */
export const SPEED_MILLI_MIN = 100;
export const SPEED_MILLI_MAX = 4000;

/** 资产 URL 的方案。宿主目前**没有**为它注册协议处理器，所以只能显示与复制，不能预览。 */
export const ASSET_URL_SCHEME = 'worldmedia://';

/** 尺寸建议。宿主只是把字符串转给端点，不在这里做校验。 */
export const IMAGE_SIZE_SUGGESTIONS: readonly string[] = ['1024x1024', '1536x1024', '1024x1536'];

/** 两种产物。别处的 `kind` 字符串走同一条线。 */
export type MediaKind = 'image' | 'speech';

/**
 * `media_status` 的答案。
 *
 * `reason` 为 `null` 表示「配好了」或者「没配但不给词」，与 `''` 区分开：面板据此决定是显示
 * 「未配置」还是「状态未知」。
 */
export interface MediaStatusDto {
  readonly ready: boolean;
  /** 端点主机（已脱敏，不含密钥）；读不到配置时为 null。 */
  readonly provider: string | null;
  /** 一句话说明，直接来自宿主。 */
  readonly detail: string;
  readonly reason: string | null;
}

/**
 * `media_generate` 的答案：一次生成的结果，和它在磁盘上的身份。
 *
 * `url` 是 `worldmedia://<world-hex>/<kind>/<request-digest>.<extension>`，**不含任何盘符或绝对
 * 路径**——界面上出现绝对路径既是泄漏也是跨机器不可用的地址。真正的文件在数据目录里，由宿主
 * 负责（同请求第二次调用命中磁盘，不再请求端点）。
 */
export interface MediaAssetDto {
  /** 与请求的 kind 一致；不一致的数据会被 `parseMediaAsset` 拒绝。 */
  readonly kind: string;
  readonly url: string;
  /** 请求摘要：同一段提示词 + 同一组参数，摘要相同，因此产物只生成一次。 */
  readonly request_digest: string;
  /** 内容摘要：落在磁盘上的字节的 sha256。 */
  readonly content_digest: string;
  /** MIME 类型，例如 `image/png`、`audio/mpeg`。 */
  readonly media_type: string;
  /** 文件扩展名，不带点，例如 `png`、`mp3`。 */
  readonly extension: string;
  /** 字节数，十进制字符串（`u64` 超过 2^53，不能用 `number` 承载）。 */
  readonly bytes: string;
}

/** 发起一次生成需要的参数。所有字段都是界面上的东西，没有一项是宿主内部概念。 */
export interface MediaGenerateInput {
  readonly worldId: string;
  readonly kind: MediaKind;
  readonly prompt: string;
  /** 图像尺寸，例如 `1024x1024`。语音请求忽略它。 */
  readonly size?: string | null;
  /** 音色名。图像请求忽略它。 */
  readonly voice?: string | null;
  /** 语速千分数（100–4000）。图像请求忽略它。 */
  readonly speedMilli?: number | null;
}

/** 依赖注入缝：测试传桩，应用传下面的 Tauri 实现。 */
export interface MediaClient {
  /** 读配置状态。只做配置检查，不发任何生成请求。 */
  status(): Promise<MediaStatusDto>;
  /** 生成一次（或命中磁盘上已有的同一份产物）。失败一律抛，由 `explainMediaError` 翻译。 */
  generate(input: MediaGenerateInput): Promise<MediaAssetDto>;
}

/** 宿主回来的数据与这里声明的形状对不上。不是用户错误。 */
export class MediaDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'MediaDecodeError';
  }
}

/** 请求在离开页面之前就被拒了，什么都没发出去。 */
export class MediaRequestError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'MediaRequestError';
  }
}

function describe(value: unknown): string {
  if (value === null) {
    return 'null';
  }
  if (value === undefined) {
    return 'undefined';
  }
  if (typeof value === 'string') {
    return JSON.stringify(value);
  }
  if (typeof value === 'number' || typeof value === 'boolean') {
    return String(value);
  }
  if (Array.isArray(value)) {
    return `[array of ${String(value.length)}]`;
  }
  return typeof value === 'object' ? '{object}' : typeof value;
}

function record(value: unknown, what: string): Record<string, unknown> {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    throw new MediaDecodeError(`${what} 应该是一个对象，实际是 ${describe(value)}`);
  }
  return value as Record<string, unknown>;
}

function text(value: unknown, field: string): string {
  if (typeof value !== 'string') {
    throw new MediaDecodeError(`${field} 应该是字符串，实际是 ${describe(value)}`);
  }
  return value;
}

const HEX64 = /^[0-9a-f]{64}$/;
const DECIMAL = /^[0-9]+$/;

function hex64(value: unknown, field: string): string {
  const raw = text(value, field);
  if (!HEX64.test(raw)) {
    throw new MediaDecodeError(`${field} 应该是 64 位小写十六进制，实际是 ${describe(raw)}`);
  }
  return raw;
}

function decimalBytes(value: unknown): string {
  const raw = text(value, 'bytes');
  if (!DECIMAL.test(raw)) {
    throw new MediaDecodeError(`bytes 应该是十进制字符串，实际是 ${describe(raw)}`);
  }
  if (BigInt(raw) > BigInt('18446744073709551615')) {
    throw new MediaDecodeError(`bytes 超出了 u64 的范围：${raw}`);
  }
  return raw;
}

/** 解 `media_status` 的答案。形状不对就拒绝，而不是把缺字段当成「未配置」。 */
export function parseMediaStatus(value: unknown): MediaStatusDto {
  const raw = record(value, 'media_status');
  const ready = raw['ready'];
  if (typeof ready !== 'boolean') {
    throw new MediaDecodeError(`media_status.ready 应该是布尔值，实际是 ${describe(ready)}`);
  }
  const provider = raw['provider'];
  if (provider !== null && typeof provider !== 'string') {
    throw new MediaDecodeError(`media_status.provider 应该是字符串或 null，实际是 ${describe(provider)}`);
  }
  const detail = text(raw['detail'], 'media_status.detail');
  const reason = raw['reason'];
  if (reason !== null && (typeof reason !== 'string' || reason.trim() === '')) {
    throw new MediaDecodeError(
      `media_status.reason 应该是非空字符串或 null，实际是 ${describe(reason)}`,
    );
  }
  // 未配置却不给词，面板就只能显示「未配置」而说不出为什么；宿主承诺这两者同时出现。
  if (!ready && reason === null) {
    throw new MediaDecodeError('media_status 说端点不可用，却没有给出 reason');
  }
  return { ready, provider, detail, reason };
}

/** 解 `media_generate` 的答案，并核对它说的是不是这次请求的那一份。 */
export function parseMediaAsset(value: unknown, expectedKind?: MediaKind): MediaAssetDto {
  const raw = record(value, 'media_generate');
  const kind = text(raw['kind'], 'media_generate.kind');
  if (expectedKind !== undefined && kind !== expectedKind) {
    throw new MediaDecodeError(
      `请求的是 ${expectedKind}，宿主回答的却是 ${describe(kind)}：这不是同一份产物`,
    );
  }
  const url = text(raw['url'], 'media_generate.url');
  if (!url.startsWith(ASSET_URL_SCHEME)) {
    throw new MediaDecodeError(
      `media_generate.url 应该以 ${ASSET_URL_SCHEME} 开头，实际是 ${describe(url)}`,
    );
  }
  // URL 里出现盘符或反斜杠，就是把宿主的绝对路径漏到了界面上。
  if (/[\\]|^[a-zA-Z]:/.test(url.slice(ASSET_URL_SCHEME.length))) {
    throw new MediaDecodeError(`media_generate.url 里出现了路径片段：${describe(url)}`);
  }
  const mediaType = text(raw['media_type'], 'media_generate.media_type');
  if (mediaType.trim() === '' || !mediaType.includes('/')) {
    throw new MediaDecodeError(`media_generate.media_type 不是 MIME 类型：${describe(mediaType)}`);
  }
  const extension = text(raw['extension'], 'media_generate.extension');
  if (extension.trim() === '' || extension.includes('/') || extension.includes('.')) {
    throw new MediaDecodeError(
      `media_generate.extension 应该是不带点的扩展名，实际是 ${describe(extension)}`,
    );
  }
  return {
    kind,
    url,
    request_digest: hex64(raw['request_digest'], 'media_generate.request_digest'),
    content_digest: hex64(raw['content_digest'], 'media_generate.content_digest'),
    media_type: mediaType,
    extension,
    bytes: decimalBytes(raw['bytes']),
  };
}

/** 只有在 `number` 能精确表示这个十进制串时才给参考值，否则返回 null（宁可不给）。 */
export function approxByteSize(raw: string): string | null {
  if (!DECIMAL.test(raw) || raw.length > 15) {
    return null;
  }
  const bytes = Number(raw);
  if (bytes < 1024) {
    return null;
  }
  const units = ['KB', 'MB', 'GB'];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `约 ${value.toFixed(1)} ${units[unit]}`;
}

/**
 * 读 `details.reason`。
 *
 * 这条传线上会出现三种形状（与 `toTypedApiError` 处理的三种相同）：序列化后的 `ApiError`
 * 对象、它的 JSON 字符串、以及 message 就是那段 JSON 的 `Error`。`details` 是不透明 JSON，
 * 只有这里会往里看。
 */
export function readMediaReason(value: unknown): string | null {
  const raw =
    typeof value === 'string'
      ? fromJson(value)
      : value instanceof Error
        ? fromJson(value.message)
        : typeof value === 'object' && value !== null
          ? (value as Record<string, unknown>)
          : null;
  if (raw === null) {
    return null;
  }
  const details = raw['details'];
  if (typeof details !== 'object' || details === null || Array.isArray(details)) {
    return null;
  }
  const reason = (details as Record<string, unknown>)['reason'];
  return typeof reason === 'string' && reason.trim() !== '' ? reason : null;
}

function fromJson(value: string): Record<string, unknown> | null {
  try {
    const parsed: unknown = JSON.parse(value);
    return typeof parsed === 'object' && parsed !== null && !Array.isArray(parsed)
      ? (parsed as Record<string, unknown>)
      : null;
  } catch {
    return null;
  }
}

/** 拒绝里带的那句话，用于详情行。 */
export function mediaMessageOf(value: unknown): string {
  if (value instanceof Error) {
    return value.message;
  }
  if (typeof value === 'string') {
    return value;
  }
  if (typeof value === 'object' && value !== null) {
    const message = (value as Record<string, unknown>)['message'];
    if (typeof message === 'string') {
      return message;
    }
  }
  return '';
}

/** 一个投影失败，外加这条传线上特别的原因词。 */
export interface MediaFailure extends ProjectionFailure {
  /** 宿主没给词时为 null——不是 `''`，这样面板能区分「没说」与「说了空话」。 */
  readonly reason: string | null;
}

/**
 * 把一次生成失败翻成面板要显示的三段：标题、解释、怎么办。
 *
 * 顺序是有意的：先认客户端自己造的错（`MediaRequestError` → 没发出去），再认解码失败（数据
 * 与契约不符），然后按原因词分支，最后落回共享的十元错误码目录。`ErrorCode` 是冻结的十个值，
 * 这里不发明第十一个——原因词只影响这段散文，不改码。
 */
export function explainMediaError(value: unknown): MediaFailure {
  if (value instanceof MediaRequestError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.InvalidArgument,
      detail: value.message,
      title: '这个生成请求还发不出去（参数）',
      explanation: `请求在离开页面之前就被拒绝了：${value.message}。同样的输入原样重试不会成功。`,
      recovery: '按提示改表单；改对之后按钮才应该被按下。',
      retryable: false,
      correlationId: '',
      reason: null,
    };
  }

  if (value instanceof MediaDecodeError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.Internal,
      detail: value.message,
      title: '媒体数据与冻结的契约不一致',
      explanation:
        '宿主返回的媒体数据与页面声明的形状不符：字段缺失、摘要不是 64 位十六进制、字节数不是十进制字符串，或者 URL 里出现了绝对路径。页面拒绝渲染它——把一份读不准的产物当成生成成功，等于在用户不知情时给出错误的地址。',
      recovery:
        '这是契约不一致，原样重试不会修复。请记录详细信息并报告，等待 app-api 与前端类型对齐。',
      retryable: false,
      correlationId: '',
      reason: null,
    };
  }

  const reason = readMediaReason(value);
  const base = explainProjectionError(value);

  if (reason === REASON_MEDIA_NOT_CONFIGURED) {
    return {
      ...base,
      kind: 'not_retryable',
      retryable: false,
      title: '模型端点没有配置（media_provider_not_configured）',
      explanation:
        '宿主读不到媒体端点的地址或密钥，所以这次生成连请求都没有发出去。这不是网络故障，也不是提示词的问题：改动提示词重试，只会得到同一条回答。',
      recovery:
        '在启动宿主的进程环境里配置模型端点与密钥（与文本模型共用一组 `WORLDCREATION_*` 变量），然后重新打开面板读一次状态。密钥不应写进仓库或界面。',
      reason,
    };
  }

  if (reason === REASON_MEDIA_TIMEOUT) {
    return {
      ...base,
      kind: 'retryable',
      retryable: true,
      title: '端点超时，这一次没有产物（media_generation_timeout）',
      explanation:
        '端点在自己的 deadline 内没有返回。图像默认等 3 分钟、语音 1 分钟；超时由端口自己判定，到了就放弃，不会无限等下去。没有产物落盘，也没有记账，所以同一段提示词再生成一次不会产生两份互相矛盾的记录。',
      recovery: '稍后重试一次；如果反复超时，说明端点本身太慢或不可达，先修端点再生成。',
      reason,
    };
  }

  if (reason === REASON_MEDIA_UNAVAILABLE) {
    return {
      ...base,
      kind: 'retryable',
      retryable: true,
      title: '端点现在不可用（media_provider_unavailable）',
      explanation:
        '端点返回了 429 或 5xx，或者读写时出了问题。这是「现在不行」，不是「你请求错了」：同样的请求过一会儿可能就成功。',
      recovery: '等一会儿再试；持续不可用时检查端点地址、配额与代理设置（密钥不要贴进界面）。',
      reason,
    };
  }

  if (reason === REASON_MEDIA_REJECTED) {
    return {
      ...base,
      kind: 'not_retryable',
      retryable: false,
      title: '端点拒绝了这次请求（media_request_rejected）',
      explanation:
        '端点返回了 4xx（不是 429）：它不接受这段提示词或这组参数。原样重试会得到同一个拒绝。',
      recovery: '改写提示词，或换一个尺寸/音色/语速再试；如果端点有内容政策，按它的说明调整。',
      reason,
    };
  }

  if (reason === REASON_MEDIA_BAD_PAYLOAD) {
    return {
      ...base,
      kind: 'not_retryable',
      retryable: false,
      title: '端点回了 200，但内容不是能用的媒体（media_bad_payload）',
      explanation:
        '响应能解析，却不是一个可用的媒体体：可能是空字节、不支持的格式，或者被代理换成了错误页。宿主没有把它落盘成“成功”。',
      recovery: '先确认端点返回的确实是图像或音频；反复出现时检查代理与端点版本。',
      reason,
    };
  }

  if (reason === REASON_MEDIA_TOO_LARGE) {
    return {
      ...base,
      kind: 'not_retryable',
      retryable: false,
      title: '返回体过大，被拒绝（media_response_too_large）',
      explanation:
        '端点返回的字节数超过宿主允许的上限。宿主在写盘之前就停下了：既不留下半个文件，也不写一条记录。',
      recovery: '降低尺寸/时长或换更小的模型再试；上限写在宿主里，不是可以在界面上放宽的参数。',
      reason,
    };
  }

  if (reason === REASON_MEDIA_CANCELLED) {
    return {
      ...base,
      kind: 'retryable',
      retryable: true,
      title: '生成被取消了（media_generation_cancelled）',
      explanation: '生成过程被取消，没有产物落盘。取消是调用方的选择，不是端点的故障。',
      recovery: '需要这份产物就重新生成一次。',
      reason,
    };
  }

  if (reason === REASON_MEDIA_BAD_REQUEST) {
    return {
      ...base,
      kind: 'not_retryable',
      retryable: false,
      title: '请求参数不合格（media_bad_request）',
      explanation:
        '宿主在调用端点之前就拒绝了这次请求：世界 id 不是 32 位十六进制、种类不是 image/speech、提示词为空，或者语速不在 100–4000 之间。',
      recovery: '按提示改表单。这一条不需要等端点，也不该被当成端点的拒绝。',
      reason,
    };
  }

  if (reason === REASON_MEDIA_WRITE_FAILED) {
    return {
      ...base,
      kind: 'retryable',
      retryable: true,
      title: '生成成功但没写进世界目录（media_write_failed）',
      explanation:
        '端点已经返回了字节，写盘这一步失败了：目录不可写、磁盘满，或者路径被占用。产物没有落地，所以这次结果不可用。',
      recovery: '检查数据目录所在磁盘的剩余空间与权限，然后重试；重试会重新请求端点（这次没有缓存）。',
      reason,
    };
  }

  return { ...base, reason };
}

/** 生产实现：两条命令各一次 `invoke`。 */
export function createTauriMediaClient(): MediaClient {
  return {
    async status() {
      const answer: unknown = await invoke(MEDIA_STATUS_COMMAND);
      return parseMediaStatus(answer);
    },
    async generate(input) {
      const worldId = input.worldId.trim();
      if (worldId === '') {
        throw new MediaRequestError('没有选中世界：生成需要一个具体的 world_id 才知道写到哪个目录');
      }
      if (input.kind !== 'image' && input.kind !== 'speech') {
        throw new MediaRequestError(`未知的产物种类 ${describe(input.kind)}`);
      }
      const prompt = input.prompt.trim();
      if (prompt === '') {
        throw new MediaRequestError(
          input.kind === 'image' ? '图像提示词是空的' : '要朗读的文本是空的',
        );
      }
      // 只发这次真正用得到的字段：图像带上 size，语音带上 voice/speed。
      const payload: Record<string, unknown> = { world_id: worldId, kind: input.kind, prompt };
      if (input.kind === 'image') {
        const size = input.size?.trim() ?? '';
        if (size !== '') {
          payload['size'] = size;
        }
      } else {
        const voice = input.voice?.trim() ?? '';
        if (voice !== '') {
          payload['voice'] = voice;
        }
        if (input.speedMilli !== null && input.speedMilli !== undefined) {
          const speed = input.speedMilli;
          if (!Number.isInteger(speed) || speed < SPEED_MILLI_MIN || speed > SPEED_MILLI_MAX) {
            throw new MediaRequestError(
              `语速必须是 ${String(SPEED_MILLI_MIN)}–${String(SPEED_MILLI_MAX)} 之间的整数（千分数），收到 ${String(speed)}`,
            );
          }
          payload['speed_milli'] = speed;
        }
      }

      const answer: unknown = await invoke(MEDIA_GENERATE_COMMAND, payload);
      return parseMediaAsset(answer, input.kind);
    },
  };
}
