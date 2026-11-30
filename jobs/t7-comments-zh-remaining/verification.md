# T7 英文注释全量中文化 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **完成**（全仓英文散文注释清零，门禁实测通过） |
| 对应 contract | `jobs/t7-comments-zh-remaining/contract.md` |
| 收口日期 | 2026-11-28 |

## 1. 结果

`crates/**`、`apps/studio/src/**`、`apps/studio/src-tauri/**` 下剩余英文散文注释全部译为中文，代码行为零变化。

本轮累计 **364 个文件、15,622 增 / 15,629 删**；净减 7 行来自看板文档重写（`jobs/comments-zh-board.md`），其余 363 个源码文件增删逐文件对称。

## 2. 范围内含此前漏扫的两块

| 范围 | 说明 | 结果 |
| --- | --- | --- |
| `crates/*/src`、`apps/studio/src` | 主批次 | ✅ 清零 |
| `apps/studio/src-tauri` | **独立 workspace，`cargo fmt --all` 管不到，此前从未纳入扫描** | ✅ 520 → 0 |
| `crates/*/tests` | **集成测试目录，此前批次计划完全未覆盖** | ✅ 2,742 → 0 |

## 3. 实测证据

| 命令/入口 | 退出码 | 关键输出 |
| --- | --- | --- |
| **`just verify`（全量门禁）** | **0** | setup-check / check-generated / check-repo-map / check-boundaries / check-assets / kernel-vectors / world-golden / lint / test 全部通过 |
| `cargo check --workspace --all-targets` | 0 | Finished dev profile，25.36s |
| 兜底扫描 `.tmp/t7-final2.mjs` | 0 | `TOTAL=0`（全仓英文散文） |
| `git diff --numstat` 对称性 | 0 | 363 个代码文件全部 `n / n`，唯一不对称项是本看板 |
| 剥注释逐字比对 `.tmp/t7-checkall.mjs` | 0 | 363 个源码文件 `CODE_CHANGED = 0` |
| `pnpm -C apps/studio typecheck` | 0 | `tsc --noEmit` 无错误 |
| `.tmp/t7-tool.mjs selftest` | 0 | `SELFTEST lines=14070 bad=0`（prefix+body+suffix 可逐字重建原行） |

## 4. 工具链（已清理）

本轮用的 Node 流水线（extract / selftest / apply / verify / 全仓兜底扫描）是一次性工具，收口后已随 `.tmp/t7-*` 一并删除（9.7 MB 临时产物）。
需要复现时，关键不变量是：**每行注释拆成 `prefix + body + suffix`，写回只替换 body**，并用 selftest 校验三元组能逐字重建原行；写回前逐条校验「当前行正文 == 抽取时的 en」。

## 4.1 门禁抓出的两个真问题（已修）

| 问题 | 现象 | 根因 | 修法 |
| --- | --- | --- | --- |
| 生成物变旧 | `check-generated` 报 stale | `packages/contracts/src/generated/bindings.ts` 由 `contracts-gen` 从 Rust rustdoc 生成，注释翻译会传播进去 | 跑 `just generate` 重新生成，禁止手改；diff 501 增 / 509 删，**非注释行 0 条** |
| 缩进被改坏 | `lint` 报 18 处 `clippy::doc_overindented_list_items` | 子代理给的 `zh` 夹带前导空格，部分写回路径未 trim，导致标记后空白从 3 格涨到 5 格 | 以父提交为基准把「标记后空白」归位原值，只动空白不动正文；归位 84 行 / 14 文件 |

## 4.2 术语统一：`world` 归回「世界」

收口前做了一次机械核对：本轮新译注释里 `world` 保留英文 1,286 行、译作「世界」696 行。但**父提交 `096167d` 已有的 30,065 行中文注释里，`world` 译作「世界」1,707 行、保留英文 511 行（77% 走中文）** —— 也就是说本轮给子代理的「保留 `world` 英文」指令与仓库既有主流风格相反，`tick`（英文 1,106 / 中文 6）与 `being`（英文 449 / 中文 43）才是该保留英文的那两个。

| 术语 | 父提交既有风格 | 本次动作 |
| --- | --- | --- |
| `world` | 77% 译作「世界」 | 本轮新译里 934 处独立 `world` 改为「世界」（932 处脚本、2 处手工） |
| `tick` | 英文为主 | 不动；`ai_pump.rs:8` 的「时序」译自 `Timing`，不是 `tick` |
| `being` | 英文为主 | 不动；7 处「生灵」是 T5/T6 既有译法，不是本轮产物 |

改法上的两个约束：**先遮蔽反引号内联代码**再替换（`world_id`、`create_world` 这类标识符一个不动），**只在中文紧邻时才吃空格**（避免把 `* world` 这种项目符号的空格吞掉）。

第一版规则写松了：`([\u4e00-\u9fff]?)\s+世界` 里的分组可选，于是 `//! * world` 变成 `//! *世界`、文档列表的续行缩进也被吃掉，`clippy::doc_lazy_continuation` 当场报 2 处。整批回滚重做，改为要求「中文紧邻」才吃空格，并把「注释前缀（缩进 + 标记 + 标记后空白）必须逐字不变」加进校验。重做后 197 文件 / 932 行（另 2 处跨行反引号行手工改），代码行、内联代码、注释前缀三者零变动；`packages/contracts/src/generated/bindings.ts` 随之重生成（11 行），`just verify` 再跑一次 exit 0。

## 5. 偏差与踩坑

1. **按行数切片导致同一文件被多个子代理重复翻译**（`studio-6` 一度 3 个代理同时写）。已改为「按文件切分、程序校验重复数=0」。
2. **JSDoc 块注释尾部 ` */` 被丢弃**，一度破坏 3 个 `.ts` 文件的语法；已 `git checkout` 回滚，并把扫描器改为三元组（prefix/body/suffix）。
3. **47 行译文整体错位**（`app-api-2`）：并发覆盖 + 按序对齐。已按正确映射回填，现 `ok=187 wrong=0`。
4. **并发 ≥3 个子代理会被上游终止**（反复出现）。最终每批只派 2 个。
5. **扫描范围长期只含 `src/`**，导致 `tests/` 与 `src-tauri/` 整块漏扫；收口时靠全仓库兜底扫描才发现。
6. **判据反复迭代 4 轮**：最初把解引用代码行 `*entry = ...`、rustdoc 表格行、wire 形状当散文；最终口径为「≥2 个纯字母英文词 + 无代码符号 + 非表格/非逗号清单」。

## 6. 未验证

- 未逐句复核译文语义正确性；风险限于表述，不影响可执行语义（diff 无代码行）。

## 7. 剩余风险

- 中文译名由子代理给出，术语表覆盖不到的专有名词可能存在译法不统一（如 `wire` 有「传输」「线上」两种译法并存）。
- 跨行英文句子按行拆译，单读某一行可能语义不完整；这是「不合并、不重排」规则的必然代价。