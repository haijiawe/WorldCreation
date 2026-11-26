/**
 * 世界页用到的显示格式化与整数比较。
 *
 * 这一层只把契约里的值变成「可读文本」或「可比较结果」，不读数据、不写数据、
 * 不做裁决。三条来自契约的硬约束写在函数旁边：
 * - u64（tick / revision / sequence）在 wire 上都是十进制字符串（docs/07 §97），
 *   超过 2^53 会丢精度，所以比较一律走 BigInt，绝不 Number()；
 * - 饥饿与能量是基点整数（0..=10_000），只在这里除以 100 变成百分比，
 *   世界值本身不经过浮点；
 * - 日历四段是整数，补零只影响显示。
 */

/** 基点上界（100.00%）；`hunger_bp` / `energy_bp` 的契约取值域是 0..=10_000。 */
export const BASIS_POINTS_MAX = 10_000;

/** 世界概览里的日历四段（`CalendarFields` 的本页子集）。 */
export type CalendarParts = {
  readonly year: number;
  readonly day_of_year: number;
  readonly hour: number;
  readonly minute: number;
};

/**
 * 把基点数钳到 0..=10_000。
 *
 * 越界的值说明上游数据有问题，但一个坏行不该把细条画成负宽或溢出容器：
 * 钳制只影响显示宽度，页面照样把原始数值（通过 `data-value-bp`）暴露出来。
 */
export function clampBasisPoints(value: number): number {
  if (!Number.isFinite(value)) {
    return 0;
  }
  if (value <= 0) {
    return 0;
  }
  if (value >= BASIS_POINTS_MAX) {
    return BASIS_POINTS_MAX;
  }
  return Math.trunc(value);
}

/** 细条宽度：`1200` 基点 -> `12%`。与 `formatBasisPoints` 必须同源，测试会核对两者一致。 */
export function basisPointsWidth(value: number): string {
  return `${clampBasisPoints(value) / 100}%`;
}

/** 数值文本：`1200` 基点 -> `12.0%`。 */
export function formatBasisPoints(value: number): string {
  return `${(clampBasisPoints(value) / 100).toFixed(1)}%`;
}

/** 比较两个 u64 十进制字符串，不经过 `number`（超过 2^53 会丢精度）。 */
export function compareU64(left: string, right: string): number {
  const a = BigInt(left);
  const b = BigInt(right);
  if (a < b) {
    return -1;
  }
  return a > b ? 1 : 0;
}

/**
 * u64 是否为 0。
 *
 * 解析失败时返回 `false` 而不是抛错：这里只用来判断「世界是否推进过」，
 * 一个畸形字符串不该把整页打挂——它会以「不是 0」处理，概览照样显示原始值。
 */
export function isZeroU64(value: string): boolean {
  try {
    return BigInt(value) === 0n;
  } catch {
    return false;
  }
}

/** 日历文本：`第 3 年 · 第 41 天 07:05`。 */
export function formatCalendar(calendar: CalendarParts): string {
  const hour = String(calendar.hour).padStart(2, '0');
  const minute = String(calendar.minute).padStart(2, '0');
  return `第 ${calendar.year} 年 · 第 ${calendar.day_of_year} 天 ${hour}:${minute}`;
}
