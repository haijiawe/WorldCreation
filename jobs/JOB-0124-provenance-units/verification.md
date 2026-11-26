# JOB-0124 验收：数据溯源与显式水量单位（R1）

## 已实测



| 检查                  | 命令                                                                                                       | 结果                                                                                           |
| ------------------- | -------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| 单元 + 集成测试           | `cargo +stable test -p world-domain`                                                                     | 95 passed / 0 failed；集成 `tests/envelope_contract.rs` 5 passed；doc-tests 0；exit 0（2026-11-25） |
| 格式                  | `cargo +stable fmt --all --check`                                                                        | exit 0                                                                                       |
| Clippy（允许一条既有 lint） | `cargo +stable clippy -p world-domain --all-targets -- -D warnings -A clippy::chunks_exact_to_as_chunks` | exit 0                                                                                       |
| 下游编译                | `cargo +stable check -p world-sim`                                                                       | 见下方 “下游编译结果”                                                                                 |
| schema 未动           | `Select-String crates\world-domain\src\version.rs -Pattern 'CURRENT: Self = Self::new(21)'`              | 1 命中（仍为 21）                                                                                  |

## 新增测试（13 条）



* `provenance`：REAL 必须有来源且无种子；作者设定是 REAL 但非实测；SEEDED 必须有种子、拒绝观测日期、不得声称实测；HYBRID 两者都要；版本 0 拒绝；日期拒绝 2 月 30 日 / 非闰年 2 月 29 日；来源 / 分辨率拒绝空串与控制字符；种子指纹稳定；JSON round-trip。

* `units`：58.8 mm = 58,800 µm；报表毫米半远离零舍入；`1 µm × 1 m² = 1 mL`；80 mm × 10 km² = 800,000 m³；负深度无体积；JSON round-trip。

## 未验证



* 没有跑全仓 `just verify` / `cargo test --workspace`：本单只改 `world-domain`，全仓测试远超本单范围；`world-sim` 只做了 `cargo check`，没有跑它的测试。

* 没有在 pinned 1.96.0 工具链上跑 clippy：该工具链本轮安装不完整（缺 `rustc.exe`），实际使用 stable 1.100.0；两者 lint 集不同。

* 没有把 provenance 接进 `WorldOutput` 或 `WorldState`：那是 R2（JOB-0125），本单明确不做。

* 没有真实数据校准：0.735 的出处是设计包的 Alptal 参照，本单只做单位与类型，没有加载 `data/real`。

## 偏差



* 全量 `-D warnings` 被 `envelope.rs:107` 的 `chunks_exact_to_as_chunks` 阻断；该 lint 由 stable 1.100 新增，不是本单引入。为让本单代码通过，命令加了一条 `-A clippy::chunks_exact_to_as_chunks`；没有修改 `envelope.rs`。pinned 1.96 下预计不触发，但未实测。

* `cargo` 报 `world-domain` 的 `serde_json` 是 “unused dependency”：该依赖只在 `#[cfg(test)]` 与集成测试里用，属于既有清单问题；本单没有删依赖，避免扩大范围。

* `Micrometres`/`Millilitres` 作为权威单位、`Millimetres`/`Litres`/`CubicMetres` 作为报表单位，是对 OPEN-40 的默认落地；用户尚未确认，按 OPEN 默认执行并记录。

* `SeedFingerprint::from_u64` 是 64 位兼容路径，前 8 字节小端、其余补零；不是 256 位根种子的最终形态，R2 接 S0–S7 时要换。

## 剩余风险



* `Provenance` 目前只是类型，没有任何持久化消费者；若 R2 的接线方式改变（逐层 vs 逐值），字段可能需要调整。字段顺序已按 append-only 写，但版本 1 尚未冻结。

* `ObservedOn` 用三个整数序列化，JSON 是对象而不是 `YYYYMMDD` 数字；外部数据导入需要显式转换，不能直接塞整数。

* 水文单位只覆盖 “深度 / 面积 / 体积”，没有覆盖流量（m³/s）、功率、能量；R3 需要时再补，不在本单偷加。

## 下游编译结果

`cargo +stable check -p world-sim`：exit 0（2026-11-25），只报既有 `world-math` unused dependency 警告；新类型没有破坏 `world-sim` 的编译。没有跑 `world-sim` 的测试。

## 绑定



| 项      | 值                                                                      |
| ------ | ---------------------------------------------------------------------- |
| 记录时间   | 2026-11-25                                                             |
| 新增文件   | `crates/world-domain/src/provenance.rs`                                |
| 修改文件   | `crates/world-domain/src/units.rs`、`crates/world-domain/src/lib.rs`    |
| schema | 未改，仍为 21                                                               |
| 回滚     | 删除 `provenance.rs`，撤销 `units.rs` 六个单位与 `round_ratio`，撤销 `lib.rs` 模块与导出 |