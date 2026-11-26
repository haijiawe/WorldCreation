/**
 * The five frozen AI modes of contract §4.6, plus their display labels.
 *
 * Split out from `ai/status.ts` so the decoder and the panels can depend on the
 * closed set without importing the decoder, and so the "which modes mean the
 * model is unavailable" decision lives next to the mode list it talks about
 * instead of being re-derived per component.
 *
 * `AiStatusDto.mode` is a `String` on the wire (not a Rust enum), so this union
 * is the only thing standing between a typo'd mode and a wrongly rendered
 * health badge. `parseAiStatus` rejects anything outside this list.
 */
export const AI_MODES = ['disabled', 'no_model', 'ready', 'degraded', 'failing'] as const;

export type AiMode = (typeof AI_MODES)[number];

/** Badge copy per mode; exhaustive, so a new mode fails typecheck until labelled. */
export const AI_MODE_LABELS: Record<AiMode, string> = {
  disabled: 'AI 已关闭',
  no_model: '未配置模型',
  ready: '就绪',
  degraded: '降级运行',
  failing: '反复失败',
};