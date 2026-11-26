# JOB-0065 — one technology ladder, declared once

| 项 | 值 |
| --- | --- |
| 状态 | completed |
| 能力 | CAP-062（科技、发明、传播、学术、编译）保持 `部分`；本 job 只消除双份声明，不新增能力 |
| 起始 HEAD | `fb8f890` |
| 回滚点 | `fb8f890` |
| 归属 | `world-domain`（新模块）+ `world-sim` / `world-gen`（改为 re-export） |

## 为什么现在做

JOB-0008 自述的欠账：科技阶梯在两个 crate 里各写了一份——`world-sim::society::TechNode`
与 `world-gen::layers::civilization::TechId`。两个 crate 互不依赖
（`docs/dependency-rules.json`），所以谁也不能引用对方，两份枚举就只能靠人保持一致。

实际它们已经漂移了：`TechNode::as_str()` 返回 `"Fire"`/`"SteamPower"`，
`TechId` 返回 `"fire"`/`"steam_power"`。**八个 rung 的拼写全不一致，序号 8/8 一致。**

更要紧的是记录在说谎：`jobs/JOB-0008-society-and-civilization/contract.md:101` 写
「app-api 物化时按 `as_str()` 对照 … 不按序号硬转换」——那段代码从未存在
（`crates/app-api/src` 里没有 `TechId` 也没有 `TechNode`）。若当年真按那段描述写，
八个 rung 会全部映射到 `None`（不是错位，是全部静默丢失）。

## 不变量（违反即回滚）

1. **只有一个声明。** `TechNode` 的变体、序号、稳定文本只允许出现在
   `crates/world-domain/src/tech.rs`。`world-sim` 与 `world-gen` 只能 `pub use`。
2. **不得引入转换函数。** 「一处转换」这个处方本身是错的：有转换就有两个类型，
   就有第二处会漂移。两处必须是**同一个类型**，不是两个可互转的类型。
3. **二进制字节不变。** 序列化用声明的 `u8` code（0..=7，两种编码都是单字节），
   不用派生 tag。生成器写出的世界字节不得因本 job 改变。
4. **可读文本以 `world-gen` 既有拼写为准**（snake_case：`"fire"` … `"spaceflight"`），
   因为那是 JOB-0008 起就写进世界文件的形式；改变它会让已存世界与已导出包无法读回。
5. **依赖边不得新增。** 单一真相必须落在双方**都已经**能到达的地方，
   而不是靠新增一条 `world-sim → world-gen` 或反向的边。
6. **不许删测试换绿。** 两份枚举原有的行为测试要么保留（对 re-export 仍然有效），
   要么被新的跨 crate 测试取代，不得静默丢弃。

## 明确的取舍

- `TechNode::as_str()` / `Display` / human-readable 反序列化从 `"Fire"` 变成 `"fire"`。
  这是**故意的**：唯一可接受的方向是旧世界的拼写，因为它已经在磁盘上。
  后果是旧 JSON 状态与旧导出包的 `world.json` 会被标 `json_mismatch`——只报告，
  不静默改写。`docs/09` 已有「旧存档、旧 seed、旧格式不兼容」的决定，本 job 落在其下。
- 科技阶梯的**内容**（八个 rung、前缀闭包、人口门槛）不在本 job 范围内，一个字都没动。

## 验收命令

```
cargo test -p world-domain --all-targets
cargo test -p world-gen --all-targets          # 含 tests/tech_single_source.rs
cargo test -p world-sim --all-targets
cargo test -p app-api --test tech_identity
cargo test --workspace --all-targets --no-fail-fast
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo fmt --all -- --check
cargo run -q -p world-golden -- --check
cargo run -q -p kernel-vectors -- --check
cargo run -q -p boundary-check -- --rules docs/dependency-rules.json
just verify
```

## 本 job 不做什么

- 不改科技阶梯的内容或门槛。
- 不给 `world-domain` 新增任何依赖。
- 不迁移已存世界（`docs/09` 的兼容性决定覆盖它）。
- 不把 OPEN-25（durable 事件归档政策）实现掉——本 job 只把那条政策写进
  `docs/09`，实现另立。
