# JOB-0065 — verification

| 判定 | completed（双份声明已消除，门禁全绿） |
| --- | --- |
| 起始 HEAD | `fb8f890` |
| 落地提交 | ``d837fd7`` |
| 规模 | 20 个文件，+738 / −225 |

## 1. 改了什么

### 1.1 新文件

| 文件 | 字节 | 行 | 内容 |
| --- | ---: | ---: | --- |
| `crates/world-domain/src/tech.rs` | 6,550 | 165 | 唯一定义：`closed_enum!` 的 `TechNode`，八个 rung，`Fire = 0` … `Spaceflight = 7`，稳定文本 `"fire"` … `"spaceflight"`；`ALL`、`COUNT`、`ordinal`、`code`、`as_str`、`as_lower_str`、`from_code`、`parse`、`prerequisites()`（=`&ALL[..ordinal]`，前缀闭包）、`next()` |
| `crates/world-gen/tests/tech_single_source.rs` | 6,192 | 171 | 6 条测试：两个名字是同一类型、八个拼写、序号连续、前缀闭包、生成器写出的字节、私有副本不得出现 |
| `crates/app-api/tests/tech_identity.rs` | 3,286 | 69 | 3 条测试（`app-api` 是唯一同时看得见两个名字的 crate） |

### 1.2 改为 re-export

| 文件 | 改前 | 改后 | 说明 |
| --- | ---: | ---: | --- |
| `crates/world-sim/src/society.rs` | 27,986 B | **26,006 B** | 删掉私有 `enum TechNode` 及其 8 个 `impl` 块，改为 `pub use world_domain::TechNode;` |
| `crates/world-gen/src/layers/civilization.rs` | 22,196 B | **21,907 B** | 删掉私有 `enum TechId`，改为 `pub use world_domain::tech::TechNode as TechId;` |
| `crates/world-domain/src/lib.rs` | 5,916 B | **5,996 B** | `pub mod tech;` |

### 1.3 只改了一个词或一个数字的文件

| 文件 | 改前 → 改后 | 原因 |
| --- | ---: | --- |
| `crates/world-sim/src/applier.rs` | 42,813 → 42,810 | `DiscoverTech` 的校验改用共享类型 |
| `crates/world-sim/src/military/mod.rs` | 12,677 → 12,732 | 同上 |
| `crates/world-sim/src/systems/civilization_stage_system.rs` | 9,616 → 9,617 | 同上 |
| `crates/world-sim/src/systems/technology_system.rs` | 11,742 → 11,743 | 同上 |
| `crates/world-sim/tests/industry.rs` | 19,645 → 19,637 | 测试里的名字改动 |
| `crates/world-sim/tests/society.rs` | 23,488 → 23,489 | 同上 |

## 2. 为什么放在 `world-domain`

这是靠依赖规则推出来的，不是偏好：`docs/dependency-rules.json` 里
`world-sim` 不得依赖 `world-gen`，`world-gen` 不得依赖 `world-sim`。
`world-domain` 是唯一双方都已经能到达、且 `allowed_dependencies = []`、
`io_free: true` 的 crate。放在这里，单一真相不需要新增任何一条依赖边。

`cargo run -p boundary-check -- --rules docs/dependency-rules.json` 实测
`modules=26 packages=23 dependency_edges=50 violations=0` —— **边数没变**。

## 3. 字节稳定性

二进制编码用声明的 `u8` code（0..=7 两种格式都是单字节），所以
`world-golden -- --check` 与 `kernel-vectors -- --check` 都**不需要重生成**：

```
world-golden: ok (234 vectors, 33 archetype/seed worlds)
kernel-vectors: OK (3418 bytes, 44 vectors)
```

生成器写出的可读文本也没变，因为选定的规范拼写就是 `world-gen` 从 JOB-0008 起
一直在写的那一套（snake_case）。

## 4. 三条破坏性实验（证明这些 test 真的能失败）

| # | 施加的破坏 | 结果 |
| --- | --- | --- |
| A | `tech.rs` 的 `ALL` 数组里加第九个 rung | `error[E0308]: mismatched types … expected an array with a size of 9, found one with a size of 8` |
| B | 把 `"fire"` 改名成 `"flame"` | `world-domain` 与 `world-gen` 共三条测试红。**注意 `world-golden -- --check` 仍然 ok** —— 金样哈希的是 postcard 字节，对文本改名是盲的，这正是「金样不能代替文本契约测试」的实例 |
| C | 在 `world-sim` 里私有地再声明一份 | `error[E0308]: expected TechNode, found TechId` |

三条都当场还原；还原后门禁全绿。

## 5. 门禁

```
cargo test -p world-domain --all-targets        82 lib + 5 contract 全绿
cargo test -p world-gen --all-targets           全绿，含 tech_single_source: 6 passed
cargo test -p world-sim --all-targets           649 passed + 30 个集成套件
cargo test -p app-api --test tech_identity      3 passed
cargo test --workspace --all-targets --no-fail-fast   EXIT=0，183 个 "test result: ok" 行，0 失败
cargo clippy --workspace --all-targets --all-features -- -D warnings   0
cargo fmt --all -- --check                      0
cargo run -q -p world-golden -- --check         (234 vectors, 33 worlds)
cargo run -q -p kernel-vectors -- --check       (3418 bytes, 44 vectors)
cargo run -q -p boundary-check                   dependency_edges=50 violations=0
just verify                                     exit 0
```

## 6. 偏差

1. **规范拼写取 snake_case 而非 PascalCase**：取的是磁盘上已有的那一套。
   代价是 `Display` 输出变了，旧 JSON 会被标 `json_mismatch`（只报告）。
2. **没有写转换函数**：任务描述里写的是「单一真相 + 一处转换」，
   实现改成「同一个类型、零转换」。理由是转换函数本身就是第二处会漂移的地方。
3. **`app-api` 多了一个测试文件**：它原本不参与科技类型，
   但它是唯一同时看得见两个名字的 crate，跨 crate 同一性只能在这里断言。
4. **`docs/09` 同时落了 OPEN-25**（durable 事件归档政策）：它与本 job 无关，
   但那条政策是下一件工作的前置，写在这里是为了不丢；实现另立 job。

## 7. 未验证

- 没有用真实旧存档验证 `json_mismatch` 的报告路径（本机没有 JOB-0065 之前的用户存档）。
- 没有验证 `world-gen` 生成的世界在**旧二进制**上读取的行为（旧二进制不存在）。
- `TechNode` 的排序/哈希性质在 `BTreeSet` 之外的容器里没有额外覆盖。

## 8. 结论

两个 crate 的科技阶梯现在是同一个类型，八个拼写与序号不可能再不一致；
依赖边没有增加，生成器字节没有移动，两条金样没有重生成。
`jobs/JOB-0008-society-and-civilization/contract.md` 里那段描述一段从未存在过的
转换代码的话，已在同一批里改成事实。
