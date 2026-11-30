// 更新 docs/16：A 类 8 格全部完成，R50 收口。
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const path = join(process.cwd(), "docs", "16-remaining-work-queue.md");
let text = readFileSync(path, "utf8");

/** 严格替换：找不到就抛，避免静默漏改。 */
function swap(before, after) {
  if (!text.includes(before)) throw new Error(`锚点没找到：${before.slice(0, 60)}`);
  text = text.replace(before, after);
}

// §1 的表
swap(
  "| D1 | 69 | 只有设计，没有代码/参数/失败路径/测试 |",
  "| D1 | 67 | 只有设计，没有代码/参数/失败路径/测试 |",
);
swap(
  "| D2 | 30 | 有代码与测试，但没有真实数据校准/回放证据 |",
  "| D2 | 32 | 有代码与测试，但没有真实数据校准/回放证据 |",
);
swap(
  "（这张表更新到 R49：2026-11-29 R29 收口时是 D1 75 / D2 24，R41 把 `S6-E3` 升 D3，R46/R47/R48/R49\n" +
    "把 `S7-E3`/`S7-E7`/`S6-E4`/`S7-E4`/`S6-E5`/`S7-E5` 升 D2。格子的状态仍以 `docs/15` 为准。）",
  "（这张表更新到 R50：2026-11-29 R29 收口时是 D1 75 / D2 24，R41 把 `S6-E3` 升 D3，R46/R47/R48/R49/R50\n" +
    "把 `S7-E3`/`S7-E7`/`S6-E4`/`S7-E4`/`S6-E5`/`S7-E5`/`S6-E16`/`S7-E16` 升 D2——**A 类 8 格全部完成**。\n" +
    "格子的状态仍以 `docs/15` 为准。）",
);

// §2.1 的分类表
swap(
  "（这是 2026-11-30 判定当天的快照；R46/R47/R48/R49 已把 A 类 8 格里的 6 格补到 D2，见 §2.2 与 §4）。",
  "（这是 2026-11-30 判定当天的快照；R46–R50 已把 A 类 8 格全部补到 D2，见 §2.2 与 §4）。",
);
swap(
  "| A 可补 D2（8 格，R46/R47/R48/R49 已完成 6 格） | ~~`S7-E3`~~（R46 passed）、~~`S7-E7`~~（R47 passed）、~~`S6-E4`~~、~~`S7-E4`~~（R48 passed）、~~`S6-E5`~~、~~`S7-E5`~~（R49 passed）、`S6-E16`、`S7-E16` | 逐格实现到 D2 | 有物理量/实体/规则可写，有失败路径与真实消费者 |",
  "| A 已完成 D2（8 格，R46–R50 全部 passed） | ~~`S7-E3`~~（R46）、~~`S7-E7`~~（R47）、~~`S6-E4`~~、~~`S7-E4`~~（R48）、~~`S6-E5`~~、~~`S7-E5`~~（R49）、~~`S6-E16`~~、~~`S7-E16`~~（R50） | 8 格全部到 D2 | 每格都有代码、参数、失败路径、单测与真实入口 |",
);
swap(
  "| 5 | R50 | `S6-E16`、`S7-E16` | 模组沙箱/规则集编译 v1：内容包校验 + 版本迁移 | R31 |",
  "| 5 | R50（passed） | `S6-E16`、`S7-E16` | 已实现：`app-api::content` 新增 `rules.rs`（`RuleOrigin`/`RuleLayer`/`FieldOrigin`/`CompiledRules`/15 个 `COVERED_FIELDS`/严格冲突检测/`digest`，搬运仍只调 `materialise::world_rules_from_sections`）与 `migrate.rs`（`PACK_FORMAT_VERSION=2`、`format_version` 缺省读作 1、`MIGRATIONS` 1→2、`Capability{Content,Rules}`、`check_rules_capability`）；`Manifest` 加两个 `#[serde(default)]` 字段、内置包显式写到 2、`import_pack` 先迁移再校验能力、`worldctl content --action inspect / migrate / rules`；**没有 WASM、没有 mod 代码执行、没有热加载** | R31 |",
);

// §4 追加 R50 一条，并改 HEAD / 测试数 / 六臂
swap(
  "- HEAD：R49 见 `git log -1`，R48 `6c12adf`、R47 `3a8886b`、R46 `039d290`、R45 `31db719`、R44 `df84663`、R43 `4a9cac1`、R42 `5beaa77`、R41 `f4899f0`、R40 `27bad2b`（2026-11-30）。",
  "- R50 内容包格式与规则集编译（2026-11-30）：`crates/app-api/src/content/rules.rs` 给出 `CompiledRules`（每个字段的来源 + `digest`），严格模式对「两层写了不同值」报 `Conflicting`；`migrate.rs` 给出 `PACK_FORMAT_VERSION=2`、`format_version` 缺省读作 1、`MIGRATIONS` 一条 1→2（幂等、只做加法、不碰被 `content_hash` 覆盖的文件）、`Capability{Content,Rules}` 与 `check_rules_capability`；`Manifest` 加两个 `#[serde(default)]` 字段，内置包显式写到 2（`content_hash` 不变），`import_pack` 先迁移再校验能力；`worldctl content --action inspect / migrate / rules`。真实入口 11 份证据在 `jobs/r50-mod-sandbox/`：内置包 format 2、v1 包 format 1 且 `content_hash`/`rules_digest` 与内置包逐位相同、迁移 from 1→2 且再迁幂等、冲突包 exit 1、只给 `content` 能力的包 `capability_ok=false`；28 人一年 `d21fb3d1…` 与 R49 逐位相同。`S6-E16`/`S7-E16` 升 D2，144 格变为 **D1 67 / D2 32 / D3 1 / N/A 44**。\n- HEAD：R50 见 `git log -1`，R49 `0f3c80d`、R48 `6c12adf`、R47 `3a8886b`、R46 `039d290`、R45 `31db719`、R44 `df84663`、R43 `4a9cac1`、R42 `5beaa77`、R41 `f4899f0`、R40 `27bad2b`（2026-11-30）。",
);
swap(
  "- Rust：**207 段 / 4,047 passed / 9 ignored / 1 filtered**（R49 全量实测，`--no-fail-fast --jobs 2`；比 R48 的 4,037 多 10 个 ecology 单测）。",
  "- Rust：**207 段 / 4,067 passed / 9 ignored / 1 filtered**（R50 全量实测，`--no-fail-fast --jobs 2`；比 R49 的 4,047 多 20 个：9 条 `rules`、9 条 `migrate`、2 条 `import_pack` 集成）。",
);
swap(
  "- `just test-population`：**238.5 秒，exit 0**（R49 实测，`jobs/r49-population-structure/test-population-after.txt`）。六臂 alive/births/deaths/逐地点/粮食/运输逐位未变，只有六条 `state_hash` 因 schema 36 换新（1,000 tick 只有 41 个世界日，老化还看不出行为差异；band 宽度未改，见 `jobs/r49-population-structure/verification.md` §6）。",
  "- `just test-population`：**205.6 秒，exit 0**（R50 实测，`jobs/r50-mod-sandbox/test-population.txt`）。六臂 alive/births/deaths/逐地点/粮食/运输与**六条 `state_hash` 全部与 R49 逐位相同**（`28d909ae` / `13ab5416` / `5a27f120` / `3e34e822` / `ac9abdc1` / `27cd35d3`），band 宽度一条未改——R50 只改内容层，不进世界。",
);
swap(
  "- `CAP-050` / `CAP-053` / `S6-E7` / `S7-E7`：D2；`S6-E13` / `S7-E13`：D2；`S6-E15`：D1；`S6-E4` / `S7-E4`（`CAP-125`）：D2；`S6-E5` / `S7-E5`（`CAP-126`）：D2；CAP 总数 102；D3=1（`S6-E3`，R41）。",
  "- `CAP-050` / `CAP-053` / `S6-E7` / `S7-E7`：D2；`S6-E13` / `S7-E13`：D2；`S6-E15`：D1；`S6-E4` / `S7-E4`（`CAP-125`）：D2；`S6-E5` / `S7-E5`（`CAP-126`）：D2；`S6-E16` / `S7-E16`（`CAP-127`）：D2；CAP 总数 103；D3=1（`S6-E3`，R41）。",
);

writeFileSync(path, text, "utf8");
console.log("docs/16 updated");
