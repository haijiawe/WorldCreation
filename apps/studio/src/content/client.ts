/**
 * 内容包与「用内容包建世界」的传输层（JOB-0106）：10 条宿主命令的封装。
 *
 * # 十条命令
 *
 * 只列、只读、三写（新建 / 导入 / 删）、一导出、一校验，外加一个建世界的入口：
 * `list_content_packs`、`read_content_pack`、`create_content_pack`、`delete_content_pack`、
 * `import_content_pack`、`export_content_pack`、`verify_content_pack`、`create_world`。
 * JOB-0113 又加了文档编辑的两条：`read_content_pack_file`（读一份文档的原始文本与摘要）与
 * `write_content_pack_file`（校验后写回并重算 manifest 摘要）。
 * 宿主侧都带 `rename_all = "snake_case"`，所以载荷键名按线上写法（`pack_id`、`content_pack`），
 * camelCase 的键不会当场报错，它会以「缺少参数」的形式变成一条 `INVALID_ARGUMENT`。
 *
 * # 包身份就是目录名
 *
 * `pack_id` 是数据目录下内容包文件夹的名字，不是一份可以在界面里随便改的元数据：改名等于换包。
 * 宿主只接受 ASCII 字母、数字、连字符与下划线，且不超过 64 字节（`PACK_ID_MAX_BYTES`）。
 * 这里先做同一条规则的本地检查——不合法的名字在被拒之前就能说清楚，不必占用一次往返；
 * 本地拒绝同样带上 `details.reason = invalid-pack-id`，所以界面只有一条翻译路径。
 *
 * # 字节数是十进制字符串
 *
 * `total_bytes` / `bytes` / `bytes_written` 在宿主侧是 `u64`。超过 2^53 之后 JS 的 `number`
 * 已经不能精确表示，所以线上传字符串，这里只校验格式、不转成 `number`（`describeBytes` 只在
 * 能安全转换时才另外给一个「约」值，绝不拿近似值冒充精确值）。
 *
 * # 原因码在 `details.reason`，不在错误码里
 *
 * `ErrorCode` 是冻结的十个值（`INVALID_ARGUMENT`、`INTERNAL`……），内容包的细分原因
 * （`content-hash-mismatch`、`destination-exists`……）走 `details.reason`。界面上要显示的是
 * *人话*，所以 `explainContentPackError` 先按原因码查这张中文目录，查不到再落回共享的
 * `explainProjectionError`——两个错误码相同、原因码不同的失败不该长得一模一样。
 */
import { ErrorCode } from '@worldcreation/contracts';
import type {
  ContentPackArchiveReport,
  ContentPackDetail,
  ContentPackFile,
  ContentPackFileContent,
  ContentPackList,
  ContentPackRejection,
  ContentPackSummary,
  ContentPackVerification,
  CreatedWorldReport,
} from '@worldcreation/contracts';
import { invoke } from '@tauri-apps/api/core';

import { explainProjectionError, type ProjectionFailure } from '../projection/errors';
import { RULESETS_DOCUMENT, parseRulesets, type RulesetOption } from './rulesets';

/* ------------------------------------------------------------------ 命令名 */

/**
 * 已注册的命令名。宿主的 `generate_handler!` 里有同名清单，改名要先改那边，
 * 否则界面只会得到一条「命令不存在」。
 */
export const LIST_CONTENT_PACKS_COMMAND = 'list_content_packs';
export const READ_CONTENT_PACK_COMMAND = 'read_content_pack';
export const CREATE_CONTENT_PACK_COMMAND = 'create_content_pack';
export const DELETE_CONTENT_PACK_COMMAND = 'delete_content_pack';
export const IMPORT_CONTENT_PACK_COMMAND = 'import_content_pack';
export const EXPORT_CONTENT_PACK_COMMAND = 'export_content_pack';
export const VERIFY_CONTENT_PACK_COMMAND = 'verify_content_pack';
export const CREATE_WORLD_COMMAND = 'create_world';
/** JOB-0113：读一份包内文档的原始文本（不改任何文件）。 */
export const READ_CONTENT_PACK_FILE_COMMAND = 'read_content_pack_file';
/** JOB-0113：写回一份包内文档，宿主重算 manifest 摘要并回读自检。 */
export const WRITE_CONTENT_PACK_FILE_COMMAND = 'write_content_pack_file';

/* ---------------------------------------------------------------- 原因码 */

/**
 * 宿主 `crates/app-api/src/content/mod.rs` 里的十六个稳定原因词。
 *
 * 它们是 `details.reason` 的取值，不是 `ErrorCode` 的取值：同一个 `INVALID_ARGUMENT`
 * 既可能是「包名不合法」也可能是「来源不认识」，界面上必须分开讲。
 */
export const REASON_CONTENT_HASH_MISMATCH = 'content-hash-mismatch';
export const REASON_DATASET_VERSION_INCOMPATIBLE = 'dataset-version-incompatible';
export const REASON_CONTENT_PACK_UNREADABLE = 'content-pack-unreadable';
export const REASON_CONTENT_PACK_EXISTS = 'content-pack-exists';
export const REASON_CONTENT_PACK_UNKNOWN = 'unknown-content-pack';
export const REASON_INVALID_PACK_ID = 'invalid-pack-id';
export const REASON_UNKNOWN_PACK_SOURCE = 'unknown-pack-source';
export const REASON_DESTINATION_EXISTS = 'destination-exists';
/* JOB-0113 文档编辑的七个：路径、文件不存在、太大、不是文本、JSON 不合法、
 * 结构校验不过、以及 manifest.json 只读。 */
export const REASON_INVALID_PACK_PATH = 'invalid-pack-path';
export const REASON_UNKNOWN_PACK_FILE = 'unknown-pack-file';
export const REASON_PACK_FILE_TOO_LARGE = 'pack-file-too-large';
export const REASON_PACK_FILE_NOT_TEXT = 'pack-file-not-utf8';
export const REASON_INVALID_PACK_JSON = 'invalid-pack-json';
export const REASON_PACK_CONTENT_REJECTED = 'pack-content-rejected';
export const REASON_PACK_MANIFEST_READ_ONLY = 'pack-manifest-read-only';
/* JOB-0115：保存时带的「打开时的摘要」与盘上现在对不上——这份文档在打开之后被别处改过。 */
export const REASON_PACK_FILE_CHANGED_SINCE_OPEN = 'pack-file-changed-since-open';

/** 十六条原因码的联合类型：目录必须写满，少一条是类型错误而不是线上静默降级。 */
export type ContentPackReason =
  | 'content-hash-mismatch'
  | 'dataset-version-incompatible'
  | 'content-pack-unreadable'
  | 'content-pack-exists'
  | 'unknown-content-pack'
  | 'invalid-pack-id'
  | 'unknown-pack-source'
  | 'destination-exists'
  | 'invalid-pack-path'
  | 'unknown-pack-file'
  | 'pack-file-too-large'
  | 'pack-file-not-utf8'
  | 'invalid-pack-json'
  | 'pack-content-rejected'
  | 'pack-manifest-read-only'
  | 'pack-file-changed-since-open';

/** manifest.json 的文件名：它是被重算的那一份，编辑器只能看不能存。 */
export const PACK_MANIFEST_NAME = 'manifest.json';

/** 新建内容包的来源：复制内置包，或生成一个最小可用包。 */
export type ContentPackSource = 'builtin' | 'blank';

/** 包名的字节上限，与宿主 `PACK_ID_MAX_BYTES` 一致。 */
export const PACK_ID_MAX_BYTES = 64;

/**
 * 包名的合法形状：ASCII 字母、数字、连字符、下划线。
 *
 * 正则本身就排除了非 ASCII（中文字符、全角标点），所以「字符数」就是「字节数」，
 * 不需要再单独数一遍 UTF-8 长度。
 */
const PACK_ID_PATTERN = /^[A-Za-z0-9_-]+$/;

/** 界面侧对包名的判断，与宿主同一条规则（空串、路径分隔符、点号都会被拒）。 */
export function isValidPackId(raw: string): boolean {
  return raw.length > 0 && raw.length <= PACK_ID_MAX_BYTES && PACK_ID_PATTERN.test(raw);
}

/* ------------------------------------------------------------ 请求的形状 */

/** 新建（或克隆）一个包。`source` 只接受 `builtin` / `blank`。 */
export interface CreatePackInput {
  readonly packId: string;
  readonly source: ContentPackSource;
}

/**
 * 导入一份 `.wcpack.zip`。
 *
 * `packId` 可以省：省掉时宿主用归档文件名去掉扩展名当包名。给了就必须合法。
 */
export interface ImportPackInput {
  readonly source: string;
  readonly packId?: string | null;
}

/** 导出到一个**还不存在**的目标路径；已存在会被拒，命令不覆盖任何文件。 */
export interface ExportPackInput {
  readonly packId: string;
  readonly destination: string;
}

/**
 * 用某个内容包建世界。
 *
 * 宿主那边的签名还有 `workspace`，但它是 Tauri 的 `State`，由宿主自己注入；
 * 前端能传的只有这五个字段（`ruleset` 是 JOB-0121 加的，留空表示不选预设）。
 */
export interface CreateWorldInput {
  readonly archetype: string;
  readonly seed: string;
  readonly name?: string | null;
  readonly contentPack?: string | null;
  /**
   * 内容包里的命名规则集 id（`templates/rulesets.json`，JOB-0121）。留空就是「按包自己的
   * rules 段」；点了一个包里没有的 id，宿主会报 `unknown-ruleset` 并列出可用的 id。
   */
  readonly ruleset?: string | null;
}

/* ------------------------------------------------------------------ 客户端 */

/** 依赖注入缝：测试传桩，应用传下面的 Tauri 实现。 */
export interface ContentPackClient {
  /** 列全部内容包；读不出来的包单独放在 `rejected` 里，而不是让整次列表失败。 */
  list(): Promise<ContentPackList>;
  /** 读一个包的清单与两层校验结果（文件清单 + declared/listing/actual 三份摘要）。 */
  read(packId: string): Promise<ContentPackDetail>;
  /** 新建空白包（`blank`）或复制内置包（`builtin`）。同名会被拒，不覆盖。 */
  create(input: CreatePackInput): Promise<ContentPackDetail>;
  /** 删掉一个用户包；返回被删包最后的摘要。内置包删不掉（宿主拒绝）。 */
  remove(packId: string): Promise<ContentPackSummary>;
  /** 从 `.wcpack.zip` 导入一个新包。 */
  importArchive(input: ImportPackInput): Promise<ContentPackDetail>;
  /** 导出为 `.wcpack.zip`；目标已存在则拒绝，不覆盖。 */
  exportArchive(input: ExportPackInput): Promise<ContentPackArchiveReport>;
  /** 只校验，不改文件：清单自洽 + 磁盘字节两层摘要。 */
  verify(packId: string): Promise<ContentPackVerification>;
  /** 用这个包建一个新世界，并把它切成当前会话。 */
  createWorld(input: CreateWorldInput): Promise<CreatedWorldReport>;
  /** 读一份包内文档的原始 UTF-8 文本、字节数与摘要；不改任何文件。 */
  readFile(packId: string, path: string): Promise<ContentPackFileContent>;
  /** 写回一份包内文档：宿主校验通过才落盘，并重算 manifest 摘要。 */
  writeFile(input: WritePackFileInput): Promise<ContentPackFileWriteResult>;
  /**
   * 读这个包里可以点名的规则集（`templates/rulesets.json`，JOB-0121）。
   *
   * 老包没有这份文档时返回空数组，不报错——「没有预设」和「读不到包」是两件事，
   * 只有读不到包才该让调用方看见失败。
   */
  readRulesets(packId: string): Promise<readonly RulesetOption[]>;
}

/** 写回一份文档。content 是原样的全文，不是补丁。 */
export interface WritePackFileInput {
  readonly packId: string;
  readonly path: string;
  readonly content: string;
  /**
   * 打开这份文档时它（在盘上）的 sha256，可省。
   *
   * 省掉就是「后写覆盖」；给了则宿主先比对盘上现在的摘要，对不上就整次取消并回
   * `pack-file-changed-since-open`——此时盘上一个字节都没动，界面应当提示重新读取，
   * 而不是拿草稿盖掉别人刚写的东西。
   */
  readonly expectedSha256?: string | null;
}

/**
 * 写回的结果：重算摘要之后的整份详情，外加刚写的那一行。
 *
 * 详情是宿主真实回读的包状态（编辑之后摘要与字节都变了）；file 从 detail.files 里按路径
 * 取出来，方便界面直接显示这一行新的 sha256 与字节数，而不必自己再找一遍。
 */
export interface ContentPackFileWriteResult {
  readonly detail: ContentPackDetail;
  readonly file: ContentPackFile;
}

/* ------------------------------------------------------------------ 错误 */

/**
 * 请求在离开页面之前就被拒了：没有发给宿主，也就没有 correlation id。
 *
 * `reason` 用宿主同一个词（`invalid-pack-id` 等），这样「本地拒绝」与「宿主拒绝」
 * 在界面上走同一张中文目录，不会出现两套说法。
 */
export class ContentPackRequestError extends Error {
  readonly code: ErrorCode;
  readonly reason: string | null;

  constructor(message: string, options: { code?: ErrorCode; reason?: string | null } = {}) {
    super(message);
    this.name = 'ContentPackRequestError';
    this.code = options.code ?? ErrorCode.InvalidArgument;
    this.reason = options.reason ?? null;
  }
}

/** 宿主回来的数据与这里声明的形状对不上。不是用户错误，重试也不会变好。 */
export class ContentPackDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'ContentPackDecodeError';
  }
}

/** 一个内容包失败，外加这条传线上特别的原因词。 */
export interface ContentPackFailure extends ProjectionFailure {
  /** 宿主没给词时为 `null`——与 `''` 区分开，面板据此决定要不要显示原因那一行。 */
  readonly reason: string | null;
}

/* ------------------------------------------------------------ 解码工具 */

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
    throw new ContentPackDecodeError(`${what} 应该是一个对象，实际是 ${describe(value)}`);
  }
  return value as Record<string, unknown>;
}

function text(value: unknown, field: string): string {
  if (typeof value !== 'string') {
    throw new ContentPackDecodeError(`${field} 应该是字符串，实际是 ${describe(value)}`);
  }
  return value;
}

function nonEmptyText(value: unknown, field: string): string {
  const raw = text(value, field);
  if (raw.trim() === '') {
    throw new ContentPackDecodeError(`${field} 不该是空字符串`);
  }
  return raw;
}

function count(value: unknown, field: string): number {
  if (typeof value !== 'number' || !Number.isInteger(value) || value < 0) {
    throw new ContentPackDecodeError(`${field} 应该是非负整数，实际是 ${describe(value)}`);
  }
  return value;
}

function flag(value: unknown, field: string): boolean {
  if (typeof value !== 'boolean') {
    throw new ContentPackDecodeError(`${field} 应该是布尔值，实际是 ${describe(value)}`);
  }
  return value;
}

const DECIMAL = /^[0-9]+$/;
const HEX = /^[0-9a-fA-F]+$/;

/**
 * 十进制字节串。
 *
 * 只校验「是一串数字、且不超过 u64 上限」，不转 `number`：数值本身不需要参与计算，
 * 转过去反而会在超过 2^53 时悄悄失真。
 */
function decimalBytes(value: unknown, field: string): string {
  const raw = text(value, field);
  if (!DECIMAL.test(raw)) {
    throw new ContentPackDecodeError(`${field} 应该是十进制字符串，实际是 ${describe(raw)}`);
  }
  if (BigInt(raw) > BigInt('18446744073709551615')) {
    throw new ContentPackDecodeError(`${field} 超出了 u64 的范围：${raw}`);
  }
  return raw;
}

/**
 * 十六进制串（摘要类字段）。
 *
 * 刻意**不**钉长度：`sha256` 是 64 位，但 `world_id` 之类的宿主标识长度未必相同，
 * 这里只拒绝「混进了非十六进制字符」这种确定错误，不为了猜长度把合法数据挡在门外。
 */
function hexText(value: unknown, field: string): string {
  const raw = nonEmptyText(value, field);
  if (!HEX.test(raw)) {
    throw new ContentPackDecodeError(`${field} 应该是十六进制字符串，实际是 ${describe(raw)}`);
  }
  return raw;
}

function textArray(value: unknown, field: string): string[] {
  if (!Array.isArray(value)) {
    throw new ContentPackDecodeError(`${field} 应该是数组，实际是 ${describe(value)}`);
  }
  return value.map((item, index) => text(item, `${field}[${String(index)}]`));
}

/* ------------------------------------------------------------ 解码实现 */

/** 一个内容包的摘要。列表里的每一行、详情里的 `summary` 都用它。 */
export function parseContentPackSummary(value: unknown, what = '内容包摘要'): ContentPackSummary {
  const raw = record(value, what);
  return {
    pack_id: nonEmptyText(raw['pack_id'], `${what}.pack_id`),
    dataset_version: count(raw['dataset_version'], `${what}.dataset_version`),
    content_hash: hexText(raw['content_hash'], `${what}.content_hash`),
    origin: nonEmptyText(raw['origin'], `${what}.origin`),
    file_count: count(raw['file_count'], `${what}.file_count`),
    total_bytes: decimalBytes(raw['total_bytes'], `${what}.total_bytes`),
  };
}

/** 清单里的一个文件：相对路径 + 磁盘字节的 sha256 + 字节数。 */
export function parseContentPackFile(value: unknown, index: number): ContentPackFile {
  const what = `files[${String(index)}]`;
  const raw = record(value, what);
  return {
    path: nonEmptyText(raw['path'], `${what}.path`),
    sha256: hexText(raw['sha256'], `${what}.sha256`),
    bytes: decimalBytes(raw['bytes'], `${what}.bytes`),
  };
}

/**
 * read_content_pack_file 的答案：一份文档的原文与它的字节事实。
 *
 * content 是磁盘字节直接解码出来的文本，这里不 trim、不重排：作者看到的必须是那份字节，
 * 否则「只改一个字段」的保存会顺手把整份文档格式化一遍，摘要也跟着变成另一份。
 */
export function parseContentPackFileContent(value: unknown): ContentPackFileContent {
  const what = 'read_content_pack_file';
  const raw = record(value, what);
  return {
    pack_id: nonEmptyText(raw['pack_id'], `${what}.pack_id`),
    path: nonEmptyText(raw['path'], `${what}.path`),
    // 空文档合法（比如一个空数组的模板还留着一个换行），所以这里只要求是字符串。
    content: text(raw['content'], `${what}.content`),
    bytes: decimalBytes(raw['bytes'], `${what}.bytes`),
    sha256: hexText(raw['sha256'], `${what}.sha256`),
  };
}

/**
 * write_content_pack_file 的答案：整份详情 + 刚写回的那一行。
 *
 * 详情必须能找到 path 这一行：找不到说明宿主回读的不是刚写的那份包，界面不能把
 * 「保存成功」显示出来——那会让作者以为改动已经落盘。
 */
export function parseContentPackFileWriteResult(
  value: unknown,
  path: string,
): ContentPackFileWriteResult {
  const detail = parseContentPackDetail(value);
  const file = detail.files.find((item) => item.path === path);
  if (file === undefined) {
    throw new ContentPackDecodeError(
      `write_content_pack_file 的详情里没有 ${JSON.stringify(path)} 这一行：宿主回读的是另一份包`,
    );
  }
  return { detail, file };
}

/**
 * 三份摘要 + 两层比对的结果。
 *
 * 三份摘要分别是：清单自己声明的、清单列出的文件算出来的、磁盘上实际文件算出来的。
 * 面板要把它们并排给人看，所以这里逐字段校验，缺一份就拒绝渲染——少一份的「通过」
 * 是没有意义的。
 */
export function parseContentPackVerification(value: unknown): ContentPackVerification {
  const what = '内容包校验';
  const raw = record(value, what);
  return {
    declared_content_hash: hexText(raw['declared_content_hash'], `${what}.declared_content_hash`),
    listing_content_hash: hexText(raw['listing_content_hash'], `${what}.listing_content_hash`),
    actual_content_hash: hexText(raw['actual_content_hash'], `${what}.actual_content_hash`),
    matches: flag(raw['matches'], `${what}.matches`),
    listed_files: count(raw['listed_files'], `${what}.listed_files`),
    actual_files: count(raw['actual_files'], `${what}.actual_files`),
    declared_total_bytes: decimalBytes(raw['declared_total_bytes'], `${what}.declared_total_bytes`),
    actual_total_bytes: decimalBytes(raw['actual_total_bytes'], `${what}.actual_total_bytes`),
    problems: textArray(raw['problems'], `${what}.problems`),
  };
}

/** 一个包里读不出清单的目录：只回报名字与宿主给的中文说明。 */
export function parseContentPackRejection(value: unknown, index: number): ContentPackRejection {
  const what = `rejected[${String(index)}]`;
  const raw = record(value, what);
  return {
    pack_id: nonEmptyText(raw['pack_id'], `${what}.pack_id`),
    message: text(raw['message'], `${what}.message`),
  };
}

/**
 * `list_content_packs` 的答案。
 *
 * `rejected` 与 `packs` 是两回事：前者是「目录在、但读不成一个包」，后者是能用的包。
 * 合成一条会让「3 个包里有 1 个坏了」看起来像「2 个包」。
 */
export function parseContentPackList(value: unknown): ContentPackList {
  const raw = record(value, 'list_content_packs');
  const packs = raw['packs'];
  if (!Array.isArray(packs)) {
    throw new ContentPackDecodeError(`list_content_packs.packs 应该是数组，实际是 ${describe(packs)}`);
  }
  const rejected = raw['rejected'];
  if (!Array.isArray(rejected)) {
    throw new ContentPackDecodeError(
      `list_content_packs.rejected 应该是数组，实际是 ${describe(rejected)}`,
    );
  }
  return {
    packs: packs.map((item) => parseContentPackSummary(item)),
    rejected: rejected.map((item, index) => parseContentPackRejection(item, index)),
  };
}

/** `read_content_pack` 的答案：摘要 + 文件清单 + 这一次算出来的校验结果。 */
export function parseContentPackDetail(value: unknown): ContentPackDetail {
  const raw = record(value, 'read_content_pack');
  const files = raw['files'];
  if (!Array.isArray(files)) {
    throw new ContentPackDecodeError(`read_content_pack.files 应该是数组，实际是 ${describe(files)}`);
  }
  return {
    summary: parseContentPackSummary(raw['summary'], 'read_content_pack.summary'),
    files: files.map((item, index) => parseContentPackFile(item, index)),
    verification: parseContentPackVerification(raw['verification']),
  };
}

/** `export_content_pack` 的答案。 */
export function parseContentPackArchiveReport(value: unknown): ContentPackArchiveReport {
  const what = 'export_content_pack';
  const raw = record(value, what);
  return {
    pack_id: nonEmptyText(raw['pack_id'], `${what}.pack_id`),
    archive_path: nonEmptyText(raw['archive_path'], `${what}.archive_path`),
    file_count: count(raw['file_count'], `${what}.file_count`),
    bytes_written: decimalBytes(raw['bytes_written'], `${what}.bytes_written`),
    content_hash: hexText(raw['content_hash'], `${what}.content_hash`),
    correlation_id: text(raw['correlation_id'], `${what}.correlation_id`),
  };
}

/** `create_world` 的答案：新世界的身份，以及它到底用了哪个包。 */
export function parseCreatedWorldReport(value: unknown): CreatedWorldReport {
  const what = 'create_world';
  const raw = record(value, what);
  return {
    world_id: hexText(raw['world_id'], `${what}.world_id`),
    name: nonEmptyText(raw['name'], `${what}.name`),
    tick: decimalBytes(raw['tick'], `${what}.tick`),
    revision: decimalBytes(raw['revision'], `${what}.revision`),
    directory: nonEmptyText(raw['directory'], `${what}.directory`),
    content_pack: nonEmptyText(raw['content_pack'], `${what}.content_pack`),
    content_origin: nonEmptyText(raw['content_origin'], `${what}.content_origin`),
    state_hash: hexText(raw['state_hash'], `${what}.state_hash`),
    correlation_id: text(raw['correlation_id'], `${what}.correlation_id`),
  };
}

/* --------------------------------------------------------- 成因与说法 */

/**
 * 读 `details.reason`。
 *
 * 这条传线上会出现三种形状（与 `toTypedApiError` 处理的三种相同）：序列化后的 `ApiError`
 * 对象、它的 JSON 字符串、以及 message 就是那段 JSON 的 `Error`。`details` 是不透明 JSON，
 * 全仓库只有这里和 media 会往里看。
 */
export function readContentPackReason(value: unknown): string | null {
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
export function contentPackMessageOf(value: unknown): string {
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

/** 一个原因码在界面上的四段话。 */
export interface ReasonCopy {
  readonly title: string;
  readonly explanation: string;
  readonly recovery: string;
  readonly retryable: boolean;
}

/**
 * 十六个原因码的中文目录。`Record<ContentPackReason, …>` 保证少一条就编译不过：
 * 宿主加了新原因词时，这里必须先想好怎么跟人说，而不是让它落到「未知原因」。
 */
const REASON_COPY: Record<ContentPackReason, ReasonCopy> = {
  [REASON_CONTENT_HASH_MISMATCH]: {
    title: '包的内容与清单对不上（content-hash-mismatch）',
    explanation:
      '磁盘上实际文件的摘要、清单列出的摘要、清单自己声明的内容摘要，三者不一致：包被手工改过、拷贝时漏了文件，或者打包时就没写对。这样的包载入后，世界会读到「名不副实」的数据。',
    recovery:
      '重新导入原始的 .wcpack.zip；如果内容确实要改，就在源目录改完后重新导出一次，让三份摘要一起更新。原样重试不会让摘要变一致。',
    retryable: false,
  },
  [REASON_DATASET_VERSION_INCOMPATIBLE]: {
    title: '数据集版本与当前宿主不兼容（dataset-version-incompatible）',
    explanation:
      '包声明的 dataset_version 不是当前宿主支持的那一版。版本不同意味着字段的含义可能已经变了，强行载入会让世界读到宿主不认识的字段，或者把旧字段当成新字段。',
    recovery: '换一个与当前宿主配套的内容包，或升级宿主/重新导出这个包。这一条只能靠换版本解决。',
    retryable: false,
  },
  [REASON_CONTENT_PACK_UNREADABLE]: {
    title: '这个包读不出来（content-pack-unreadable）',
    explanation:
      '目录在，但清单读不出来：可能是文件缺失、JSON 损坏、权限不足，或者那个目录根本不是内容包。宿主不会猜，直接把它放进 rejected 列表。',
    recovery: '检查该目录的权限与文件完整性；确认无误后重新导入一份。权限修好后重试是可以成功的。',
    retryable: true,
  },
  [REASON_CONTENT_PACK_EXISTS]: {
    title: '同名的包已经存在（content-pack-exists）',
    explanation:
      '目标 pack_id 在数据目录里已经有一份了。新建与导入都不会覆盖已有包——覆盖等于悄悄替换掉别人的内容，所以宿主选择拒绝。',
    recovery: '换一个 pack_id 再试，或者先删除/导出旧的包（删除不可撤销，导出可以先留一份备份）。',
    retryable: false,
  },
  [REASON_CONTENT_PACK_UNKNOWN]: {
    title: '找不到这个内容包（unknown-content-pack）',
    explanation:
      '数据目录里没有这个 pack_id 对应的包：可能刚被删除，也可能被打错字，或者它本来就不是用户包。',
    recovery: '刷新列表看清现在的包名再操作；如果它是内置包，试的时候请注意 builtin 表示内置的那一份。',
    retryable: true,
  },
  [REASON_INVALID_PACK_ID]: {
    title: '包名不合法（invalid-pack-id）',
    explanation:
      `只允许 ASCII 字母、数字、连字符与下划线，最长 ${String(PACK_ID_MAX_BYTES)} 字节。包名就是目录名，所以中文、空格、路径分隔符、点号都不接受。`,
    recovery: '按上面的规则改名，例如 my-pack_01；改好之后再点一次。',
    retryable: false,
  },
  [REASON_UNKNOWN_PACK_SOURCE]: {
    title: '来源不认识（unknown-pack-source）',
    explanation: '新建内容包只接受 builtin（复制内置包）与 blank（生成最小可用包）两种来源。',
    recovery: '在界面上选择内置包或空白包之一；这一条不该由自由输入触发。',
    retryable: false,
  },
  [REASON_DESTINATION_EXISTS]: {
    title: '目标文件已存在，导出不会覆盖（destination-exists）',
    explanation:
      '导出写入之前会检查目标路径：已经有一个同名文件在那里。覆盖一份归档等于毁掉别人上次的导出，所以宿主拒绝。',
    recovery: '换一个文件名或目录再导出；确实要替换的话，先把旧文件移走。',
    retryable: false,
  },
  [REASON_INVALID_PACK_PATH]: {
    title: '这不是包内的合法相对路径（invalid-pack-path）',
    explanation:
      '只接受用斜杠分隔、落在包目录内的相对路径。绝对路径、盘符、反斜杠、结尾斜杠、空段与 . 或 .. 段都会被拒——它们能让一次「保存文档」写到包外面去。',
    recovery: '从详情里文件清单那一行复制路径再试；界面上点开那一行，路径就是对的。',
    retryable: false,
  },
  [REASON_UNKNOWN_PACK_FILE]: {
    title: '包里没有这个文件（unknown-pack-file）',
    explanation:
      '路径本身合法，但包目录里没有这份文件（或者它不在清单里）。编辑器只改已有的文档，不借保存动作凭空造出新文件：新增文档要走导入，那样清单与摘要才有一次完整的重算。',
    recovery: '刷新详情，按现在文件清单里的路径打开；要新增文档就导出一份新包。',
    retryable: true,
  },
  [REASON_PACK_FILE_TOO_LARGE]: {
    title: '文档超过单个文件的大小上限（pack-file-too-large）',
    explanation:
      '单个文件的上限是 512 MiB。超过它的文本不可能是一份人工编辑的规则或模板，多半是拿错了文件。',
    recovery: '确认打开的是不是那份文档；真的需要更大体积，就得改成分多个文档、互相引用。',
    retryable: false,
  },
  [REASON_PACK_FILE_NOT_TEXT]: {
    title: '这个文件不是 UTF-8 文本（pack-file-not-utf8）',
    explanation:
      '内容包的 13 份文档都是 JSON 文本；读出来不是合法 UTF-8，说明这份文件已经损坏，或者被别的工具写进了二进制内容。文本编辑器显示不了它，也不能拿它去保存。',
    recovery: '从导出的归档或备份里恢复这份文件；不要用编辑器保存它。',
    retryable: false,
  },
  [REASON_INVALID_PACK_JSON]: {
    title: '内容不是合法的 JSON（invalid-pack-json）',
    explanation:
      '保存之前会先把整段文本按 JSON 解析一遍：括号、逗号、引号、尾随逗号只要有一处不对就会被拒。被拒的字节不会写进包，磁盘上还是原来那份。',
    recovery: '把 JSON 改对再保存；不想改了就点「还原」，把编辑区退回到磁盘上的版本。',
    retryable: true,
  },
  [REASON_PACK_CONTENT_REJECTED]: {
    title: '内容没通过包的结构校验（pack-content-rejected）',
    explanation:
      '合法 JSON 只是入场券。宿主还会在临时副本上按顺序跑结构、物质规则与配方图三关：字段缺了、引用了不存在的物种或材料、配方图出现环，都会在这一步被拦下。文件一个字都没有改动。',
    recovery: '看消息里点名的那份文档与字段，补齐或改对再保存；拿不准就先「还原」，回到能载入的那一版。',
    retryable: true,
  },
  [REASON_PACK_MANIFEST_READ_ONLY]: {
    title: 'manifest.json 由工具重算，不能直接编辑（pack-manifest-read-only）',
    explanation:
      '清单里登记着每份文档的 sha256 与字节数，还有它自己的 content_hash。手工改清单会让三份摘要立刻对不上，包就再也载入不了。它的正确值只能由宿主在保存文档时重算出来。',
    recovery: '清单可以点开看，但不保存；改任何一份文档时，清单会被自动更新。',
    retryable: false,
  },
  [REASON_PACK_FILE_CHANGED_SINCE_OPEN]: {
    title: '这份文档在打开后被别处改过，保存已取消（pack-file-changed-since-open）',
    explanation:
      '打开这份文档时记下了它的 sha256，保存时宿主拿它和磁盘上现在的字节比对，发现已经不是同一份了：外部编辑器、另一个窗口或者别的工具在这段时间里改过它。此时照写会静默盖掉别人的改动，所以宿主整次取消，盘上一个字节都没动。',
    recovery:
      '先「重新读取」把磁盘上的现状和新的摘要拉进编辑区，看清别人改了什么，再决定怎么合。草稿还在，需要的话先复制出来。',
    retryable: true,
  },
};

/** 原因码是不是我们认识的那十六个。 */
function isContentPackReason(value: string): value is ContentPackReason {
  return Object.prototype.hasOwnProperty.call(REASON_COPY, value);
}

/** 一个原因码的中文说法；不认识时返回 null（调用方落回错误码目录）。 */
export function describeContentPackReason(reason: string | null): ReasonCopy | null {
  if (reason === null || !isContentPackReason(reason)) {
    return null;
  }
  return REASON_COPY[reason];
}

/**
 * 把一次失败翻成面板要显示的三段：标题、解释、怎么办。
 *
 * 顺序是有意的：先认本地拒绝（没有往返），再认解码失败（数据与契约不符），然后按原因码
 * 分支，最后落回共享的 `ErrorCode` 目录。`ErrorCode` 是冻结的十个值，这里不发明第十一个——
 * 原因码只影响这段散文，不改码。
 */
export function explainContentPackError(value: unknown): ContentPackFailure {
  if (value instanceof ContentPackRequestError) {
    const copy = describeContentPackReason(value.reason);
    return {
      kind: 'not_retryable',
      code: value.code,
      detail: value.message,
      title: copy?.title ?? '这个请求还发不出去（参数）',
      explanation: `请求在离开页面之前就被拒绝了：${value.message}。没有发给宿主，也没有产生任何磁盘改动。`,
      recovery: copy?.recovery ?? '按提示改表单；改对之后按钮才应该被按下。',
      retryable: false,
      correlationId: '',
      reason: value.reason,
    };
  }

  if (value instanceof ContentPackDecodeError) {
    return {
      kind: 'not_retryable',
      code: ErrorCode.Internal,
      detail: value.message,
      title: '内容包数据与冻结的契约不一致',
      explanation:
        '宿主返回的内容包数据与页面声明的形状不符：字段缺失、字节数不是十进制字符串、摘要里出现了非十六进制字符，或者列表少了 rejected。页面拒绝渲染它——把读不准的数据当成「包是好的」，比报错更危险。',
      recovery: '这是契约不一致，原样重试不会修复。请记录详细信息并报告，等待 app-api 与前端类型对齐。',
      retryable: false,
      correlationId: '',
      reason: null,
    };
  }

  const reason = readContentPackReason(value);
  const copy = describeContentPackReason(reason);
  const base = explainProjectionError(value);

  if (copy === null) {
    return { ...base, reason };
  }

  return {
    ...base,
    kind: copy.retryable ? 'retryable' : 'not_retryable',
    retryable: copy.retryable,
    title: copy.title,
    explanation: copy.explanation,
    recovery: copy.recovery,
    reason,
  };
}

/* --------------------------------------------------------- 人话格式化 */

/**
 * 字节数的人话。
 *
 * 精确值永远来自宿主的十进制字符串（不转 `number`）；只有在字符串短到 `number` 能精确
 * 表示、且确实超过 1 KB 时，才补一个「约 X KB」的参考值。两者并列，近似值不冒充精确值。
 */
export function describeBytes(raw: string): string {
  const suffix = ` ${raw} 字节`;
  if (!DECIMAL.test(raw) || raw.length > 15) {
    return raw.trim() === '' ? '未知字节数' : raw;
  }
  const bytes = Number(raw);
  if (bytes < 1024) {
    return raw === '' ? '未知字节数' : suffix.trim();
  }
  const units = ['KB', 'MB', 'GB', 'TB'];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${suffix.trim()}（约 ${value.toFixed(1)} ${units[unit]}）`;
}

/** 来源的人话。宿主目前只给 builtin / user，别的值原样显示，不猜。 */
export function describeOrigin(origin: string): string {
  if (origin === 'builtin') {
    return '内置包';
  }
  if (origin === 'user') {
    return '用户包';
  }
  return origin;
}

/* ----------------------------------------------------- 生产实现与本地检查 */

function requirePackId(raw: string, what: string): string {
  const packId = raw.trim();
  if (packId === '') {
    throw new ContentPackRequestError(`${what}需要一个 pack_id：包身份就是数据目录里的目录名`, {
      reason: REASON_INVALID_PACK_ID,
    });
  }
  if (!isValidPackId(packId)) {
    throw new ContentPackRequestError(
      `${what}的 pack_id ${JSON.stringify(packId)} 不合法：只允许 ASCII 字母、数字、连字符与下划线，最长 ${String(PACK_ID_MAX_BYTES)} 字节`,
      { reason: REASON_INVALID_PACK_ID },
    );
  }
  return packId;
}

/**
 * 包内相对路径的本地预检。
 *
 * 这一层只挡掉一眼就能看出来的越界写法（绝对路径、盘符、反斜杠、空段、. 与 .. 段、
 * 结尾斜杠），真正的裁决在宿主那边：它还要逐段查符号链接、确认文件真在包里。
 * 本地先拒是为了不拿一次磁盘往返去换一句本来就能说清的话。
 */
function requirePackPath(raw: string, what: string): string {
  const path = raw.trim();
  if (path === '') {
    throw new ContentPackRequestError(`${what}需要一个包内相对路径（例如 rules/biosphere.json）`, {
      reason: REASON_INVALID_PACK_PATH,
    });
  }
  const segments = path.split('/');
  const escapes =
    path.startsWith('/') ||
    path.includes('\\') ||
    path.includes(':') ||
    path.endsWith('/') ||
    segments.some((segment) => segment === '' || segment === '.' || segment === '..');
  if (escapes) {
    throw new ContentPackRequestError(
      `${what}的路径 ${JSON.stringify(path)} 不是包内相对路径：只接受用斜杠分隔、落在包目录内的写法`,
      { reason: REASON_INVALID_PACK_PATH },
    );
  }
  return path;
}

/** 生产实现：十条命令各一次 `invoke`，返回值一律走解码。 */
export function createTauriContentPackClient(): ContentPackClient {
  return {
    async list() {
      const answer: unknown = await invoke(LIST_CONTENT_PACKS_COMMAND);
      return parseContentPackList(answer);
    },

    async read(packId) {
      const id = requirePackId(packId, '读取内容包');
      const answer: unknown = await invoke(READ_CONTENT_PACK_COMMAND, { pack_id: id });
      return parseContentPackDetail(answer);
    },

    async create(input) {
      const id = requirePackId(input.packId, '新建内容包');
      if (input.source !== 'builtin' && input.source !== 'blank') {
        throw new ContentPackRequestError(
          `新建内容包的来源只能是 builtin 或 blank，收到 ${describe(input.source)}`,
          { reason: REASON_UNKNOWN_PACK_SOURCE },
        );
      }
      const answer: unknown = await invoke(CREATE_CONTENT_PACK_COMMAND, {
        pack_id: id,
        source: input.source,
      });
      return parseContentPackDetail(answer);
    },

    async remove(packId) {
      const id = requirePackId(packId, '删除内容包');
      const answer: unknown = await invoke(DELETE_CONTENT_PACK_COMMAND, { pack_id: id });
      return parseContentPackSummary(answer, 'delete_content_pack');
    },

    async importArchive(input) {
      const source = input.source.trim();
      if (source === '') {
        throw new ContentPackRequestError('导入需要一个 .wcpack.zip 的路径', {
          reason: REASON_CONTENT_PACK_UNREADABLE,
        });
      }
      const payload: Record<string, unknown> = { source };
      // pack_id 省掉时宿主用归档文件名去扩展名当包名；给了就必须先过同一条规则。
      const rawPackId = input.packId?.trim() ?? '';
      if (rawPackId !== '') {
        payload['pack_id'] = requirePackId(rawPackId, '导入内容包');
      }
      const answer: unknown = await invoke(IMPORT_CONTENT_PACK_COMMAND, payload);
      return parseContentPackDetail(answer);
    },

    async exportArchive(input) {
      const id = requirePackId(input.packId, '导出内容包');
      const destination = input.destination.trim();
      if (destination === '') {
        // 没给路径不是「目标已存在」，所以不挂原因码：挂错了会把人指到「换个文件名」上去。
        throw new ContentPackRequestError('导出需要一个目标路径（一个还不存在的 .wcpack.zip 文件）');
      }
      const answer: unknown = await invoke(EXPORT_CONTENT_PACK_COMMAND, {
        pack_id: id,
        destination,
      });
      return parseContentPackArchiveReport(answer);
    },

    async verify(packId) {
      const id = requirePackId(packId, '校验内容包');
      const answer: unknown = await invoke(VERIFY_CONTENT_PACK_COMMAND, { pack_id: id });
      return parseContentPackVerification(answer);
    },

    async createWorld(input) {
      const archetype = input.archetype.trim();
      if (archetype === '') {
        throw new ContentPackRequestError('建世界需要选一个世界档案（archetype）');
      }
      const seed = input.seed.trim();
      if (seed === '') {
        throw new ContentPackRequestError('建世界需要给一个种子（seed）');
      }
      const payload: Record<string, unknown> = { archetype, seed };
      const name = input.name?.trim() ?? '';
      if (name !== '') {
        payload['name'] = name;
      }
      const contentPack = input.contentPack?.trim() ?? '';
      if (contentPack !== '' && contentPack !== 'builtin') {
        payload['content_pack'] = requirePackId(contentPack, '建世界');
      } else if (contentPack === 'builtin') {
        payload['content_pack'] = contentPack;
      }
      const ruleset = input.ruleset?.trim() ?? '';
      if (ruleset !== '') {
        payload['ruleset'] = ruleset;
      }
      const answer: unknown = await invoke(CREATE_WORLD_COMMAND, payload);
      return parseCreatedWorldReport(answer);
    },

    async readFile(packId, path) {
      const id = requirePackId(packId, '读取文档');
      const relative = requirePackPath(path, '读取文档');
      const answer: unknown = await invoke(READ_CONTENT_PACK_FILE_COMMAND, {
        pack_id: id,
        path: relative,
      });
      return parseContentPackFileContent(answer);
    },

    async readRulesets(packId) {
      const id = requirePackId(packId, '读取规则集清单');
      let content: string;
      try {
        const answer: unknown = await invoke(READ_CONTENT_PACK_FILE_COMMAND, {
          pack_id: id,
          path: RULESETS_DOCUMENT,
        });
        content = parseContentPackFileContent(answer).content;
      } catch (error) {
        // 只有「包里没这份文档」算正常：用户包可能是照着旧版本抄的。
        if (readContentPackReason(error) === REASON_UNKNOWN_PACK_FILE) {
          return [];
        }
        throw error;
      }
      return parseRulesets(content);
    },

    async writeFile(input) {
      const id = requirePackId(input.packId, '保存文档');
      const relative = requirePackPath(input.path, '保存文档');
      // 清单是重算出来的，不是编辑出来的：本地就拒，别让人以为改得动。
      if (relative === PACK_MANIFEST_NAME) {
        throw new ContentPackRequestError('manifest.json 由宿主重算，不能在编辑器里保存', {
          reason: REASON_PACK_MANIFEST_READ_ONLY,
        });
      }
      const payload: Record<string, unknown> = {
        pack_id: id,
        path: relative,
        content: input.content,
      };
      // 只在真的知道「打开时是哪一份」时才带上：空值等于没给，宿主那边按后写覆盖处理，
      // 免得把「不知道」写成一个永远对不上的摘要。
      const expected = input.expectedSha256?.trim() ?? '';
      if (expected !== '') {
        payload['expected_sha256'] = expected;
      }
      const answer: unknown = await invoke(WRITE_CONTENT_PACK_FILE_COMMAND, payload);
      return parseContentPackFileWriteResult(answer, relative);
    },
  };
}
