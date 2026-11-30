// HANDOVER.md：把 R50 写进交接文档（代码事实 / 门禁 / D 级 / 队列 / CAP）。
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const path = join(process.cwd(), "HANDOVER.md");
let text = readFileSync(path, "utf8");

function swap(before, after) {
  const count = text.split(before).length - 1;
  if (count !== 1) throw new Error(`锚点出现 ${count} 次：${before.slice(0, 60)}`);
  text = text.replace(before, after);
}

// §2 最近一次全量门禁
swap(
  "**最近一次全量门禁是 R31（2026-11-29）：`cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` exit 0，201 段 / 3,953 passed / 9 ignored / 0 filtered；",
  "**最近一次全量门禁是 R50（2026-11-30）：`cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` exit 0，207 段 / 4,067 passed / 9 ignored / 1 filtered；R31 当时是 201 段 / 3,953 passed；",
);

// §4 代码事实表
swap("| 出货系统 | 49 |", "| 出货系统 | 50 |");
swap("| 快照版本 | `SchemaVersion` 30 |", "| 快照版本 | `SchemaVersion` 36 |");
swap("| 批次目录 | 166 |", "| 批次目录 | 167 |");

// R 批次表追加 R50 一行
const lastRow = "| R17 | 寿数硬上限：98 岁不再是随机寿数，死亡只由年龄别表驱动 | `jobs/r17-lifespan-caps`：";
if (text.includes(lastRow)) throw new Error("意外的锚点（R17 行应以 r17-lifespan-cap 结尾）");
const r50Row =
  "| R50 | 内容包格式 2 与规则集编译：`format_version`/`capabilities`、1→2 迁移、15 个受控字段与冲突检测、`worldctl content` | " +
  "`jobs/r50-mod-sandbox`：**passed（R50 范围，D2）**；`S6-E16`/`S7-E16` 升 D2，世界层 A 类 8 格全部完成；" +
  "不改世界，28 人一年 `d21fb3d1…` 与六臂六条 hash 与 R49 逐位相同 |";
const tableEnd =
  "| R17 | 寿数硬上限：98 岁不再是随机寿数，死亡只由年龄别表驱动 | `jobs/r17-lifespan-cap`：**passed（R17 范围）**；";
const endIdx = text.indexOf(tableEnd);
if (endIdx < 0) throw new Error("找不到 R17 行");
const lineEnd = text.indexOf("\n", endIdx);
text = text.slice(0, lineEnd + 1) + r50Row + "\n" + text.slice(lineEnd + 1);

// §4 D 级
swap(
  "分布是 **D1 69 / D2 30 / D3 1 / N/A 44**（R49 收口后：R46/R47/R48/R49 把 `S7-E3`/`S7-E7`/`S6-E4`/`S7-E4`/`S6-E5`/`S7-E5` 升 D2，见 `docs/15-144-grid-audit.csv`）。",
  "分布是 **D1 67 / D2 32 / D3 1 / N/A 44**（R50 收口后：R46–R50 把 `S7-E3`/`S7-E7`/`S6-E4`/`S7-E4`/`S6-E5`/`S7-E5`/`S6-E16`/`S7-E16` 升 D2——世界层 A 类 8 格全部完成，见 `docs/15-144-grid-audit.csv`）。",
);

// §5 主线队列
swap("`docs/16-remaining-work-queue.md`：R30–R49 已收口", "`docs/16-remaining-work-queue.md`：R30–R50 已收口");
swap(
  "R49 = `S6-E5`/`S7-E5` 种群结构与演替升 D2、schema 36，见 `jobs/r49-population-structure/`），A 类 8 格剩 2 格（`S6-E16`、`S7-E16`，R50）按 `docs/16` §2.1 继续。",
  "R49 = `S6-E5`/`S7-E5` 种群结构与演替升 D2、schema 36，见 `jobs/r49-population-structure/`；R50 = `S6-E16`/`S7-E16` 内容包格式 2 与规则集编译升 D2、**不改 schema/状态**，见 `jobs/r50-mod-sandbox/`），A 类 8 格已全部到 D2。",
);

// §5 能力账
swap("（R49 后 **102 条 CAP**；", "（R50 后 **103 条 CAP**；");
swap("R49 新增 `CAP-126`）。", "R49 新增 `CAP-126`，R50 新增 `CAP-127`）。");

writeFileSync(path, text, "utf8");
console.log("HANDOVER.md updated");
