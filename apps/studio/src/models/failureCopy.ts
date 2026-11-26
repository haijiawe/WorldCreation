/**
 * 失败**措辞表**：后端每一个稳定错误码 → 面板上那句中文解释、那句「接下来能做什么」、
 * 以及它值不值得重试。
 *
 * 为什么单列一个文件：这一部分 340 行里没有一条控制流，全是**枚举数据** —— 大约三十个
 * 错误码，每一个都要说清「这是什么、为什么不是另一件事、下一步怎么办」。它大是因为后端的
 * 词汇表就有这么大（`fetch.rs` / `integrity.rs` 的 `CODE_*` 常量），而不是因为它混了几种
 * 职责；把这三十条按字母或按文件拆开，只会让同一套词汇散在几个文件里，改一处要先找一圈。
 *
 * 反过来，这一页**界面**的部分一行都不在这里：谁渲染、按什么顺序渲染、用什么 testid，
 * 都在 `DownloadStatus.tsx`。这里只负责「给一个码，说出人话」。
 *
 * 三条不变式：
 *   1. 码永远是后端给的原文，面板不发明码；宿主一个码都没给时用 `unreported`，那是一个
 *      指向契约缺陷的词，不是「失败」的另一种写法。
 *   2. 查表大小写不敏感，因为 `ApiError` 信封里是 `INSUFFICIENT_SPACE`，而 model-client
 *      自己的码是小写。
 *   3. 查不到时降级到 `FALLBACK_COPY`，它仍然把原始码印出来 —— 降级不等于沉默。
 */
import type { ModelDownloadStatus } from './protocol';

/** One failure, already turned into copy plus the backend's stable code. */
export interface ModelDownloadFailure {
  /** The backend's stable wire code, rendered verbatim. Never a generic word. */
  readonly code: string;
  /** The host's raw message, shown last so the numbers stay checkable. */
  readonly detail: string;
  readonly title: string;
  readonly explanation: string;
  readonly recovery: string;
  readonly retryable: boolean;
  readonly correlationId: string;
}

interface CatalogEntry {
  readonly title: string;
  readonly explanation: string;
  readonly recovery: string;
  readonly retryable: boolean;
}

/**
 * The code used only when the host sent none at all.
 *
 * Deliberately a real word rather than "failed": a support paste that says
 * `unreported` points at the missing contract between host and panel, while a
 * paste that says "下载失败" points nowhere. The panel never invents a code that
 * the backend did not send.
 */
export const UNREPORTED_CODE = 'unreported';

const FALLBACK_COPY: CatalogEntry = {
  title: '下载失败，但后端没有给出稳定错误码（unreported）',
  explanation:
    '命令拒绝时没有携带 wire_code。model-client 的每个失败都映射到一个固定的 CODE_* 常量（见 fetch.rs / integrity.rs），所以缺少它意味着 IPC 封装丢掉了这个字段，而不是这次下载没有原因。',
  recovery:
    '这一条本身是契约缺陷：请记录 correlation id，并让宿主在拒绝时带上 wire_code。在修好之前，原样重试不会让界面变得更有信息。',
  retryable: false,
};

/**
 * Per-code copy for the model-client vocabulary.
 *
 * Keyed by the backend's own names (`invalid_url`, `hash_mismatch`, …), lowercased
 * at lookup so an `ApiError` envelope carrying `INVALID_ARGUMENT` lands on the
 * same entry as a model-client code. It is **not** `Record<ErrorCode, …>` on
 * purpose: these codes are `model-client`'s closed set, not the `ErrorCode` enum
 * from `@worldcreation/contracts`, and that set is not exported to TypeScript —
 * so `Record<ErrorCode, …>` would reject the very codes this panel exists to
 * show, and a missing entry degrades to copy that still prints the raw code
 * rather than to a silent "失败".
 */
const FAILURE_COPY: Record<string, CatalogEntry> = {
  offline: {
    title: '当前没有网络连接（offline）',
    explanation:
      '浏览器的 online/offline 事件报告当前处于离线状态，所以这次下载在到达宿主之前就被本地拒绝了：没有发出请求，也没有产生流量。已经写进 .part 的字节仍然在盘上。',
    recovery: '连上网络后重新开始。面板会自己收到 online 事件并解除按钮禁用，已下载的部分会从那里续传。',
    retryable: true,
  },
  invalid_url: {
    title: '模型地址不是有效的 URL（invalid_url）',
    explanation:
      '给出的地址不是绝对的 http/https URL，或者为空、含空白字符、没有主机名。fetch.rs 在发出任何请求之前就会拒绝它，所以这次下载没有产生流量。',
    recovery: '填写完整的 http:// 或 https:// 地址后再开始；这是输入问题，重试同一个地址不会不同。',
    retryable: false,
  },
  unsupported_scheme: {
    title: '只支持 http / https（unsupported_scheme）',
    explanation:
      '地址解析成功，但协议不是 http 或 https（例如 ftp:、file:）。model-client 只通过 HTTP 取模型，这是刻意的：file: 下载会绕过长度与摘要校验。',
    recovery: '换成模型发布页提供的 http(s) 下载地址。',
    retryable: false,
  },
  expectation_incomplete: {
    title: '缺少期望大小或摘要（expectation_incomplete）',
    explanation:
      '下载必须同时给出期望字节数和 sha256。少了大小就无法发现被截断的文件，少了摘要就无法发现被改坏的字节，而这两种正是大模型文件最常见的问题。',
    recovery: '把期望大小（字节）和 64 位十六进制 sha256 都填上再开始。',
    retryable: false,
  },
  invalid_expectation: {
    title: '期望值格式不对（invalid_expectation）',
    explanation:
      'sha256 必须是 64 位十六进制，大小必须是非负整数。校验器不会把格式不对的期望当成字符串去比较，因为那样会永远不等，看起来像"文件坏了"。',
    recovery: '核对模型发布页上的 sha256 与字节数后重新填入。',
    retryable: false,
  },
  no_expectation: {
    title: '没有可校验的期望（no_expectation）',
    explanation:
      '校验被要求什么也不检查。"永远通过"的检查比没有检查更糟，因为它会被当成证据，所以后端拒绝这种请求。',
    recovery: '填入期望大小与 sha256；这属于调用方缺陷，不是网络问题。',
    retryable: false,
  },
  client_build_failed: {
    title: '无法构造 HTTP 客户端（client_build_failed）',
    explanation:
      'TLS 后端或 HTTP 客户端初始化失败，请求还没有发出。这通常是运行环境问题（证书库、系统依赖），不是模型地址写错。',
    recovery: '重启应用后再试；若持续失败，请把错误码与 correlation id 一并报告。',
    retryable: true,
  },
  transport_failed: {
    title: '连接中断（transport_failed）',
    explanation:
      '在收到一部分字节之后，底层连接失败：DNS、TCP、TLS 或连接被重置。已经写入 .part 的字节会被保留，所以再试一次通常是从断点继续，而不是从头下载。',
    recovery: '检查网络后重试；下载会从 .part 的长度继续。',
    retryable: true,
  },
  timeout: {
    title: '传输停滞超时（timeout）',
    explanation:
      '在停滞时限内没有收到任何新字节，连接被主动放弃。这不同于"下载失败"：文件可能只差最后一段，而链路卡住了。',
    recovery: '稍后重试，会从已保留的 .part 继续；若反复停滞，请换镜像地址。',
    retryable: true,
  },
  cancelled: {
    title: '下载已取消（cancelled）',
    explanation:
      '调用方主动要求停止。已经写入的字节留在 <目标>.part 里，下次下载会从那里续传，所以取消不等于丢弃。',
    recovery: '想继续时重新开始下载即可，会接着 .part 的长度走。',
    retryable: true,
  },
  byte_cap_exceeded: {
    title: '超过字节预算（byte_cap_exceeded）',
    explanation:
      '传输到达了为这次请求设定的字节上限，而响应体还没有结束。上限是防止一个说谎的 Content-Length 把磁盘写满的保护。',
    recovery: '确认期望大小正确；若模型确实更大，请连同正确的字节数一起重新请求。',
    retryable: false,
  },
  truncated: {
    title: '文件被截断（truncated）',
    explanation:
      '连接在声明的长度之前结束：收到的字节少于期望大小。截断的模型文件可能能加载一部分，行为却不可预测，所以它不会被当成成功。',
    recovery: '重新下载会从 .part 续传剩余字节；稳定的断线请换镜像或稍后再试。',
    retryable: true,
  },
  http_status: {
    title: '服务器返回了非 200/206 状态（http_status）',
    explanation:
      '源站用错误状态回答了请求（404、403、500 等），因此没有可以当作模型内容写入的响应体。',
    recovery: '核对地址是否仍然可用、是否需要登录；这一条通常不是重试能解决的。',
    retryable: false,
  },
  bad_content_range: {
    title: '断点续传的响应范围不匹配（bad_content_range）',
    explanation:
      '服务器回答了 206，但 Content-Range 描述的区间不是请求续传的那一段。把这样的字节接在 .part 后面会拼出一个错误但长度正确的文件——正是摘要校验最该拦住的形状，所以它在写入前就被拒绝。',
    recovery: '删掉 .part 后从头下载，或换一个正确支持 Range 的镜像。',
    retryable: false,
  },
  io_failed: {
    title: '本地读写失败（io_failed）',
    explanation:
      '打开、写入或创建目录时操作系统报错：磁盘被拔出、权限不足、路径被占用等。这不是网络问题，重试网络没有意义。',
    recovery: '检查目标目录的权限与磁盘状态，然后重试。',
    retryable: false,
  },
  rename_failed: {
    title: '无法把校验通过的文件改名到目标（rename_failed）',
    explanation:
      '文件已经下载并通过校验，但最后的 .part → 目标改名失败，通常是目标被另一个进程占用，或跨卷移动。',
    recovery: '关闭占用该文件的程序（例如正在运行的模型服务）后重试，已经下载的字节不会重来。',
    retryable: true,
  },
  insufficient_space: {
    title: '磁盘空间不足（insufficient_space）',
    explanation:
      '预检发现目标卷的可用字节少于这次下载所需（含预留余量）。model-client 在开始写入之前就问这个问题，所以不会先写满磁盘再失败。',
    recovery: '清理磁盘或换一个目标目录后再开始。',
    retryable: false,
  },
  space_query_failed: {
    title: '无法查询磁盘剩余空间（space_query_failed）',
    explanation:
      '预检拿不到目标卷的可用空间，因此无法保证这次下载不会写满磁盘。后端选择报错而不是跳过预检。',
    recovery: '确认目标目录存在且可访问；这属于环境问题，不是模型地址问题。',
    retryable: true,
  },
  hash_mismatch: {
    title: '文件摘要不匹配，拒绝安装（hash_mismatch）',
    explanation:
      '下载完成后的文件长度可能正确，但 sha256 与期望值不同，因此它没有被当成模型安装，.part 也被删除——一个坏掉的前缀会污染之后每一次续传。已有的模型文件保持原样。',
    recovery:
      '不要直接重试同一份字节：请核对发布页上的 sha256、确认源站返回的是模型本体而不是错误页或镜像的另一个版本。',
    retryable: false,
  },
  size_mismatch: {
    title: '文件大小不匹配（size_mismatch）',
    explanation:
      '本地文件（或刚下载的文件）长度与期望的字节数不同。长度不符时不必再算摘要：它一定不是那个模型。',
    recovery: '按正确的期望大小重新下载。',
    retryable: true,
  },
  missing: {
    title: '目标文件还不存在（missing）',
    explanation:
      '校验在目标路径上什么也没找到。这不是错误，而是"需要下载"的答案；如果它作为失败出现，说明调用方把预检结果当成了错误。',
    recovery: '直接开始下载即可。',
    retryable: true,
  },
  not_a_file: {
    title: '目标路径不是文件（not_a_file）',
    explanation: '目标路径存在但是目录或设备节点，所以没有可以校验的字节。',
    recovery: '换一个文件路径作为目标。',
    retryable: false,
  },
  read_failed: {
    title: '读取本地文件失败（read_failed）',
    explanation: '校验时无法读取目标文件：权限、占用或磁盘故障。',
    recovery: '关闭占用该文件的程序或修正权限后重试。',
    retryable: true,
  },
  target_missing: {
    title: '目标目录不存在（target_missing）',
    explanation: '写入前发现目标目录不存在，因此没有 .part 可以创建。',
    recovery: '先创建目标目录，或让宿主使用它自己解析的默认目录。',
    retryable: false,
  },
  up_to_date: {
    title: '本地已是最新（up_to_date）',
    explanation:
      'decide_update 认为本地文件与期望大小和摘要都一致，因此不需要下载。以失败形式出现说明调用方把"无需下载"当成了错误。',
    recovery: '不需要任何操作；这就是成功。',
    retryable: false,
  },
  needs_download: {
    title: '需要下载（needs_download）',
    explanation: '本地没有这个文件，所以下载是正确动作。',
    recovery: '开始下载即可。',
    retryable: true,
  },
  size_mismatch_redownload: {
    title: '本地文件长度不对，需要重新下载（size_mismatch_redownload）',
    explanation:
      '本地文件与期望大小不同。长度不对已经证明它不是那个模型，所以判定是重新下载而不是校验通过。',
    recovery: '重新下载；已存在的 .part 会被保留用于续传。',
    retryable: true,
  },
  hash_mismatch_redownload: {
    title: '本地文件内容不对，需要重新下载（hash_mismatch_redownload）',
    explanation:
      '长度一致但摘要不同，这是唯一能证明"必须重下"的情况：文件看起来对，内容不对。',
    recovery: '重新下载；如果重复出现同样的摘要，说明源站提供的不是期望的那份文件。',
    retryable: true,
  },
  invalid_argument: {
    title: '命令参数无效（INVALID_ARGUMENT）',
    explanation:
      '宿主没有接受这次调用的参数，通常是面板与命令签名不一致（字段名、u64 用字符串还是数字）。这时请求根本没有到达 model-client。',
    recovery: '这属于客户端缺陷：记录错误码与 correlation id 后报告，原样重试不会改变结果。',
    retryable: false,
  },
  internal: {
    title: '未归类的内部错误（INTERNAL）',
    explanation:
      '宿主报告了一个没有更具体分类的失败。世界状态不受影响，但这次下载没有成功，面板不会用"已完成"掩盖它。',
    recovery: '先重试一次；若持续失败，请把错误码与 correlation id 一并提供给支持人员。',
    retryable: true,
  },
};

/** Looks a code up case-insensitively, never returning `undefined`. */
function copyFor(code: string): CatalogEntry {
  return FAILURE_COPY[code.toLowerCase()] ?? FALLBACK_COPY;
}

interface WireFailure {
  readonly code: string;
  readonly detail: string;
  readonly correlationId: string;
}

function asRecord(value: unknown): Record<string, unknown> | null {
  return typeof value === 'object' && value !== null ? (value as Record<string, unknown>) : null;
}

/**
 * Digs a stable code out of whatever the IPC rejected with.
 *
 * Tauri normally rejects with an object (`{ code, message, correlation_id }` for
 * an `ApiError`, or `{ wire_code, message }` when the command passes a fetch
 * failure through), but a stringified JSON payload and a bare `Error` also reach
 * the UI on some transports — `appInfo.toTypedApiError` documents the same three
 * shapes. Both `wire_code` and `code` are accepted so this panel works whichever
 * envelope the lead wires, and anything unrecognisable becomes
 * [`UNREPORTED_CODE`] rather than a word like "failed".
 */
function readWireFailure(value: unknown): WireFailure {
  if (typeof value === 'string') {
    const trimmed = value.trim();
    if (trimmed.startsWith('{')) {
      try {
        const parsed = asRecord(JSON.parse(trimmed) as unknown);
        if (parsed !== null) {
          return readWireFailure(parsed);
        }
      } catch {
        // Not JSON after all; fall through to the plain-text handling below.
      }
    }
    return {
      code: UNREPORTED_CODE,
      detail: trimmed === '' ? '（宿主没有提供消息）' : trimmed,
      correlationId: '',
    };
  }

  if (value instanceof Error) {
    return {
      code: UNREPORTED_CODE,
      detail: value.message.trim() === '' ? '（宿主没有提供消息）' : value.message,
      correlationId: '',
    };
  }

  const record = asRecord(value);
  if (record === null) {
    return { code: UNREPORTED_CODE, detail: '（宿主没有提供消息）', correlationId: '' };
  }

  const rawCode = record['wire_code'] ?? record['code'];
  const rawMessage = record['message'] ?? record['detail'];
  const rawCorrelationId = record['correlation_id'] ?? record['correlationId'];

  return {
    code: typeof rawCode === 'string' && rawCode.trim() !== '' ? rawCode.trim() : UNREPORTED_CODE,
    detail: typeof rawMessage === 'string' ? rawMessage : '',
    correlationId: typeof rawCorrelationId === 'string' ? rawCorrelationId : '',
  };
}

/** Turns any rejection into code + copy. Matched as a value, never as a substring. */
export function explainModelFailure(value: unknown): ModelDownloadFailure {
  const wire = readWireFailure(value);
  const entry = copyFor(wire.code);
  return {
    code: wire.code,
    detail: wire.detail,
    title: entry.title,
    explanation: entry.explanation,
    recovery: entry.recovery,
    retryable: entry.retryable,
    correlationId: wire.correlationId,
  };
}

/**
 * A failed *status* (as opposed to a rejected call) carries the code in its own
 * fields. Both roads lead to the same copy, so the panel cannot show a
 * well-explained rejection from one path and a bare word from the other.
 */
export function failureFromStatus(status: ModelDownloadStatus): ModelDownloadFailure {
  return explainModelFailure({
    wire_code: status.wire_code ?? undefined,
    message: status.message ?? '',
    correlation_id: status.correlation_id,
  });
}
