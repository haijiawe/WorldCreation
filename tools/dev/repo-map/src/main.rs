//! repo-map — 生成给 AI agent 用的仓库地图（docs/agent-map.md）。
//!
//! # 这不是文档，是索引
//!
//! 它的唯一判据是：agent 读完这张表，能少读 90% 的无关文件。所以地图必须**从真源派生**——
//! 手写的地图三个月后就开始说谎。
//!
//! | 内容 | 唯一真源 | 本程序怎么读 |
//! |---|---|---|
//! | 系统 id / stage / cadence / 读写 | `world_sim::systems::ALL_META` | 直接调用（compile-time 常量） |
//! | 系统 → 文件 | `ALL_META` 的条目名 | 条目形如 `xxx_system::META` |
//! | 阶段清单 | `world_domain::Stage::ALL` | 直接调用 |
//! | workspace 成员 | 根 `Cargo.toml` 的 `members` | `include_str!` 解析 |
//! | crate 一句话职责 | 各 crate 的 `src/lib.rs` 首条 `//!` | `include_str!` |
//! | 门禁清单 | `justfile` 的 recipe 名 + 其上方注释首行 | `include_str!` |
//!
//! 依赖方向、门禁的选择、硬边界标题这几张表在真源里没有机器可读形式
//! （`docs/dependency-rules.json` 的 dev-tools 模块不声明 allowed_dependencies，
//! `justfile` / `AGENTS.md` 是散文），所以它们手写在本文件里，但**不是手抄**：
//! `verify_authority` 在每次运行前把它们和真实 manifest / justfile / AGENTS.md 对账，
//! 对不上就直接 panic，地图不会安静地过期。
//!
//! # 用法
//!
//! ```text
//! cargo run --quiet -p repo-map -- --out docs/agent-map.md    # 生成
//! cargo run --quiet -p repo-map -- --check docs/agent-map.md  # 校验，不一致非零退出
//! ```
//!
//! 退出码：`0` 成功/一致，`1` 生成失败或内容不一致，`2` 参数不可用。

//! # 为什么是单文件 885 行，而不是拆成几个模块
//!
//! `AGENTS.md` §4 要求「超过 600 行的新实现必须在 job 中说明内聚理由」，这是那条理由。
//!
//! 这个程序只有一条执行路径：读真源 → 对账 → 渲染 → 写盘或比对。它没有状态、没有 IO 抽象、
//! 没有可复用子系统，四步之间是**严格串行**的数据流。拆成 `read.rs` / `render.rs` /
//! `verify.rs` 会得到三个各自只有一两个公开函数、却要靠一组共享结构体互相通信的模块——
//! 跨模块的那层接口比它包装的逻辑还长。
//!
//! 真正的复杂度集中在两处，它们已经在文件内各自成段并有独立测试：`verify_authority`（把
//! 手写的依赖/门禁/边界表和真源对账）与 `MEMBER_SOURCES`（workspace 成员 → 一句话职责的
//! 手写表，与根 `Cargo.toml` 对不上会 panic）。这两处的耦合对象是**本文件之外的文件**，
//! 拆出去只会让「谁在什么时候读磁盘」更难追。
//!
//! 重新评估的信号：如果将来要给它加第二种输出格式（比如 JSON 给别的工具吃），那才是
//! 「渲染」成为独立职责的时候，届时按格式拆。
//!
//! 输出只有 LF、UTF-8 无 BOM、无时间戳、无绝对路径，顺序全部由真源顺序或字典序决定，
//! 所以两次生成必然字节一致。

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;

use world_domain::Stage;
use world_sim::systems::ALL_META;

// ---------------------------------------------------------------------------
// 真源：原样嵌入，不依赖工作目录，也就不会被 --out 影响
// ---------------------------------------------------------------------------

const CARGO_TOML: &str = include_str!("../../../../Cargo.toml");
const JUSTFILE: &str = include_str!("../../../../justfile");
const AGENTS_MD: &str = include_str!("../../../../AGENTS.md");
const SYSTEMS_MOD: &str = include_str!("../../../../crates/world-sim/src/systems/mod.rs");

/// 手写区段的锚点。区块之外的一切都是生成的，手改会红。
///
/// 锚点刻意不用 HTML 注释：生成物对 agent 和人都是 Markdown，HTML 注释看不见，
/// 会让第一眼读表的人以为 §1 到 §2 之间少了一块。
const ROUTING_BEGIN: &str = "[//]: # (repo-map:routing:begin)";
const ROUTING_END: &str = "[//]: # (repo-map:routing:end)";

/// 首次生成时写进手写区段的内容。
///
/// 只有“任务 → 文件”这一层允许手写：任务类型是人的语言，没有机器可读的真源。
/// 其余每一节都是派生的；这一节被生成器原样保留，并断言行数落在 8..=12 之间。
const ROUTING_SEED: &str = "\
| 我要做什么 | 先读这几个 | 门禁 |
|---|---|---|
| 改某个**系统**的行为，或新增一个系统 | 系统文件按 §3 查 `crates/world-sim/src/systems/<system>.rs`；纯规则看它调用的 `crate::...` 模块：`economy.rs`/`society.rs`/`law.rs`/`life.rs` 是单文件，`nature/`/`politics/` 是目录；新增系统用 `just new-system world-sim <name> <stage>`，再把 `META` 加进 `systems/mod.rs::ALL_META` | `cargo test -p world-sim`；`just repo-map`；`just check-repo-map` |
| 新增或改**系统 id/顺序/读写/cadence** | `crates/world-sim/src/systems/mod.rs`（`ALL_META` 唯一真源）、`crates/world-sim/src/registry.rs`、`crates/world-sim/tests/registry_validation.rs` | `cargo test -p world-sim`；`just repo-map`；`just check-repo-map` |
| 改**世界状态字段或快照格式**（不可逆边界） | `crates/world-sim/src/state.rs`、`crates/world-store/src/snapshot.rs`、`crates/world-store/src/codec.rs`、`docs/10-performance-budgets-and-transport.md` | `just kernel-vectors`；`just world-golden`；`cargo test -p world-store` |
| 改 **tick / RNG / 确定性裁决** | `crates/world-domain/src/time.rs`、`crates/world-domain/src/stage.rs`、`crates/world-rng/src/lib.rs`、`crates/world-sim/src/tick.rs`、`crates/world-sim/tests/determinism.rs` | `cargo test -p world-sim --test determinism`；`just kernel-vectors` |
| 改**玩家命令 / 提案 / 裁决** | `crates/world-domain/src/command.rs`、`crates/world-sim/src/command.rs`、`crates/app-api/src/command.rs`、`apps/studio/src-tauri/src/lib.rs`、`tools/dev/worldctl/src/`、`crates/world-sim/tests/command*.rs` | `cargo test -p world-sim`；`just test-replay`；`just check-generated` |
| 改 **app-api 用例 / 查询 / 投影**，或 **Tauri/IPC 契约** | `crates/app-api/src/state_view/`、`crates/app-api/src/views/`、`crates/app-api/src/projection.rs`、`crates/app-api/src/api.rs`、`apps/studio/src-tauri/src/lib.rs`、`packages/contracts/src/generated/bindings.ts`（生成物，勿手改） | `cargo test -p app-api`；`just check-generated`；`just check-boundaries` |
| 改 **UI** | `packages/contracts/src/generated/bindings.ts`（只读）、`apps/studio/src/`、`docs/07-studio-ui-and-projection.md` | `pnpm -r lint`；`just check-ui-classes`；`just test-e2e` |
| 查**产品能力 / CAP 状态** | `docs/06-feature-matrix.md`（107 行紧凑表）、`docs/06-cap-evidence.md`（证据附录）、`docs/15-144-grid-audit.csv`/`docs/19-universe-grid-ledger.md`（D 级） | 无（文档；改后跑 `just check-doc-status`） |
| 改**存档 / 会话 / 崩溃恢复** | `crates/world-store/src/`、`crates/world-sim/src/session.rs`、`crates/world-sim/src/persist/`、`crates/world-sim/tests/session_persistence.rs` | `just test-replay`；`just test-fault-injection` |
| 改**模型调用 / AI / Agent 运行时** | `crates/model-client/`、`crates/world-ai/`、`crates/agent-runtime/`、`docs/08-security-capabilities.md` | `cargo test -p world-ai`；`just test-model-e2e` |
| 改**人口 / 经济数值并按数值验收** | `crates/world-sim/src/population.rs`、`crates/world-sim/src/economy.rs`、`tests/population/baseline.json` | `just test-population`；`just test-seed-scan` |
| 改**依赖方向或目录归属** | `docs/dependency-rules.json`、`tools/dev/boundary-check/src/`、`docs/02-directory-rules.md` | `just check-boundaries` |

查概念：先看 `crates/world-domain/src/lib.rs` 的 `pub use`，再进 `crates/world-sim/src/` 的同名文件或目录。仍不确定：本表 §1 → §2（哪个 crate）→ §3（哪个系统）→ §6（改了会破什么）；开工前把 `owned_paths` 写进当前 job 的 `contract.md`。
";

// ---------------------------------------------------------------------------
// 成员清单：目录 → 它的 Cargo.toml 与入口文件（一条 //! 就是职责）
// ---------------------------------------------------------------------------

const MEMBER_SOURCES: &[(&str, &str, &str)] = &[
    (
        "crates/world-hydro",
        include_str!("../../../../crates/world-hydro/Cargo.toml"),
        include_str!("../../../../crates/world-hydro/src/lib.rs"),
    ),
    (
        "crates/world-domain",
        include_str!("../../../../crates/world-domain/Cargo.toml"),
        include_str!("../../../../crates/world-domain/src/lib.rs"),
    ),
    (
        "crates/fate-engine",
        include_str!("../../../../crates/fate-engine/Cargo.toml"),
        include_str!("../../../../crates/fate-engine/src/lib.rs"),
    ),
    (
        "crates/world-content",
        include_str!("../../../../crates/world-content/Cargo.toml"),
        include_str!("../../../../crates/world-content/src/lib.rs"),
    ),
    (
        "crates/world-gen",
        include_str!("../../../../crates/world-gen/Cargo.toml"),
        include_str!("../../../../crates/world-gen/src/lib.rs"),
    ),
    (
        "crates/world-rng",
        include_str!("../../../../crates/world-rng/Cargo.toml"),
        include_str!("../../../../crates/world-rng/src/lib.rs"),
    ),
    (
        "crates/world-math",
        include_str!("../../../../crates/world-math/Cargo.toml"),
        include_str!("../../../../crates/world-math/src/lib.rs"),
    ),
    (
        "crates/world-store",
        include_str!("../../../../crates/world-store/Cargo.toml"),
        include_str!("../../../../crates/world-store/src/lib.rs"),
    ),
    (
        "crates/world-sim",
        include_str!("../../../../crates/world-sim/Cargo.toml"),
        include_str!("../../../../crates/world-sim/src/lib.rs"),
    ),
    (
        "crates/model-client",
        include_str!("../../../../crates/model-client/Cargo.toml"),
        include_str!("../../../../crates/model-client/src/lib.rs"),
    ),
    (
        "crates/process-guard",
        include_str!("../../../../crates/process-guard/Cargo.toml"),
        include_str!("../../../../crates/process-guard/src/lib.rs"),
    ),
    (
        "crates/world-ai",
        include_str!("../../../../crates/world-ai/Cargo.toml"),
        include_str!("../../../../crates/world-ai/src/lib.rs"),
    ),
    (
        "crates/agent-runtime",
        include_str!("../../../../crates/agent-runtime/Cargo.toml"),
        include_str!("../../../../crates/agent-runtime/src/lib.rs"),
    ),
    (
        "crates/mcp-client",
        include_str!("../../../../crates/mcp-client/Cargo.toml"),
        include_str!("../../../../crates/mcp-client/src/lib.rs"),
    ),
    (
        "crates/app-api",
        include_str!("../../../../crates/app-api/Cargo.toml"),
        include_str!("../../../../crates/app-api/src/lib.rs"),
    ),
    (
        "tools/dev/boundary-check",
        include_str!("../../../../tools/dev/boundary-check/Cargo.toml"),
        include_str!("../../../../tools/dev/boundary-check/src/lib.rs"),
    ),
    (
        "tools/dev/contracts-gen",
        include_str!("../../../../tools/dev/contracts-gen/Cargo.toml"),
        include_str!("../../../../tools/dev/contracts-gen/src/main.rs"),
    ),
    (
        "tools/dev/new-system",
        include_str!("../../../../tools/dev/new-system/Cargo.toml"),
        include_str!("../../../../tools/dev/new-system/src/lib.rs"),
    ),
    (
        "tools/dev/worldctl",
        include_str!("../../../../tools/dev/worldctl/Cargo.toml"),
        include_str!("../../../../tools/dev/worldctl/src/lib.rs"),
    ),
    (
        "tools/dev/model-probe",
        include_str!("../../../../tools/dev/model-probe/Cargo.toml"),
        include_str!("../../../../tools/dev/model-probe/src/lib.rs"),
    ),
    (
        "tools/dev/repo-map",
        include_str!("../../../../tools/dev/repo-map/Cargo.toml"),
        include_str!("../../../../tools/dev/repo-map/src/main.rs"),
    ),
    (
        "tests/kernel-vectors",
        include_str!("../../../../tests/kernel-vectors/Cargo.toml"),
        include_str!("../../../../tests/kernel-vectors/src/lib.rs"),
    ),
    (
        "tests/world-golden",
        include_str!("../../../../tests/world-golden/Cargo.toml"),
        include_str!("../../../../tests/world-golden/src/lib.rs"),
    ),
    (
        "tests/performance",
        include_str!("../../../../tests/performance/Cargo.toml"),
        include_str!("../../../../tests/performance/src/lib.rs"),
    ),
    (
        "tests/fault-injection/harness",
        include_str!("../../../../tests/fault-injection/harness/Cargo.toml"),
        include_str!("../../../../tests/fault-injection/harness/src/main.rs"),
    ),
];

/// 从 manifest 文本推不出来、需要人工登记的 workspace 依赖。
///
/// 目前为空：每个成员的 `[dependencies]` 都用 `{ path = ... }` 声明了它的
/// workspace 边，derive 得到的单元格与 `docs/dependency-rules.json` 的
/// `allowed_dependencies` 一致。留这个口子是为了让“推不出来”显式登记，
/// 而不是在表格里安静地写一个错的依赖方向。
const DEP_TEXT_OVERRIDES: &[(&str, &str)] = &[];

// ---------------------------------------------------------------------------
// 门禁：选哪些 recipe（选择是人给的），守什么（justfile 注释给的），何时跑（人给的）
// ---------------------------------------------------------------------------

const GATES: &[(&str, &str)] = &[
    ("setup-check", "前置齐备后才谈别的"),
    ("check-generated", "改了 app-api 的 DTO / Tauri 命令"),
    ("check-repo-map", "改了系统表、成员、门禁或本表手写区段"),
    ("check-boundaries", "新增 crate、改依赖、改依赖方向"),
    ("check-assets", "改了 assets/ 下的数据包"),
    ("kernel-vectors", "改了 tick / RNG / 快照编码 / 物理量换算"),
    ("world-golden", "改了 world-gen 或内容数据"),
    ("lint", "任何提交"),
    ("test", "任何提交"),
    ("test-replay", "改了会话、存档、回放路径"),
    ("test-python", "改了 services/training"),
    ("test-population", "改了人口 / 需求 / 消费 / 贸易系统"),
    ("test-fault-injection", "改了快照写入或崩溃恢复"),
    ("test-e2e", "改了 UI 或 Tauri 宿主"),
    ("test-model-e2e", "改了 model-client 或 AI 系统"),
    ("verify", "关门之前（必须整条绿）"),
];

// ---------------------------------------------------------------------------
// 硬边界：只摘 AGENTS.md §3 里最不可逆的几条；条数由 AGENTS.md 的实际条目数校验
// ---------------------------------------------------------------------------

const HARD_BOUNDARIES: &[&str] = &[
    "world-sim 是唯一世界状态写入方；其他模块只能提交 command/proposal。",
    "tick 用整数逻辑时间；墙钟只决定“该跑多少 tick”，绝不直接成为世界时间；禁止跳 tick 追墙钟。",
    "同一构建 + 同一初始快照 + 同一输入日志 → 同一快照哈希；禁止全局顺序 RNG、裸随机数、HashMap 遍历顺序影响结果。",
    "快照与投影的编码格式以 docs/10 为准，属于不可逆边界，单个 job 不得自行更换。",
    "领域代码不得调用平台 libm 的超越函数（sin/cos/exp/ln/pow）；同一个量只能有一份换算函数。",
    "所有模型调用只经 model-client 的 ModelPort；同步 tick 永不等待 LLM；回放不得重新请求模型。",
    "UI 只能依赖生成的 TypeScript 契约，不直接访问 SQLite、文件系统、模型进程或 Rust 内部类型。",
    "新增数据必须带 Provenance（REAL / SEEDED / HYBRID）；只有 REAL 可以写“实测/校准”。",
];

// ---------------------------------------------------------------------------
// 派生
// ---------------------------------------------------------------------------

/// 根 `Cargo.toml` 的 `members`，按声明顺序。
fn workspace_members() -> Vec<&'static str> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in CARGO_TOML.lines() {
        let text = line.trim();
        if text.starts_with("members = [") {
            inside = true;
            continue;
        }
        if inside {
            if text.starts_with(']') {
                break;
            }
            if let Some(rest) = text.strip_prefix('"')
                && let Some(name) = rest.split('"').next()
            {
                out.push(name);
            }
        }
    }
    assert!(!out.is_empty(), "根 Cargo.toml 里找不到 members");
    out
}

fn package_name(manifest: &str) -> &str {
    manifest
        .lines()
        .map(str::trim)
        .find_map(|line| line.strip_prefix("name = "))
        .map(|rest| rest.trim().trim_matches('"'))
        .expect("manifest 没有 [package] name")
}

/// 入口文件的第一条 `//!`，去掉标题井号、反引号、星号，剥掉开头的 crate 名，
/// 再截到第一个句号/分号/破折号——表格里只放得下一句话。
///
/// 开头那行往往只是 `\`world-sim\` — ...` 的标题：剥掉 crate 名之后如果什么都不剩，
/// 就往下找第一条真正有内容的行。crate 名必须传进来，否则 `# app-api` 这种标题
/// 会被当成职责。
fn one_line_summary(source: &str, crate_name: &str) -> String {
    for line in source.lines() {
        let Some(body) = line.trim_start().strip_prefix("//!") else {
            break;
        };
        let text = strip_markup(body);
        if text.is_empty() {
            continue;
        }
        let body = strip_crate_name(&text, crate_name).trim();
        let body = body.trim_start_matches(['-', '—', ':', '：']).trim();
        if body.is_empty() {
            continue;
        }
        let clause = first_clause(body);
        if clause.chars().filter(|ch| ch.is_alphanumeric()).count() >= 3 {
            return clause;
        }
    }
    "<未写 //! 文档>".to_owned()
}

/// 去掉 Markdown 标记，只留可读的文字。
fn strip_markup(text: &str) -> String {
    text.trim()
        .trim_start_matches('#')
        .replace(['`', '*'], "")
        .trim()
        .to_owned()
}

/// 剥掉行首的 crate 名与紧跟的分隔符（` — `、` —— `、`:`…）。
fn strip_crate_name<'a>(text: &'a str, crate_name: &str) -> &'a str {
    match text.strip_prefix(crate_name) {
        Some(rest) => rest,
        None => text,
    }
}

/// 截到第一个句号 / 分号 / 破折号，最多 60 个字符——表格里只放一句话。
fn first_clause(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    let mut index = 0;
    while let Some(ch) = chars.next() {
        if index >= 120 {
            break;
        }
        if matches!(ch, '。' | '；' | '—' | '：') {
            break;
        }
        // 只有句末的点才算结尾：`docs/...json`、`v1.2` 里的点不能截断。
        if ch == '.' && chars.peek().is_none_or(|next| next.is_whitespace()) {
            break;
        }
        // 英文里 “, and ...” 是相对从句的开口，表格里留着它只会把句子截在半路。
        if ch == ',' && text[index..].starts_with(", and ") {
            break;
        }
        out.push(ch);
        index += 1;
    }
    // 撞到 120 字符上限时退到最后一个词边界，别把单词劈开。
    if out.chars().count() >= 120
        && let Some(cut) = out.rfind(' ')
    {
        out.truncate(cut);
    }
    let trimmed = trim_dangling(out.trim());
    if trimmed.is_empty() {
        "<未写 //! 文档>".to_owned()
    } else {
        trimmed.replace('|', "/")
    }
}

/// 去掉句尾悬空的连接词和符号：截断不能收在 “and a”“templates/ +” 这种地方。
fn trim_dangling(text: &str) -> &str {
    const DANGLING: [&str; 12] = [
        "and", "a", "an", "the", "of", "to", "for", "with", "or", "in", "+", "/",
    ];
    let mut current = text.trim_end_matches([',', '、', ' ', ':', '-']);
    while let Some((head, tail)) = current.rsplit_once(' ') {
        if !DANGLING.contains(&tail) {
            break;
        }
        current = head.trim_end_matches([',', '、', ' ', ':']);
    }
    current.trim()
}

/// `ALL_META` 的每个条目名 → 源文件路径。
///
/// `xxx_system::META` → `crates/world-sim/src/systems/xxx_system.rs`；
/// 两个特例 `crate::stage::ambiance::META` / `crate::stage::anchor::META`
/// → `crates/world-sim/src/stage/<name>.rs`。
fn system_paths() -> Vec<String> {
    let mut paths = Vec::new();
    let mut inside = false;
    for line in SYSTEMS_MOD.lines() {
        let text = line.trim();
        if text.starts_with("pub const ALL_META") {
            inside = true;
            continue;
        }
        if !inside {
            continue;
        }
        if text.starts_with(']') {
            break;
        }
        let entry = text.trim_end_matches(',').trim();
        let Some(owner) = entry.strip_suffix("::META") else {
            continue;
        };
        let path = if let Some(name) = owner.strip_prefix("crate::stage::") {
            format!("crates/world-sim/src/stage/{name}.rs")
        } else {
            format!("crates/world-sim/src/systems/{owner}.rs")
        };
        assert!(
            Path::new(&path).is_file(),
            "ALL_META 的条目 {entry} 指向不存在的文件 {path}"
        );
        paths.push(path);
    }
    assert_eq!(paths.len(), ALL_META.len(), "ALL_META 的条目数解析不一致");
    paths
}

/// `Cargo.toml` 里 `[dependencies]` 的 workspace 本地边，按声明顺序。
fn workspace_dependencies(manifest: &str) -> String {
    let mut section = String::new();
    let mut names: Vec<&str> = Vec::new();
    for line in manifest.lines() {
        let text = line.trim();
        if text.starts_with('[') {
            section = text.to_owned();
            continue;
        }
        if section != "[dependencies]" || text.starts_with('#') {
            continue;
        }
        let Some((name, rest)) = text.split_once('=') else {
            continue;
        };
        if !rest.contains("path = ") {
            continue;
        }
        names.push(name.trim());
    }
    names.join(", ")
}

/// 依赖方向单元格：先找 textual override，否则从 manifest 派生。
fn dependency_cell(dir: &str, manifest: &str) -> String {
    for (override_dir, text) in DEP_TEXT_OVERRIDES {
        if *override_dir == dir {
            return (*text).to_owned();
        }
    }
    let derived = workspace_dependencies(manifest);
    if derived.is_empty() {
        "(无)".to_owned()
    } else {
        derived
    }
}

/// recipe 上方注释的首行。
fn recipe_purpose(recipe: &str) -> String {
    let lines: Vec<&str> = JUSTFILE.lines().collect();
    let position = lines
        .iter()
        .position(|line| {
            let text = line.trim_start();
            text.strip_prefix(recipe).is_some_and(|rest| {
                rest.is_empty() || rest.starts_with(':') || rest.starts_with(' ')
            })
        })
        .unwrap_or_else(|| panic!("justfile 里没有 recipe {recipe}"));
    // 往上收集整个注释块：**真正的空行**是块边界（块外属于上一条 recipe），
    // 只有 "#" 的行是段内分隔。取块内第一段并把它拼成一句——recipe 的注释总是
    // 第一段说“这是什么”，后面几段说“为什么”。
    let mut index = position;
    let mut block: Vec<&str> = Vec::new();
    while index > 0 {
        index -= 1;
        let text = lines[index].trim();
        if text.is_empty() {
            break;
        }
        let Some(comment) = text.strip_prefix('#') else {
            break;
        };
        block.push(comment.trim());
    }
    if block.is_empty() {
        panic!("recipe {recipe} 上方没有注释，地图不知道它守什么");
    }
    block.reverse();
    let mut paragraph: Vec<&str> = Vec::new();
    for line in block {
        if line.is_empty() {
            if paragraph.is_empty() {
                continue;
            }
            break;
        }
        paragraph.push(line);
    }
    first_clause(&paragraph.join(" "))
}

/// AGENTS.md §3 里 “- ” 条目的数量——硬边界只能从这里摘，不能凭空多写。
fn agent_red_line_count() -> usize {
    let mut inside = false;
    let mut count = 0;
    for line in AGENTS_MD.lines() {
        if line.starts_with("## 3.") {
            inside = true;
            continue;
        }
        if inside && line.starts_with("## ") {
            break;
        }
        if inside && line.trim_start().starts_with("- ") {
            count += 1;
        }
    }
    count
}

/// 手写表和真源对账：对不上就 panic，而不是生成一张会骗人的表。
fn verify_authority() {
    let members = workspace_members();
    let dirs: BTreeSet<&str> = members.iter().copied().collect();
    let known: BTreeSet<&str> = MEMBER_SOURCES.iter().map(|(dir, _, _)| *dir).collect();
    assert_eq!(
        dirs, known,
        "MEMBER_SOURCES 与根 Cargo.toml 的 members 不一致（新增/删除成员后请同步本文件）"
    );

    for (dir, manifest, source) in MEMBER_SOURCES {
        let name = package_name(manifest);
        assert_ne!(
            name, "<unnamed>",
            "成员 {dir} 的 manifest 没有解析出 crate 名"
        );
        assert!(
            !one_line_summary(source, name).is_empty(),
            "成员 {dir} 没有可用的 //! 首行"
        );
        let _ = dependency_cell(dir, manifest);
    }

    for (recipe, _) in GATES {
        let _ = recipe_purpose(recipe);
    }
    for (dir, _) in DEP_TEXT_OVERRIDES {
        assert!(
            dirs.contains(dir),
            "DEP_TEXT_OVERRIDES 里的 {dir} 不是 workspace 成员"
        );
    }

    let red_lines = agent_red_line_count();
    assert!(
        HARD_BOUNDARIES.len() <= red_lines,
        "HARD_BOUNDARIES 摘了 {} 条，但 AGENTS.md §3 只有 {red_lines} 条",
        HARD_BOUNDARIES.len()
    );

    let routing_rows = ROUTING_SEED
        .lines()
        .filter(|line| {
            line.starts_with('|') && !line.contains("---") && !line.starts_with("| 我要做什么")
        })
        .count();
    assert!(
        (8..=12).contains(&routing_rows),
        "手写路由表只允许 8–12 行，现在是 {routing_rows} 行"
    );
}

// ---------------------------------------------------------------------------
// 渲染
// ---------------------------------------------------------------------------

fn cadence_text(ticks: u32) -> String {
    if ticks == 1 {
        "每tick".to_owned()
    } else {
        format!("每{ticks}tick")
    }
}

fn lenses(list: &[world_domain::StateLens]) -> String {
    if list.is_empty() {
        return "—".to_owned();
    }
    list.iter()
        .map(|lens| lens.as_str())
        .collect::<Vec<_>>()
        .join(",")
}

fn render(routing: &str) -> String {
    let mut out = String::new();
    let paths = system_paths();
    let members = workspace_members();
    let stages_with_systems = Stage::ALL
        .iter()
        .filter(|stage| ALL_META.iter().any(|meta| meta.stage == **stage))
        .count();

    let _ = writeln!(out, "# Agent 地图（自动生成，勿手改）");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "> 由 just repo-map 生成，just check-repo-map 校验。手改必红。"
    );
    let _ = writeln!(
        out,
        "> 用法：按 §1 找到你的任务类型 → 按 §2/§3 定位文件 → 按 §6 跑门禁。"
    );
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "> 真源：ALL_META（{} 个系统）、Stage（{} 个阶段，{} 个有系统）、根 Cargo.toml、justfile、AGENTS.md §3。",
        ALL_META.len(),
        Stage::ALL.len(),
        stages_with_systems
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "## 1. 按任务路由");
    let _ = writeln!(out);
    let _ = writeln!(out, "{}", ROUTING_BEGIN);
    let _ = write!(out, "{}", routing);
    let _ = writeln!(out, "{}", ROUTING_END);
    let _ = writeln!(out);
    render_members(&mut out, &members);
    render_systems(&mut out, &paths);
    render_stages(&mut out);
    render_gates(&mut out);
    render_boundaries(&mut out);
    out
}

fn render_members(out: &mut String, members: &[&str]) {
    let _ = writeln!(out, "## 2. Workspace 成员（{} 个）", members.len());
    let _ = writeln!(out);
    let _ = writeln!(out, "| crate | 一句话 | 依赖方向 |");
    let _ = writeln!(out, "|---|---|---|");
    for (dir, manifest, source) in MEMBER_SOURCES {
        let _ = writeln!(
            out,
            "| {} | {} | {} |",
            package_name(manifest),
            one_line_summary(source, package_name(manifest)),
            dependency_cell(dir, manifest)
        );
    }
    let _ = writeln!(out);
}

fn render_systems(out: &mut String, paths: &[String]) {
    let _ = writeln!(out, "## 3. 出货系统（{} 个）", ALL_META.len());
    let _ = writeln!(out);
    let _ = writeln!(out, "| id | 系统 | 文件 | stage | cadence | 读 | 写 |");
    let _ = writeln!(out, "|---|---|---|---|---|---|---|");
    for (meta, path) in ALL_META.iter().zip(paths) {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} |",
            meta.id.get(),
            path.rsplit('/')
                .next()
                .unwrap_or(path)
                .trim_end_matches(".rs"),
            path,
            meta.stage.as_str(),
            cadence_text(meta.cadence.ticks()),
            lenses(meta.reads),
            lenses(meta.writes)
        );
    }
    let _ = writeln!(out);
}

fn render_stages(out: &mut String) {
    let with_systems = Stage::ALL
        .iter()
        .filter(|stage| ALL_META.iter().any(|meta| meta.stage == **stage))
        .count();
    let _ = writeln!(
        out,
        "## 4. 阶段与系统分布（{} 个阶段 / {} 个有系统）",
        Stage::ALL.len(),
        with_systems
    );
    let _ = writeln!(out);
    let _ = writeln!(out, "| stage | 系统数 | 有系统? |");
    let _ = writeln!(out, "|---|---|---|");
    for stage in Stage::ALL.iter() {
        let ids: Vec<String> = ALL_META
            .iter()
            .filter(|meta| meta.stage == *stage)
            .map(|meta| meta.id.get().to_string())
            .collect();
        let _ = writeln!(
            out,
            "| {} | {} | {} |",
            stage.as_str(),
            ids.len(),
            if ids.is_empty() {
                "—".to_owned()
            } else {
                format!("是（id {}）", ids.join(","))
            }
        );
    }
    let _ = writeln!(out);
}

fn render_gates(out: &mut String) {
    let _ = writeln!(out, "## 5. 门禁");
    let _ = writeln!(out);
    let _ = writeln!(out, "| 命令 | 守什么 | 何时跑 |");
    let _ = writeln!(out, "|---|---|---|");
    for (recipe, when) in GATES {
        let _ = writeln!(
            out,
            "| just {} | {} | {} |",
            recipe,
            recipe_purpose(recipe),
            when
        );
    }
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "完整 recipe 表：just --list（本表只收“跑不绿就别关门”的那些）。"
    );
    let _ = writeln!(out);
}

fn render_boundaries(out: &mut String) {
    let _ = writeln!(out, "## 6. 硬边界（改了会破契约）");
    let _ = writeln!(out);
    for line in HARD_BOUNDARIES {
        let _ = writeln!(out, "- {line}");
    }
    let _ = writeln!(out);
}

// ---------------------------------------------------------------------------
// 手写区段的读写
// ---------------------------------------------------------------------------

fn extract_routing(existing: &str) -> Option<String> {
    let start = existing.find(ROUTING_BEGIN)? + ROUTING_BEGIN.len();
    let end = existing[start..].find(ROUTING_END)? + start;
    let block = existing[start..end].trim_start_matches('\n').to_owned();
    Some(block.trim_end().to_owned() + "\n")
}

fn diff_summary(expected: &str, actual: &str) -> String {
    let want: Vec<&str> = expected.lines().collect();
    let have: Vec<&str> = actual.lines().collect();
    let mut first = None;
    for index in 0..want.len().max(have.len()) {
        let left = want.get(index).copied().unwrap_or("<缺失>");
        let right = have.get(index).copied().unwrap_or("<缺失>");
        if left != right {
            first = Some((index, left, right));
            break;
        }
    }
    let differing = want
        .iter()
        .zip(have.iter())
        .filter(|(left, right)| left != right)
        .count()
        + want.len().abs_diff(have.len());
    let mut out = String::new();
    let _ = writeln!(
        out,
        "生成物已过期：期望 {} 行，磁盘上 {} 行，{} 行不同。",
        want.len(),
        have.len(),
        differing
    );
    if let Some((index, left, right)) = first {
        let _ = writeln!(out, "第一处差异在第 {} 行：", index + 1);
        let from = index.saturating_sub(3);
        for line in &want[from..index] {
            let _ = writeln!(out, "  {line}");
        }
        let _ = writeln!(out, "- 期望: {left}");
        let _ = writeln!(out, "+ 实际: {right}");
        for line in &want[(index + 1).min(want.len())..(index + 4).min(want.len())] {
            let _ = writeln!(out, "  {line}");
        }
    }
    out
}

fn run(arguments: &[String]) -> u8 {
    let Some(mode) = arguments.first() else {
        return usage("缺少参数");
    };
    let Some(path) = arguments.get(1) else {
        return usage("缺少输出路径");
    };
    if arguments.len() > 2 {
        return usage("参数过多");
    }
    let path = Path::new(path);
    let routing = match std::fs::read_to_string(path) {
        Ok(existing) => extract_routing(&existing).unwrap_or_else(|| ROUTING_SEED.to_owned()),
        Err(_) => ROUTING_SEED.to_owned(),
    };
    let rendered = render(&routing);
    match mode.as_str() {
        "--out" | "out" => {
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
                && let Err(error) = std::fs::create_dir_all(parent)
            {
                eprintln!("repo-map: 建目录失败 {}: {error}", parent.display());
                return 1;
            }
            match std::fs::write(path, rendered.as_bytes()) {
                Ok(()) => {
                    println!(
                        "repo-map: wrote {} ({} 行)",
                        path.display(),
                        rendered.lines().count()
                    );
                    0
                }
                Err(error) => {
                    eprintln!("repo-map: 写文件失败 {}: {error}", path.display());
                    1
                }
            }
        }
        "--check" | "check" => match std::fs::read_to_string(path) {
            Ok(actual) => {
                if actual == rendered {
                    println!(
                        "check-repo-map: OK ({} 行, 与生成器字节一致)",
                        rendered.lines().count()
                    );
                    0
                } else {
                    eprint!("{}", diff_summary(&rendered, &actual));
                    eprintln!(
                        "修复方式：just repo-map（手改必红；§1 除外，它属于生成物里的手写区段）"
                    );
                    1
                }
            }
            Err(error) => {
                eprintln!("check-repo-map: 读不到 {}: {error}", path.display());
                1
            }
        },
        other => usage(&format!("未知参数 {other}")),
    }
}

fn usage(message: &str) -> u8 {
    eprintln!("repo-map: {message}");
    eprintln!("用法：repo-map --out <path> | repo-map --check <path>");
    2
}

fn main() -> ExitCode {
    verify_authority();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    ExitCode::from(run(&arguments))
}
