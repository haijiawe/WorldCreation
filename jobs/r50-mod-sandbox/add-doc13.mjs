// 在 docs/13 的 `## 8` 之前插入 R50 节。
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const path = join(process.cwd(), "docs", "13-world-engine-core-rewrite.md");
const text = readFileSync(path, "utf8");
const anchor = "## 8. 执行文档要改什么（结论）";
if (!text.includes(anchor)) throw new Error("找不到 §8 锚点");

const section = `### R50 内容包格式、能力与规则集编译：S6-E16、S7-E16 升 D2（r50-mod-sandbox，2026-11-30）

- **状态**：\`passed\`（代码 + 单测 + 真实入口 + 两档行为不变 + 六臂 + 全量门禁，见
  \`jobs/r50-mod-sandbox/verification.md\`）。两格 D1 → D2；144 格变为
  **D1 67 / D2 32 / D3 1 / N/A 44**。
- **范围**：这两格缺的同一句话是「无模组沙箱、规则集编译、版本迁移」。本批各补一层，
  并且只补到能证明的程度：**没有 WASM、没有 mod 代码执行、没有热加载**。能力只声明
  「这个包被允许声明哪类数据」，不授予代码执行、文件、网络，也不改世界。
- **规则集编译**（\`crates/app-api/src/content/rules.rs\`，新建）：\`RuleOrigin{Builtin,PackRules,
  Ruleset(id)}\` + \`RuleLayer\` + \`FieldOrigin\` + \`CompiledRules{rules,origins,digest}\`。搬运
  **只有一份实现**——\`compile_rules\` 直接调 \`materialise::world_rules_from_sections\`（本批从私有
  改成 \`pub(crate)\`），所以「编译结果 == 原搬运结果」是结构保证，另有
  \`compiled_rules_matches_the_plain_overlay\` 钉住。覆盖集是 15 个主旋钮（\`COVERED_FIELDS\`，
  从 \`ticks_per_day\` 到 \`migration_pressure_bp\`）；\`digest\` 是「每层 \`origin.name()\` + 整段
  \`RulesSection\` 的 \`Debug\` 文本」的 blake3 前 32 hex——不序列化 \`WorldRules\`，因为它没有 serde，
  补 serde 会多一条「快照格式」的边。
- **严格编译**：两层对同一字段写了**不同的值**才报冲突，相同值不算（包把默认值抄一遍无害）；
  冲突带 \`field\`/\`first\`/\`first_value\`/\`second\`/\`second_value\`，映射 exit \`1\`。
- **格式版本与能力**（\`crates/app-api/src/content/migrate.rs\`，新建）：\`PACK_FORMAT_VERSION=2\`；
  \`manifest.json\` 的 \`format_version\` 缺省读作 1、\`capabilities\` 缺省读作全授予——R50 之前的包
  不改也能读，只是 \`needs_migration=true\`。\`MIGRATIONS\` 只有一条 1→2，只做加法：插
  \`format_version: 2\` 与缺省 \`capabilities\`，**不碰被 \`content_hash\` 覆盖的文件**；已是最新时
  \`steps\` 空、字节不变（幂等）。版本比本 build 新 → \`NoMigrationPath\`，不猜、不降级。
- **能力是声明不是授权**：\`Capability::{Content,Rules}\`；\`import_pack\` 对「声明了规则却没
  \`rules\` 能力」的包整包拒绝（判据：material 的 \`rules\` 段非空，或 \`rulesets\` 非空）。
- **为什么把格式声明放进 manifest**：\`content_hash\` 只覆盖 \`manifest.files\` 登记的文件，不含
  manifest 自己。于是加两个键不改 \`content_hash\`、不改 \`dataset_version\`、不改任何
  \`state_hash\`；内置包显式写到 2（\`assets/content/manifest.json\` +5 行），否则它永远显示
  「需要迁移」。
- **真实入口**：\`worldctl content --action inspect / migrate / rules --pack-dir <dir> [--out <dir>]\`
  （\`Args::from_tokens\` 不支持裸布尔开关，所以三个动作做成 \`--action\` 的三个值，\`rules\` 恒严格）。
  内置包：format 2、capabilities \`content,rules\`、18 条、15 个登记文件、
  \`layers=[pack,standard,harsh]\`、\`overridden_fields=[hunger_per_tick_bp←harsh]\`、
  \`rules_digest=fe9869fb…\`。删掉两个键的 v1 包读作 format 1 且 \`needs_migration=true\`，而
  \`content_hash\` 与 \`rules_digest\` 与内置包**逐位相同**；迁移 from 1→2、steps 一条、
  \`content_hash\` 不变；再迁一次 \`steps=[]\`；迁移结果与内置包的 \`content_hash\`、
  \`dataset_version\`、15 个文件摘要逐位相同（manifest 字节因 \`files\` 元素 key 排序而不同）；
  冲突包（material 写 4321、harsh 写 100）exit 1；只给 \`content\` 能力的包 \`capability_ok=false\`；
  未知能力 → \`format_error=manifest-not-json\`。
- **行为不变**：28 人 seed 1 初始 \`51f7f29c…\` / 一年 \`d21fb3d1…\` / events 4,106 /
  treasury 1758 / 归档 6,212 条 572,669 字节 / replay \`first_divergence=null\`，与 R49
  **逐位相同**。六臂 \`just test-population\` **205.6 秒 exit 0**，六条 \`state_hash\`
  （\`28d909ae\` / \`13ab5416\` / \`5a27f120\` / \`3e34e822\` / \`ac9abdc1\` / \`27cd35d3\`）与
  alive/births/deaths、逐地点死亡、transport 四项与 R49 逐位相同，band 宽度一条未改。
- **偏差**：①迁移会按 key 排序重写 manifest，字节变、内容身份不变（\`07-manifest-equivalence.json\`
  证明）；②\`rules_digest\` 用 \`Debug\` 文本，改字段顺序会换 digest，不是跨版本承诺；
  ③\`COVERED_FIELDS\` 只覆盖 15 个主旋钮，\`RulesSection\` 的其余字段不进来源与冲突检查。
- **基线**：schema 36 / 207 段 / **PASSED_COUNT passed** / 9 ignored（\`app-api\` +18）；
  \`SchemaVersion\`、\`WorldRules\`、\`state_hash\` 均未改。

`;

writeFileSync(path, text.replace(anchor, section + anchor), "utf8");
console.log("inserted R50 section");
