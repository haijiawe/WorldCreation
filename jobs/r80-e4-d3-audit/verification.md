# R80 验收：E4 的 D3 可行性审计

状态：**completed**（只读审计；`S6-E4`/`S7-E4` 保持 D2）
日期：2026-12-02
契约：`contract.md`
结论：`feasibility.md`
来源清单：`source-audit.csv`

## 1. 交付物

| 文件 | 内容 |
|---|---|
| `contract.md` | 审计边界、四件判据、验收与回滚 |
| `feasibility.md` | 结论、整格范围、四件逐条、P 包络、外部来源、后续路径 |
| `source-audit.csv` | 5 个外部候选来源的出处/覆盖/许可/判定 |
| `compare-p-factor.mjs` | 只读包络对照脚本（不链接 Rust） |
| `compare-p-factor.txt` | 脚本运行原文，exit 0 |
| `grid-audit.txt` | 144 格审计原文，16 PASS / 0 FAIL |
| `check-repo-map.txt` / `check-boundaries.txt` / `check-assets.txt` / `check-generated.txt` | 仓库门禁原文，均 exit 0 |

## 2. D3 四件逐条

| 要件 | 结果 | 证据 |
|---|---|---|
| D2 | **成立** | `docs/15` 两行 D2；R48/R77/R78/R79 的代码、参数、失败路径、单测、回放 |
| 真实数据或明确参照 | **不成立（只有局部参照）** | USDA AH-537 表 13 只覆盖等高耕作 1–25% 坡度；默认 7 区 6 区在 1% 以下；SoilErosionDB/EUSEDcollab/Walnut Gulch/巴西小区均不能映射 15 个气候码 |
| 校准记录 | **不成立** | `world-hydro/CALIBRATION.md` §8 明确写 `K`/`LS`/`P`/表土厚度是参照或模型假设；没有按 `docs/14` §4.4 的“参照值 vs 本仓值”报告；R80 的包络对照记录 −16.67% 到 −44.44% 偏差 |
| 回放证据 | **只够 D2** | R77/R78/R79 的 `first_divergence=null` 证明同输入同哈希，不证明被真实世界检验 |

结论：四件没有同时成立，不能写 D3；整格 E4 还有未建模的地质/地貌部分，连“土壤子机制校准”也不能升整格。

## 3. P 包络对照关键读数

参照：USDA AH-537（1978）表 13，等高耕作。

| 坡度 % | USDA `P` | 模型最大改良 `P` | 模型侵蚀偏差 |
|---:|---:|---:|---:|
| 1–2 | 0.60 | 0.50 | −16.67% |
| 3–5 | 0.50 | 0.50 | 0% |
| 6–8 | 0.50 | 0.50 | 0% |
| 9–12 | 0.60 | 0.50 | −16.67% |
| 13–16 | 0.70 | 0.50 | −28.57% |
| 17–20 | 0.80 | 0.50 | −37.50% |
| 21–25 | 0.90 | 0.50 | −44.44% |

默认世界 `info-default-8760.json`：7 区中 6 区 `slope_bp` 2–73（0.02–0.73%），低于表 13 的 1% 下界；唯一在域内的 `ice_cap` 是 313 bp（3.13%），但 `farming_soil_bp=0`。没有“有正地力且在 1–25% 域内”的默认点。

## 4. 门禁

| 门禁 | 结果 |
|---|---|
| `node jobs/grid-audit-v2/verify-grid-audit.mjs` | **16 PASS / 0 FAIL**；分布 **D1 63 / D2 36 / D3 1 / N/A 44** |
| `just check-repo-map` | exit 0 |
| `just check-boundaries` | exit 0 |
| `just check-assets` | exit 0 |
| `just check-generated` | exit 0 |
| `git diff --check` | exit 0（仅 docs/16 CRLF 提示，无 whitespace error） |
| `node jobs/r80-e4-d3-audit/compare-p-factor.mjs` | exit 0 |

本批不改代码/schema/存档，**不重跑 Rust 全量**；最近一次代码门禁仍是 R79 的
**207 段 / 4,202 passed / 0 failed / 9 ignored / 1 filtered，exit 0**。不能把 R80 的
“docs 全绿”写成“4,202 在本批重新跑过”。

## 5. 限制

1. 外部数据集只做了元数据/页面级审计，没有下载全量数据做复算；`source-audit.csv` 的
   “不能用于 D3”是覆盖/尺度/许可层面的判断，不是对每个数据集质量的最终评价。
2. SoilErosionDB 的 GitHub 仓库在审计时返回 404、Zenodo 页面需 JavaScript；这不等于论文
   数据不存在，只说明“本仓当前没有可复现的获取路径”，所以不能写成已入库。
3. USDA AH-537 表 13 是**明确参照**，不是田间实测；R80 只用它做包络对照，没有把它冒充
   校准集。
4. 本审计不改变 `docs/15` 的 `project_level`、`gap` 或 `subcells`；E4 拆格是下一步的矩阵
   决策，不在本批做。

## 6. 复现

```powershell
Set-Location 'E:\GitHub\我的项目\WorldCreation-main'
$node = 'C:\Users\MSUser\AppData\Local\Doubao\User Data\sandbox_runtime\bases\fa694f517e5995233c80a9a8db5212c2\node\node.exe'
& $node jobs\r80-e4-d3-audit\compare-p-factor.mjs
& $node jobs\grid-audit-v2\verify-grid-audit.mjs
```

`compare-p-factor.txt`、`grid-audit.txt` 是本次运行的原文；若代码或默认世界改变，必须重跑，
不能复用本文件的读数。

## 7. 判定

**R80 通过（只读审计完成）；`S6-E4` / `S7-E4` 保持 D2。** 这不是“D3 失败”，而是把
D3 从“再补一个参数”改成“先拆格/先有真实数据”；在没有真实流域数据与整格地质/地貌模型
之前，任何 E4 的 D3 声明都是过度声称。
