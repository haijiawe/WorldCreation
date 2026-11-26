# p2-studio-frontend 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **partial** |

## 1. 结果

- 状态：**partial**
- 完成时间：2026-11-27
- 对应 contract：`jobs/p2-studio-frontend/contract.md`
- 结论：三件目标里两件完成、一件按 brief 预设的「契约缺失」条件停下。(a) `docs/11-open-work.md` 五处过期待办已用「真实消费点」实证订正，每条带 `文件:行号`；(b) 宗教/习俗/体育三层的前端面板**未开工**——`packages/contracts` 里没有这三层的数据形状，brief §1.2 明确要求此时停下而不是自造 DTO；(c) ESLint 判定为**越界**，只出分析不改代码。前端代码零改动，因此新增测试为零。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `docs/11-open-work.md` | 订正 5 处（§3.2 第 88/90/91/93 行、§3.4 卡片 import 半句） | 已交付却仍标未做，见 §3.1 |
| `jobs/p2-studio-frontend/contract.md` | 新建 | brief 要求 |
| `jobs/p2-studio-frontend/verification.md` | 新建 | 本文件 |

`apps/studio/src/**` **零改动**（原因见 §6 偏差）。`crates/**`、`packages/contracts/src/generated/**`、`apps/studio/src-tauri/**`、`tests/population/**`、`justfile`、`package.json` 全部未触碰。

## 3. 实测证据

### 3.1 `docs/11` 每条订正的实证

判据：**找真实消费点**，不是类型定义存在。每条都要求「谁调用了它」能被指出来。

| `docs/11` 位置 | 原文说 | 实测结论 | 实证（文件:行号） | 为什么这证明已交付 |
|---|---|---|---|---|
| `:88` agent 宿主 IPC | 未落地 | **已交付** | `apps/studio/src-tauri/src/lib.rs:1435` `fn approval_submit(`、`:1463` `fn approval_list(`、`:1487` `fn approval_decide(`；`:218-220` 三条都在 `generate_handler![]` 表内 | 不只是有函数：三条都已注册进 Tauri 的命令表，webview 能 `invoke` 到 |
| `:88` `agent.sqlite` 归属 | 未定 | **已交付** | `crates/world-store/src/agent.rs:1` 自述 `<app_data>/agent/agent.sqlite`；`:208` 的 `open` 从 `paths` 取库路径；文件名常量在 `crates/world-store/src/layout.rs:79` `pub const AGENT_DB_FILE` | 库的路径由 `world-store` 的 layout 决定，不是 agent-runtime 自己拼 |
| `:90` 成长日志 | app-api 侧没有任何代码 | **已交付（旧文过期）** | `crates/app-api/src/growth.rs:195` `pub fn growth_export(`；`:216` `journal.push_str(&journal_line(row, being_name))`；`:223` `write_atomic(&dir, JOURNAL_FILE, &journal)`；宿主 `apps/studio/src-tauri/src/lib.rs:1106` `fn growth_export(`，`:221` 已进 handler 表 | 有真写入路径（读散文 → 逐条拼 `journal.jsonl` → 原子落盘），且宿主有命令、已注册 |
| `:91` 物化桥 | 没收进 app-api | **已交付（旧文过期）** | `crates/app-api/src/lib.rs:28` `pub mod materialise;`；`:80-83` `pub use materialise::{...}` 重导出 `generate`/`materialise`/`legal_archetypes`/`output_digest`/`digest_hex`/`REASON_UNUSABLE_SEED`；`crates/app-api/src` 内 `materialise` 共 **48** 处命中 | 模块被 `lib.rs` 声明并对外重导出 = 已从 `worldctl` 收口进 app-api 的公开面 |
| `:93` 散文 UI 无入口 | 无入口 | **前半句过期、后半句属实** | `apps/studio/src/narrative/NarrativePanel.tsx` 存在；挂载在 `apps/studio/src/pages/WorldPage.tsx:534` `<NarrativePanel client={narrativeClient} worldId={worldId} />`，导入在 `:45`；宿主 `narrative_query` 在 `apps/studio/src-tauri/src/lib.rs:1340`，`:199` 已进 handler 表。**后半句仍属实**：`crates/world-store/src/narrative.rs` 里 `delete`/`prune`/`vacuum`/`retention` **零命中**，`NarrativeStore` 只有 `open`(`:180`)/`append`(`:231`)/`rows_for_*`/`count`/`contains_proposal` | 面板真的挂在页面树上（不是孤儿组件），命令真的注册；而剪枝能力在存储层完全不存在 |
| `:117` 卡片 import 未注册 | 有实现但未注册 | **已注册** | `apps/studio/src-tauri/src/lib.rs:2206` `fn import_world_card(`；`:212` `import_world_card,` 在 `generate_handler![]` 表内；实现仍在 `crates/app-api/src/export/cards/ops.rs:317` | 同一文件里实现与注册都在，旧文「有实现但未注册」已不成立 |

**保持原文、未核实的一条**：`:92` 模型下载「sidecar 不发现已下载的文件、无更新清单、无自动更新」。**没改**，因为前半句与代码矛盾但不足以判过期：`crates/model-client/src/sidecar.rs:149-157` 的 `discover` 是三层（`:160` 显式路径 → `:174` 环境变量 → `:181` `discover_data_dir`），第三层确实会扫 data dir；但「无更新清单 / 无自动更新」属实（`crates/model-client/src` 里 `update_manifest` **零命中**）。一句真一句假，按 brief「只订正有实证的」保留原文，**标注未核实**。

其余未在 brief 清单里的条目（`:89` 满意度、`:114` 灾害、`:112` `efficiency_bp` 等）**未核实、未改动**。

### 3.2 验收命令与退出码

全部从仓库根运行，先按 `AGENTS.md` §4.1 设 `TMP`/`TEMP` 到 `%LOCALAPPDATA%\wc-test-temp`，并把 `pwsh7`、`just`、`npm` 加进 `PATH`。

| 命令 | 退出码 | 关键输出 | 环境 |
|---|---|---|---|
| `pnpm -r lint` | **0** | `packages/contracts lint: Done`；`apps/studio lint: Done`（各自跑 `tsc --noEmit`） | Node v26.13.1 / pnpm 9.15.0 |
| `pnpm -r test` | **0** | `apps/studio`：`Test Files 84 passed (84)`、`Tests 1275 passed (1275)`；`packages/contracts` 同轮通过 | 同上，vitest 5.1.0 / jsdom |
| `cargo run --quiet -p repo-map -- --out docs/agent-map.md` | **0** | `repo-map: wrote docs/agent-map.md (158 行)` | 同上 |

三种命令都未因本批改动而失败——本批唯一改的是 `docs/11-open-work.md` 与 `jobs/p2-studio-frontend/**`，两者都不在前端编译/测试闭包里。

`cargo test` **未跑**（brief 明令：会与 P1/r8 抢编译锁）。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| 本批不改模拟行为 | 未触碰 `crates/**` | §2 变更清单 |
| 既有前端断言 | 全绿，**未改弱任何一条** | `pnpm -r test` exit 0，1275 passed |
| 生成物零 diff | `packages/contracts/src/generated/**` 未触碰 | §2 |

## 5. 确定性和恢复

- Golden/hash：不适用（本批不进 `WorldState`）
- 回放：不适用
- 存档 round-trip：不适用
- 故障注入：不适用
- 未覆盖的边界：宗教/习俗/体育三层的 UI 完全没有代码

## 6. 偏差

- **与 contract 的范围偏差 1：宗教/习俗/体育面板未落地。**
  - 为什么：`packages/contracts/src/generated/bindings.ts:1769` 的 `LayerView` 只有 `PoliticsView | MilitaryView | ExplorationView | StageView | IndustryView | CultureView` **六个成员**；`religion`、`customs`、`sport` 在该文件里 **零命中**（`sport` 唯一一次命中是 `:25` 一句英文注释里的 `transport` 子串）。前端 `apps/studio/src/views/client.ts:33-40` 的 `LAYER_NAMES` 同样只有这六层。brief §1.2 写明「如果契约里还没有这三层的数据形状，停下来 hand_back 说明，不要自己改 `just generate` 的产物」——本批即按此停下。
  - 事实补充（供 P1 参考）：三层的事实已经存在，事件种类齐全——`crates/world-sim/src/religion.rs:91,93,95,97,99`（`religion.sect_founded`/`conversion`/`conflict`/`deity_ascended`/`dharma`）、`crates/world-sim/src/customs.rs:83,85,87,89`（`customs.region`/`taboo_violated`/`rite`/`language.region_shift`）、`crates/world-sim/src/sports.rs:87,89,91,93,95,98`（`sports.tournament`/`champion_crowned` + hero 四种）。缺的只是 `crates/app-api` 的读模型与随之而来的 DTO。
  - 对架构/依赖/数据格式的影响：无（未改动任何东西）。
  - 谁批准：待 lead 裁决（见 §7）。
- **与 contract 的范围偏差 2：ESLint 未引入，只出分析。**
  - 分析结论：**越界**。引入 ESLint 最少要动三处，其中两处在禁止清单内：
    1. `apps/studio/package.json` 的 `devDependencies`（允许改的前端包）→ 加 `eslint`、`typescript-eslint`、可选 `eslint-plugin-react-hooks`/`jsx-a11y`；
    2. **根 `pnpm-lock.yaml`** → `pnpm install` 必然重写，影响全仓三个 workspace 包（`apps/studio`、`packages/contracts`、根），属共享契约面；
    3. **`package.json` 的 dependencies 边界**：brief §2 禁止改根 `package.json` 的 `dependencies`。若把 `eslint` 提到根（很多 monorepo 的常规做法），直接越界；若只放 `apps/studio`，锁文件那一步仍然无法回避。
  - 另外 `just lint`（`justfile:85-90`）的第二步就是 `pnpm -r lint`，而 `apps/studio/package.json:11` 的 `"lint": "tsc --noEmit"`。若把 ESLint 塞进这条 script，等于**在没有改 `justfile` 的情况下改变了整仓 lint 门禁的语义**——analysis.md §3.2 也把这类改动划进串行队 S4。要做得干净必须改 `justfile`，而那是禁止路径。
  - 代价量化：新增 3–5 个 devDependencies（按最小集 `eslint` + `typescript-eslint` 算，传递依赖会带来 100+ 个包）；首次接入必然产生大量既有告警，需要一次专门的「清历史债」批次，否则就是 analysis.md 批评过的「落地即红的门禁」。
  - a11y 更便宜：仓库已有 `apps/studio/src/shell.a11y.test.tsx`（163 行，钉「跳到主内容」锚点与 roving tabindex），`aria-*`/`role=` 在 `apps/studio/src` 有 **351** 处。也就是说「无 a11y 专项」这句在 `docs/11:148` 里已经不完全成立——但本批**未改动那一行**（不在 brief 给的清单里，且「专项」的判据有歧义）。
  - 谁批准：无需（未改代码）。

## 7. 未验证与风险

- **未运行项及原因**：
  - `cargo test`：brief 明令不跑（与 P1/r8 抢编译锁）。
  - `just lint` / `just verify`：会跑 `cargo fmt`/`clippy`，同上。
  - `pnpm tauri build` / 真机 IPC：本机条件不具备（`docs/11` §3.3）。
- **推断项**：
  - 「宗教/习俗/体育三层需要新增 DTO」是**推断**，依据是 `LayerView` 联合类型只有六个成员 + `bindings.ts` 里三层零命中。没有跑 `cargo run -p contracts-gen` 去比对生成器的输入，因为那要编译 Rust。
  - 「ESLint 会重写 `pnpm-lock.yaml`」是**推断**（`pnpm install` 的常规行为），本批没有真的装包验证。
- **已知风险**：
  - `docs/11` 里 `:92`（模型下载）这句是**一半真一半假**，留着会继续误导下一个读者。建议由能编译 Rust 的一路给出 `discover` 的真实调用方后再订正。
  - `docs/11:148`「无 a11y 专项」与 `shell.a11y.test.tsx` 的存在有张力，但「专项」定义不清，未订正。
  - 本批前端代码零改动，所以「Studio 缺口」在代码层面**一点没补**——只是把边界判清楚了。
- **下一 job 必须处理的问题**：
  1. P1 出 `views/{religion,customs,sports}.rs` → 跑 `just generate` → 前端再建面板（**顺序不能反**，analysis.md §4.3）。
  2. `narrative.sqlite` 的剪枝（`docs/11:93` 后半句）仍是真缺口，落在 `world-store`，属串行队。
  3. ESLint / `just lint` 的接入必须与 `justfile` 变更合批，属串行队 S4。

## 8. 安全与性能

- 权限/工具/路径：只写 `docs/11-open-work.md` 与 `jobs/p2-studio-frontend/**`。
- 敏感数据：无。
- 性能是否达到 contract 目标：不适用（无运行时改动）。
- 若未达到：不适用。

## 9. 关闭

- 是否允许后续 job 依赖本结果：**yes**（`docs/11` 的 5 条订正可直接采信；宗教三层「契约缺失」的结论可采信）。
- 标记 partial 的依据：三件目标完 2 停 1，第 2 件按 brief 预设的 hand_back 条件主动停下，第 3 件按可行性判为越界。无越界改动。
- 回滚点：`git checkout -- docs/11-open-work.md`；删掉 `jobs/p2-studio-frontend/` 即回到本批之前。
- 需要重新评估的 ADR/未决事项：无。
> **附注（验收命令的副作用）**：`cargo run --quiet -p repo-map -- --out docs/agent-map.md` 按 brief §5 列为验收命令，它**会重写** `docs/agent-map.md`（输出 `wrote docs/agent-map.md (158 行)`）。该文件不在本批 Owned paths 内，但执行它正是 brief 要求的；本仓无 \`.git\`，无法用 diff 证明内容是否与原文逐字相同。若 lead 要求零 diff，对该文件执行一次还原即可。
