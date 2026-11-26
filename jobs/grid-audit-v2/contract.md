# grid-audit-v2 契约：144 格审计表按 §5.1 重做

status: ready
日期：2026-11-25

## 目标

把 `docs/15-144-grid-audit.csv` 从上一版的 10 列结构改写成 `docs/14-execution-spec-v2.md` §5.1 规定的 15 列结构，并把 14 个写在等级列的「缺」按 §5.1 第 149 行与 `jobs/grid-mapping-ruling/ruling.md` 归到 D1。

## 允许改

- `docs/15-144-grid-audit.csv`（唯一产出物）
- `jobs/grid-audit-v2/contract.md`、`jobs/grid-audit-v2/verification.md`
- `jobs/grid-audit-v2/verify-grid-audit.mjs` + `jobs/grid-audit-v2/evidence/**`
- `.tmp/**`

## 明确不改

`docs/design/**`、`docs/14-execution-spec-v2.md`、`crates/**`、`tests/**`、`apps/**`、`packages/**`、`services/**`、`Cargo.toml`、`justfile`、`AGENTS.md`、其他 `docs/*.md`。

## 数据来源

| 列 | 来源 |
|---|---|
| cell_id | `S<scale>-E<system>` 生成，S0–S7 × E0–E17 |
| scale_id / scale / system_id / system / design_status | `docs/design/world-engine-20261124/设计矩阵.csv` 逐行照抄 |
| project_level | N/A 格对 N/A；其余沿用上一版判级，14 个「缺」归 D1 |
| code_evidence | 上一版有效证据 + 对 14 格补的具体证据 |
| test_evidence | 证据文件里的 `#[cfg(test)]` 内嵌单测行，或 `crates/*/tests/*.rs` 的首个 `#[test]` 行与函数名 |
| data_evidence | `tests/population/baseline.json`、`tests/kernel-vectors/golden/*`、`tests/world-golden/golden/*` |
| calibration_evidence | `crates/world-hydro/CALIBRATION.md`（E3 格） |
| replay_evidence | `just test-replay`（E13 格） |
| gap / next_batch | 上一版，14 格按 ruling 改写为可执行缺口 |

## 验收

`node jobs/grid-audit-v2/verify-grid-audit.mjs` 全部 PASS（列名逐字、144 格覆盖、矩阵对齐、取值域、证据非空、文件:行存在、D3=0、gap 非空话）。

## 回滚

`git checkout -- docs/15-144-grid-audit.csv`。
