# JOB-0080 — 货币守恒、营养级与界面余项

状态：completed
能力判定：CAP-080 仍为 **partial**（成长日志与界面读口已落地，但 AI 侧 reflection、quality
标定与导出 UI 仍在缺口里）；CAP-036（生态资源同步）与本次货币/营养级两条后端缺陷同批处理，
账本口径见 `docs/06-feature-matrix.md` §1.1。
起始 HEAD：`4d8db0c`（JOB-0079 已绑定）
回滚点：`4d8db0c`

## 1. 本 job 解决的四件事

| # | 问题 | 来源 |
| --- | --- | --- |
| 1 | 同一笔交易两次进账，货币总量凭空增长 | JOB-0079 在界面上实测到的 +95,040 |
| 2 | 690 个物种全部落在营养级 0 | JOB-0079 生态面板的真读数 |
| 3 | 界面余项 P6/P7/P8/P9/P11 与「分层」分区的密度 | JOB-0079 视觉验收报告未修的 5 条 |
| 4 | 事件率变化后人口门禁的两条判据与世界脱节 | 本 job 改完 1、2 之后暴露 |

## 2. 不可违反的不变量

1. **钱不许凭空增加**：`market_system` 不得对「卖掉的货」再记一次国库收入；它只负责把
   工资从国库搬到居民钱包（`AddPolityTreasury { delta: -paid }` 配 `SetBeingPurse`）。
2. **国库不许为负**：付不起就这一 tick 不发，不允许先把国库压成负数再指望下一 tick 补上。
3. **营养级只能来自生成器的生物圈角色**：`SpeciesRecord::trophic_code` 必须由该物种在它
   所属气候带里的 `TrophicCode` 决定，不许再出现写死的常量。
4. **生成器的物种名单与角色向量等长**：`ZoneRoster::roles` 与 `ZoneRoster::species` 必须一一
   对应，任何一侧漏推都要在调试构建里立刻炸。
5. **判据随世界变，不许随世界失效**：人口门禁的界要么按实测重钉并留下两侧测量，要么改成
   从报告自身速率现算；不许「因为红了就调大」。
6. **界面不许编数据**：本轮所有数字都来自后端 DTO 或契约生成物。
7. **不许降低既有断言强度**：被替换的断言必须由更强或更具体的断言接替（例如
   `tax_reaches_the_treasury` 被三条按新语义的断言替换，而不是删掉）。
8. **注释与文档一律中文**（用户长期规则，m21095）；提交说明也是中文。

## 3. 不属于本 job

- 不重做经济模型：抽税扣谁的钱、商队抽成从哪出、货币回收口——见 `docs/09` OPEN-26 §2.3。
- 不做 `StateViewPanel`/`LayerViewPanel` 内部层选择行的 roving tabindex（两位专家各自留下
  的决策，需要新的写作用域）。
- 不动 `.ds-state` 外壳的存留（同上）。
- 不做发布链（代码签名按 m21863 明确跳过）。

## 4. 验收命令

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --no-fail-fast
cargo test --manifest-path apps/studio/src-tauri/Cargo.toml
cargo clippy --manifest-path apps/studio/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo run -q -p kernel-vectors -- --check
cargo run -q -p world-golden -- --check
cargo test -q --manifest-path tests/population/Cargo.toml
pnpm -C apps/studio exec tsc --noEmit
pnpm -C apps/studio exec vitest run
python tools/dev/ui-class-check.py
just verify
just test-replay
just test-fault-injection
just test-e2e        （前端与宿主都变过，先 pnpm -C apps/studio build 再 test-e2e-rebuild）
```

## 5. 写作用域

- 后端：`crates/world-sim/src/systems/market_system.rs`、`crates/world-content/src/model.rs`、
  `crates/world-gen/src/layers/biosphere.rs`、`crates/app-api/src/materialise.rs`、
  `tools/dev/worldctl/src/census.rs`、`tests/population/**`、`tests/world-golden/golden/**`。
- 前端：`apps/studio/src/**`（两位专家的子集见 verification §1）。
- 文档：`docs/09-open-decisions.md`、`docs/03`、`docs/06`、`docs/11`、`README.md`、`jobs/JOB-0080-*/`。

## 6. 回滚

整体回滚到 `4d8db0c` 即可：本 job 没有不可逆的数据迁移（`SchemaVersion` 仍 8，
`SUPPORTED_SCHEMA_VERSIONS = &[8]` 未动），世界金样重生成是纯派生产物。