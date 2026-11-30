/**
 * 契约 §4.6 中冻结的五个 AI 模式，以及它们的展示标签。
 *
 * 从 `ai/status.ts` 拆出来，好让解码器和各面板都能依赖这个
 * 封闭集合而无需导入解码器，也让「哪些模式意味着
 * 模型不可用」这个判断和它所谈论的模式列表放在一起，
 * 而不是每个组件各推一遍。
 *
 * `AiStatusDto.mode` 在线上是 `String`（不是 Rust 枚举），所以这个联合类型
 * 是拼错的模式与渲染错误的
 * 健康徽章之间唯一的屏障。`parseAiStatus` 会拒绝此列表之外的一切。
 */
export const AI_MODES = ['disabled', 'no_model', 'ready', 'degraded', 'failing'] as const;

export type AiMode = (typeof AI_MODES)[number];

/** 每种模式的徽章文案；穷举式映射，新模式未标注文案就过不了类型检查。 */
export const AI_MODE_LABELS: Record<AiMode, string> = {
  disabled: 'AI 已关闭',
  no_model: '未配置模型',
  ready: '就绪',
  degraded: '降级运行',
  failing: '反复失败',
};