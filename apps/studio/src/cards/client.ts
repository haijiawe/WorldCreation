/**
 * 卡片读取路径（`list_character_cards` / `get_character_card`，JOB-0027）的传输层。
 *
 * 卡片是一件*可移植的派生工件*：它落在
 * `<data_dir>/worlds/<world_id>/cards/character-<card_id>/`，与存档并列而绝不在
 * 存档之内，且 `state_hash` 不覆盖它。这就是下面的类型自成一模块
 * 而不是投影行的原因：卡片是世界 *导出* 的东西，
 * 而不是世界 *是* 的东西。
 *
 * 线路形状（本 job 冻结；见 `jobs/JOB-0027-card-ui/contract.md`）：
 *
 *   list_character_cards(world_id) ->
 *     { world_id, total, unreadable, correlation_id,
 *       cards: [{ card_id, readable, name, epithet, created_by, being_bound, problem }] }
 *
 *   get_character_card(world_id, card_id) ->
 *     { card: { schema_version, card_id, name, epithet, description, tags, being_id,
 *               created_by },
 *       report: { manifest_schema_version, card_schema_version, export_kind, world_id,
 *                 card_id, directory, content_hash, created, being_bound, warnings,
 *                 correlation_id } }
 *
 * 为何手写：`packages/contracts` 由 Rust DTO 清单生成，而卡片
 * DTO 不在其中（`just check-generated` 必须保持逐字节相同）。正如 JOB-0025
 * 为叙事批次所做的，形状在这里声明并在运行时校验，所以 Rust 与
 * TypeScript 之间的漂移表现为解码失败，而不是一个悄悄显示
 * 错误文本的面板。
 *
 * 解码器在"字段类型正确"之外还强制什么：
 *
 *   * `total` 计行数，`unreadable` 计不可读的行数。不一致的列表
 *     不是有视觉 bug 的列表：两个数字之一在撒谎，说
 *     many cards exist, and the panel's "N 张卡片，其中 M 张读不出来" line would be wrong.
 *   * 可读的行必须携带其文本（`name`、`created_by`）且没有 `problem`；
 *     不可读的行必须携带 `problem`。这是 app-api 自己的不变量，在此重申
 *     使"悄悄丢弃"或"凭空编造空白名"无法冒充合法线路数据。
 */
import { invoke } from '@tauri-apps/api/core';

import { draftProblems } from './cardLimits';

/** 列表 command（宿主 `list_character_cards`，CAP-079）。 */
export const LIST_CARDS_COMMAND = 'list_character_cards';

/** 单卡 command（宿主 `get_character_card`，CAP-079）。 */
export const GET_CARD_COMMAND = 'get_character_card';

/**
 * 创建 command（宿主 `create_character_card`，CAP-079 / JOB-0052）。
 *
 * 在本批次之前，宿主能创建卡片而没有任何页面调用它：注册了
 * 十八个 command，其中七个完全没有调用点，卡片只有靠别的
 * 工具手工写 `cards/` 才能出现。名字只拼一次，就在这里，使客户端与其测试
 * 不会对它产生分歧。
 */
export const CREATE_CARD_COMMAND = 'create_character_card';
/** 导出 command（宿主 `export_character_card`，CAP-079 / JOB-0053）。 */
export const EXPORT_CARD_COMMAND = 'export_character_card';
/** 导入 command（宿主 `import_character_card`，CAP-079 / JOB-0053）。 */
export const IMPORT_CARD_COMMAND = 'import_character_card';

/** 按 app-api 拼法表示的卡片 id：32 个大写 base32 字符（`A`-`Z`、`2`-`7`）。 */
export const CARD_ID_PATTERN = /^[A-Z2-7]{32}$/;

/** 按 app-api 拼法表示的 sha256 摘要：64 位小写十六进制。 */
const SHA256_PATTERN = /^[0-9a-f]{64}$/;

/**
 * 列表的一行：面板不读卡片文件就能显示的东西。
 *
 * `readable` 是该行自己的裁决。为 `false` 时没有文本可显示 —— 不是
 * 空串，而是根本没有文本 —— 而 `problem` 说明原因，使面板能标记该行
 * 而不是丢掉它。
 */
export interface CharacterCardSummary {
  readonly card_id: string;
  readonly readable: boolean;
  /** 卡片的 `name`，卡片读不出时为 `null`。 */
  readonly name: string | null;
  /** 卡片的 `epithet`，或 `null`（没有时亦然）。 */
  readonly epithet: string | null;
  /** 卡片的来源词（`manual` / `ai`），不可读时为 `null`。 */
  readonly created_by: string | null;
  /** 卡片提到的 being 是否仍由该世界持有？ */
  readonly being_bound: boolean;
  /**
   * 卡片为何读不出：来自 `CARD_REASONS` 的冻结卡片原因词，或失败时没有
   * 卡片原因则用 `ErrorCode` 拼法（两者都是封闭词汇表）。
   * 恰好在 `readable` 时为 `null`。
   */
  readonly problem: string | null;
}

/** 列表 payload（app-api 中的 `CharacterCardList`）。 */
export interface CharacterCardList {
  readonly world_id: string;
  /** 找到的卡片目录数；等于 `cards.length`。 */
  readonly total: number;
  /** 其中 `readable: false` 的行数。 */
  readonly unreadable: number;
  /** 按 `card_id` 升序排列的行。 */
  readonly cards: readonly CharacterCardSummary[];
  readonly correlation_id: string;
}

/** 存储的文档，逐字原样：这里每个文本字段都出自 `card.json`。 */
export interface CharacterCard {
  readonly schema_version: number;
  readonly card_id: string;
  readonly name: string;
  readonly epithet: string | null;
  readonly description: string;
  readonly tags: readonly string[];
  readonly being_id: string | null;
  readonly created_by: string;
}

/** 详情视图在文本旁边展示的 manifest 事实。 */
export interface CharacterCardReport {
  readonly manifest_schema_version: number;
  readonly card_schema_version: number;
  readonly export_kind: string;
  readonly world_id: string;
  readonly card_id: string;
  readonly directory: string;
  readonly content_hash: string;
  readonly created: boolean;
  readonly being_bound: boolean;
  readonly warnings: readonly string[];
  readonly correlation_id: string;
}

/** 一张经验证的卡片：文档加上证明它已被验证的报告。 */
export interface CharacterCardView {
  readonly card: CharacterCard;
  readonly report: CharacterCardReport;
}

/**
 * 调用方提交的草稿：冻结的 `CharacterCardDraft` 形状。
 *
 * 上限在这里重复而不是导入，因为卡片 DTO 刻意不在
 * `packages/contracts` 中（见模块头）：没有生成的类型可导入，而加一个
 * 会改变 `just check-generated`。每个数字都点名它所镜像的 Rust 常量；
 * 面板拒绝宿主会拒绝的东西，所以过长的名字不会变成一次往返。
 */
export interface CharacterCardDraft {
  readonly name: string;
  readonly epithet?: string;
  readonly description: string;
  readonly tags?: readonly string[];
  readonly being_id?: string;
  readonly created_by: 'manual' | 'ai';
}

/**
 * 五个草稿上限住在 `cardLimits.ts` —— 一处家，由本模块和两个表单共享。
 *
 * 它们在这里再导出，因为线路形状是从本模块读取的，而镜像宿主上限的调用方
 * 本就从本文件读 `CharacterCardDraft`。数值本身不再重复拼写：
 * `CardCreateForm` 的 `maxLength` 和 `CardEditForm` 的计数器读同一张表，
 * 所以两个表单不可能在"太长"上与传输层分歧。
 */
export {
  MAX_DESCRIPTION_BYTES,
  MAX_EPITHET_BYTES,
  MAX_NAME_BYTES,
  MAX_TAGS,
  MAX_TAG_BYTES,
} from './cardLimits';

/** 创建 command 要什么：一个世界加一份草稿。 */
export interface CreateCardOptions {
  readonly worldId: string;
  readonly draft: CharacterCardDraft;
}

/** 列表要什么：永远是一个具体世界，绝不是"屏幕上的世界"。 */
export interface CardsListOptions {
  readonly worldId: string;
}

/** 详情要什么：一个世界中的一张卡片。 */
export interface CardDetailOptions {
  readonly worldId: string;
  readonly cardId: string;
}

export interface CardsClient {
  listCards(options: CardsListOptions): Promise<CharacterCardList>;
  getCard(options: CardDetailOptions): Promise<CharacterCardView>;
  /** 创建一张卡片并返回它的经验证报告。 */
  createCard(options: CreateCardOptions): Promise<CharacterCardReport>;
  /** 把一张存储的卡片写到 `destination`，作为经验证的工件目录。 */
  exportCard(options: CardExportOptions): Promise<CharacterCardReport>;
  /** 把卡片工件目录读回该世界的 `cards/`。 */
  importCard(options: CardImportOptions): Promise<CharacterCardReport>;
}

/** 一张卡片写到哪里，以及哪一张卡片。 */
export interface CardExportOptions {
  readonly worldId: string;
  readonly cardId: string;
  readonly destination: string;
}

/** 读哪个工件目录，读进哪个世界。 */
export interface CardImportOptions {
  readonly worldId: string;
  readonly source: string;
}

/** 一个不匹配上述冻结形状的 payload。 */
export class CardsDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'CardsDecodeError';
  }
}

/** 客户端在离开页面前就拒绝的请求。 */
export class CardsRequestError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'CardsRequestError';
  }
}

/** command 参数：冻结的 snake_case 参数名。 */
interface ListWireRequest {
  readonly [key: string]: unknown;
  world_id: string;
}

interface GetWireRequest {
  readonly [key: string]: unknown;
  world_id: string;
  card_id: string;
}

/**
 * 校验调用方传入的世界 id。
 *
 * 宿主声明 `world_id: String`（不是 `Option<String>`），所以与叙事查询不同，
 * 该 command 没有"当前世界"简写：空 id 是请求错误，不是
 * 对屏幕上世界的请求。
 */
function requireWorldId(worldId: string): string {
  const trimmed = worldId.trim();
  if (trimmed === '') {
    throw new CardsRequestError(
      'worldId is empty: the card list is always scoped to one world (contract §2)',
    );
  }
  return trimmed;
}

/** 在到达宿主前校验一个卡片 id。 */
function requireCardId(cardId: string): string {
  const trimmed = cardId.trim();
  if (!CARD_ID_PATTERN.test(trimmed)) {
    throw new CardsRequestError(
      `cardId ${describe(cardId)} is not a card identifier: 32 uppercase base32 characters (contract §2)`,
    );
  }
  return trimmed;
}

function buildListRequest(options: CardsListOptions): ListWireRequest {
  return { world_id: requireWorldId(options.worldId) };
}

/**
 * 按宿主强制的同一组上限校验草稿。
 *
 * 宿主仍是权威 —— 它会再次校验每个字段 —— 但一个让 200 字节名字
 * 离开窗口的页面已经辜负了用户：答复本可在表单里给出时，
 * 拒绝却带着 correlation id 以 `INVALID_ARGUMENT` 回来。
 *
 * 返回线路草稿，缺省的可选字段被省略而不是传 `null`：宿主的
 * `CharacterCardDraft` 对它们用 `#[serde(default)]`、对结构体用 `deny_unknown_fields`，
 * 所以该是 `Option` 的地方传 `null` 是解码错误，而不是空值。
 */
function buildDraft(draft: CharacterCardDraft): Record<string, unknown> {
  // 上限由 `cardLimits.draftProblems` 强制，本模块和两个
  // 表单都用它：一条规则、一组数字。按宿主检查顺序的第一个问题
  // 保持这个函数原先手写拼出的消息，所以针对旧客户端写下的日志行
  // 仍与面板显示的内容匹配。
  const problems = draftProblems(draft);
  if (problems.length > 0) {
    throw new CardsRequestError(problems[0].message);
  }

  const wire: Record<string, unknown> = {
    name: draft.name,
    description: draft.description,
    created_by: draft.created_by,
  };

  if (draft.epithet !== undefined) {
    wire['epithet'] = draft.epithet;
  }

  if (draft.tags !== undefined) {
    wire['tags'] = [...draft.tags];
  }

  if (draft.being_id !== undefined) {
    wire['being_id'] = draft.being_id;
  }

  return wire;
}

function buildCreateRequest(options: CreateCardOptions): Record<string, unknown> {
  return {
    world_id: requireWorldId(options.worldId),
    draft: buildDraft(options.draft),
  };
}

function buildExportRequest(options: CardExportOptions): Record<string, unknown> {
  const destination = options.destination.trim();
  if (destination.length === 0) {
    throw new CardsRequestError('destination is empty: an export needs somewhere to write');
  }
  return {
    world_id: requireWorldId(options.worldId),
    card_id: requireCardId(options.cardId),
    destination,
  };
}

function buildCardImportRequest(options: CardImportOptions): Record<string, unknown> {
  const source = options.source.trim();
  if (source.length === 0) {
    throw new CardsRequestError('source is empty: an import needs an artifact directory');
  }
  return {
    world_id: requireWorldId(options.worldId),
    source,
  };
}

function buildGetRequest(options: CardDetailOptions): GetWireRequest {
  return {
    world_id: requireWorldId(options.worldId),
    card_id: requireCardId(options.cardId),
  };
}

/** 生产客户端：一次 `invoke`，然后严格解码，最后做回声交叉检查。 */
export function createTauriCardsClient(): CardsClient {
  return {
    async listCards(options) {
      const request = buildListRequest(options);
      const raw = await invoke<unknown>(LIST_CARDS_COMMAND, request);
      const list = parseCharacterCardList(raw);
      if (list.world_id !== request.world_id) {
        throw new CardsDecodeError(
          `cards.world_id is ${list.world_id} but the request was scoped to ${request.world_id}`,
        );
      }
      return list;
    },

    async createCard(options) {
      const request = buildCreateRequest(options);
      const raw = await invoke<unknown>(CREATE_CARD_COMMAND, request);
      const report = parseCharacterCardReport(raw, 'report');
      // 与两个读取相同的回声纪律：属于另一个世界的报告是传输或
      // 接线 bug，显示它会把一个世界的卡片事实放到另一个世界的面板下。
      if (report.world_id !== request.world_id) {
        throw new CardsDecodeError(
          `report.world_id is ${report.world_id} but the request was scoped to ${request.world_id}`,
        );
      }
      // `created: false` 不是失败：卡片 id 由草稿内容派生，所以
      // 创建同一张卡片两次会找到相同工件，宿主报告它
      // 什么都没写。把它当作错误会把第二次按键变成一次
      // 解码失败，恰与宿主幂等性的用途相反。
      return report;
    },

    async exportCard(options) {
      const request = buildExportRequest(options);
      const raw = await invoke<unknown>(EXPORT_CARD_COMMAND, request);
      const report = parseCharacterCardReport(raw, 'report');
      if (report.world_id !== request.world_id) {
        throw new CardsDecodeError(
          `report.world_id is ${report.world_id} but the request was scoped to ${request.world_id}`,
        );
      }
      if (report.card_id !== request.card_id) {
        throw new CardsDecodeError(
          `report.card_id is ${report.card_id} but the request asked for ${request.card_id}`,
        );
      }
      return report;
    },

    async importCard(options) {
      const request = buildCardImportRequest(options);
      const raw = await invoke<unknown>(IMPORT_CARD_COMMAND, request);
      const report = parseCharacterCardReport(raw, 'report');
      if (report.world_id !== request.world_id) {
        throw new CardsDecodeError(
          `report.world_id is ${report.world_id} but the request was scoped to ${request.world_id}`,
        );
      }
      return report;
    },

    async getCard(options) {
      const request = buildGetRequest(options);
      const raw = await invoke<unknown>(GET_CARD_COMMAND, request);
      const view = parseCharacterCardView(raw);
      if (view.report.world_id !== request.world_id) {
        throw new CardsDecodeError(
          `card.report.world_id is ${view.report.world_id} but the request was scoped to ${request.world_id}`,
        );
      }
      if (view.report.card_id !== request.card_id) {
        throw new CardsDecodeError(
          `card.report.card_id is ${view.report.card_id} but the request asked for ${request.card_id}`,
        );
      }
      if (view.card.card_id !== view.report.card_id) {
        throw new CardsDecodeError(
          `card.card_id is ${view.card.card_id} but its own report is for ${view.report.card_id}`,
        );
      }
      return view;
    },
  };
}

/** 给桩客户端用的确定性数据；只在内存中，绝不在世界状态里。 */
export interface StubCardsData {
  readonly worldId?: string;
  readonly cards?: readonly CharacterCardSummary[];
  /** 经验证的视图，按卡片 id 作键，供详情读取。 */
  readonly views?: Readonly<Record<string, CharacterCardView>>;
  /** 用来代替作答列表（一个 `ProjectionFailure` 形状的拒绝）。 */
  readonly listError?: unknown;
  /** 用来代替作答详情读取。 */
  readonly getError?: unknown;
  /** 用来代替作答创建 command。 */
  readonly createError?: unknown;
  /** 用来代替作答导出 command。 */
  readonly exportError?: unknown;
  /** 用来代替作答导入 command。 */
  readonly importError?: unknown;
  /**
   * 成功创建时作答的报告。
   *
   * 编造报告用的桩会让面板测试对着宿主从不发送的形状通过，
   * 所以由调用方提供 —— 与两个读取遵循同样的纪律。
   */
  readonly createReport?: CharacterCardReport;
}

/**
 * 测试/开发专用客户端，基于内存行。
 *
 * 它应用与真实客户端相同的请求校验，所以组件测试无法靠丢
 * 掉一个生产路径会拒绝的世界 id 而通过。`listError` / `getError`
 * 存在，使错误和背压状态无需桌面运行时即可到达。
 */
export function createStubCardsClient(data: StubCardsData = {}): CardsClient {
  const scopedWorldId = data.worldId ?? null;
  const cards = data.cards ?? [];
  const views = data.views ?? {};

  return {
    async listCards(options) {
      const request = buildListRequest(options);
      if (data.listError !== undefined) {
        throw data.listError;
      }
      if (scopedWorldId !== null && request.world_id !== scopedWorldId) {
        throw new CardsDecodeError(
          `cards.world_id is ${scopedWorldId} but the request was scoped to ${request.world_id}`,
        );
      }
      return {
        world_id: request.world_id,
        total: cards.length,
        unreadable: cards.filter((card) => !card.readable).length,
        cards: [...cards],
        correlation_id: 'stub-cards',
      };
    },

    async getCard(options) {
      const request = buildGetRequest(options);
      if (data.getError !== undefined) {
        throw data.getError;
      }
      const view = views[request.card_id];
      if (view === undefined) {
        // 与宿主对缺失卡片会携带的同一封闭原因，使
        // 被测的错误映射就是真实的那份。
        throw {
          code: 'INVALID_ARGUMENT',
          message: `card ${request.card_id} is not stored in this world`,
          details: { reason: 'card-not-found' },
          correlation_id: 'stub-cards',
        };
      }
      return view;
    },

    async createCard(options) {
      const request = buildCreateRequest(options);
      if (data.createError !== undefined) {
        throw data.createError;
      }
      const report = data.createReport;
      if (report === undefined) {
        // 宁可桩响亮失败，也不编造报告：想要创建路径的测试必须说明
        // 宿主回答了什么，否则它就在测一个宿主从不发送的形状。
        throw new CardsRequestError(
          'createStubCardsClient: createCard needs createReport (or createError) in its data',
        );
      }
      if (report.world_id !== request.world_id) {
        throw new CardsDecodeError(
          `report.world_id is ${report.world_id} but the request was scoped to ${request.world_id}`,
        );
      }
      return report;
    },

    async exportCard(options) {
      buildExportRequest(options);
      if (data.exportError !== undefined) {
        throw data.exportError;
      }
      if (data.createReport === undefined) {
        throw new CardsRequestError(
          'createStubCardsClient: exportCard needs createReport (or exportError) in its data',
        );
      }
      return data.createReport;
    },

    async importCard(options) {
      buildCardImportRequest(options);
      if (data.importError !== undefined) {
        throw data.importError;
      }
      if (data.createReport === undefined) {
        throw new CardsRequestError(
          'createStubCardsClient: importCard needs createReport (or importError) in its data',
        );
      }
      return data.createReport;
    },
  };
}

/** 解码列表 payload，拒绝任何不是恰好该形状的东西。 */
export function parseCharacterCardList(value: unknown): CharacterCardList {
  const record = requireRecord(value, 'cards list');
  const cardsValue = record['cards'];
  if (!Array.isArray(cardsValue)) {
    throw new CardsDecodeError('cards.cards must be an array (contract §2)');
  }

  const cards = cardsValue.map((card, index) =>
    parseCharacterCardSummary(card, `cards[${index}]`),
  );
  const total = readU32(record, 'total', 'cards');
  if (total !== cards.length) {
    throw new CardsDecodeError(
      `cards.total is ${total} but ${cards.length} rows were returned: the list is not paged, so total must equal the row count (contract §2)`,
    );
  }

  const unreadable = readU32(record, 'unreadable', 'cards');
  const marked = cards.filter((card) => !card.readable).length;
  if (unreadable !== marked) {
    throw new CardsDecodeError(
      `cards.unreadable is ${unreadable} but ${marked} rows are marked unreadable: one of the two numbers is wrong (contract §2)`,
    );
  }

  return {
    world_id: readString(record, 'world_id', 'cards'),
    total,
    unreadable,
    cards,
    correlation_id: readString(record, 'correlation_id', 'cards'),
  };
}

function parseCharacterCardSummary(value: unknown, path: string): CharacterCardSummary {
  const record = requireRecord(value, `cards.${path}`);
  const cardId = readString(record, 'card_id', `cards.${path}`);
  const readable = readBoolean(record, 'readable', `cards.${path}`);
  const problem = readNullableString(record, 'problem', `cards.${path}`);

  if (readable && problem !== null) {
    throw new CardsDecodeError(
      `cards.${path} is readable but also carries problem ${JSON.stringify(problem)}: a readable card has nothing to report (contract §2)`,
    );
  }
  if (!readable && problem === null) {
    throw new CardsDecodeError(
      `cards.${path} is not readable but names no problem: an unreadable card must say why, or the panel would have to invent a reason (contract §2)`,
    );
  }

  const name = readNullableString(record, 'name', `cards.${path}`);
  const createdBy = readNullableString(record, 'created_by', `cards.${path}`);
  if (readable && (name === null || createdBy === null)) {
    throw new CardsDecodeError(
      `cards.${path} is readable but has no name or no created_by: a readable row always carries the card's own text (contract §2)`,
    );
  }
  if (!readable && (name !== null || createdBy !== null)) {
    throw new CardsDecodeError(
      `cards.${path} is not readable but carries text: there is no trustworthy text to show for it (contract §2)`,
    );
  }

  return {
    card_id: cardId,
    readable,
    name,
    epithet: readNullableString(record, 'epithet', `cards.${path}`),
    created_by: createdBy,
    being_bound: readBoolean(record, 'being_bound', `cards.${path}`),
    problem,
  };
}

/** 解码经验证的卡片 payload。 */
export function parseCharacterCardView(value: unknown): CharacterCardView {
  const record = requireRecord(value, 'card view');
  return {
    card: parseCharacterCard(record['card'], 'card'),
    report: parseCharacterCardReport(record['report'], 'card.report'),
  };
}

function parseCharacterCard(value: unknown, path: string): CharacterCard {
  const record = requireRecord(value, `cards.${path}`);
  const tagsValue = record['tags'];
  if (!Array.isArray(tagsValue)) {
    throw new CardsDecodeError(`cards.${path}.tags must be an array (contract §2)`);
  }
  const tags = tagsValue.map((tag, index) => {
    if (typeof tag !== 'string') {
      throw new CardsDecodeError(
        `cards.${path}.tags[${index}] must be a string, got ${describe(tag)}`,
      );
    }
    return tag;
  });

  const cardId = readString(record, 'card_id', `cards.${path}`);
  if (!CARD_ID_PATTERN.test(cardId)) {
    throw new CardsDecodeError(
      `cards.${path}.card_id must be 32 uppercase base32 characters, got ${describe(cardId)}`,
    );
  }

  return {
    schema_version: readU32(record, 'schema_version', `cards.${path}`),
    card_id: cardId,
    name: readString(record, 'name', `cards.${path}`),
    epithet: readNullableString(record, 'epithet', `cards.${path}`),
    description: readString(record, 'description', `cards.${path}`),
    tags,
    being_id: readNullableString(record, 'being_id', `cards.${path}`),
    created_by: readString(record, 'created_by', `cards.${path}`),
  };
}

function parseCharacterCardReport(value: unknown, path: string): CharacterCardReport {
  const record = requireRecord(value, `cards.${path}`);
  const contentHash = readString(record, 'content_hash', `cards.${path}`);
  if (!SHA256_PATTERN.test(contentHash)) {
    throw new CardsDecodeError(
      `cards.${path}.content_hash must be 64 lowercase hex digits (a sha256 digest), got ${describe(contentHash)}`,
    );
  }

  const warningsValue = record['warnings'];
  if (!Array.isArray(warningsValue)) {
    throw new CardsDecodeError(`cards.${path}.warnings must be an array (contract §2)`);
  }
  const warnings = warningsValue.map((warning, index) => {
    if (typeof warning !== 'string') {
      throw new CardsDecodeError(
        `cards.${path}.warnings[${index}] must be a string, got ${describe(warning)}`,
      );
    }
    return warning;
  });

  return {
    manifest_schema_version: readU32(record, 'manifest_schema_version', `cards.${path}`),
    card_schema_version: readU32(record, 'card_schema_version', `cards.${path}`),
    export_kind: readString(record, 'export_kind', `cards.${path}`),
    world_id: readString(record, 'world_id', `cards.${path}`),
    card_id: readString(record, 'card_id', `cards.${path}`),
    directory: readString(record, 'directory', `cards.${path}`),
    content_hash: contentHash,
    created: readBoolean(record, 'created', `cards.${path}`),
    being_bound: readBoolean(record, 'being_bound', `cards.${path}`),
    warnings,
    correlation_id: readString(record, 'correlation_id', `cards.${path}`),
  };
}

function requireRecord(value: unknown, what: string): Record<string, unknown> {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    throw new CardsDecodeError(`${what} must be a JSON object, got ${describe(value)}`);
  }
  return value as Record<string, unknown>;
}

function readString(record: Record<string, unknown>, key: string, path: string): string {
  const value = record[key];
  if (typeof value !== 'string') {
    throw new CardsDecodeError(`${path}.${key} must be a string, got ${describe(value)}`);
  }
  return value;
}

function readNullableString(
  record: Record<string, unknown>,
  key: string,
  path: string,
): string | null {
  const value = record[key];
  if (value === null) {
    return null;
  }
  if (typeof value !== 'string') {
    throw new CardsDecodeError(
      `${path}.${key} must be a string or null, got ${describe(value)}`,
    );
  }
  return value;
}

function readBoolean(record: Record<string, unknown>, key: string, path: string): boolean {
  const value = record[key];
  if (typeof value !== 'boolean') {
    throw new CardsDecodeError(`${path}.${key} must be a boolean, got ${describe(value)}`);
  }
  return value;
}

/**
 * 从 JSON 数字读取一个无符号 32 位计数。
 *
 * `app-api` 在卡片 DTO 中把 `u32`/`u64` 序列化为数字，所以解码器只接受
 * 非负安全整数：超过 2^53-1 的计数无法精确比较，而猜
 * 比直说更糟。
 */
function readU32(record: Record<string, unknown>, key: string, path: string): number {
  const value = record[key];
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) {
    throw new CardsDecodeError(
      `${path}.${key} must be a non-negative safe integer (a JSON number, contract §2), got ${describe(value)}`,
    );
  }
  return value;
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
    return 'an array';
  }
  return typeof value;
}
