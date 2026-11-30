# R47 文明层婚姻与继承：S7-E7 升 D2

| 项 | 值 |
| --- | --- |
| 批次 | R47 |
| 设计格 | `S7-E7`（文明层 社会/人口/健康） |
| 目标 D 级 | D1 → D2 |
| 依赖 | R27（个体层婚姻/监护/继承 v1）、R31（玩家命令闭环）、R120（`WorldRules`） |

## 1. 问题

`S7-E7` 的 `gap` 写的是「文明层的家庭制度、婚姻法、继承制度仍未建」。R27 已经有个体层的
婚姻、孤儿监护与无遗嘱继承顺序，但三个关键数字（成年年龄 18、婚配年龄差 10、每日婚配上限 16、
男女婚龄上限 59/49）和继承顺序（配偶→子女→同户→同地）全是 **Rust 常量与硬编码分支**：

- 换一个社会（早婚、一夫多妻、子女优先继承、征遗产税）只能改代码重编译；
- 没有「这条法律是谁定的、什么时候改的」的事实记录；
- 没有任何失败路径——写进去的数就是数，不合法的组合（成年 30 岁、婚龄上限 20）也无从拒绝。

本批把这一层从「作者写死的规则」提升成**世界状态里的文明法**，并给它一条玩家可用的入口。

## 2. 允许改

- `crates/world-sim/src/rules.rs`：`WorldRules` 末尾追加 `civil: CivilLaw`；
- `crates/world-sim/src/family.rs`：读 `state.rules.civil`，`heirs` 按 `inheritance_rule` 分支；
- `crates/world-sim/src/systems/aging_system.rs`：遗产税进国库；
- `crates/world-domain/src/command.rs`：新增 `set_civil_law` 载荷；
- `crates/world-sim/src/command.rs`、`change.rs`、`applier.rs`：裁决与落地；
- `crates/world-domain/src/version.rs`、`crates/world-store/src/snapshot.rs`：schema 34→35；
- `crates/app-api/src/materialise.rs`：真实 28 人初始哈希重钉；
- `tools/worldctl`：`command --kind set_civil_law --field --value`、`info` 报 `civil_law`；
- `tests/kernel-vectors/golden/kernel-vectors.txt`、`tests/population/baseline.json`：重生成/重钉；
- 文档：`docs/06`、`docs/13`、`docs/14`、`docs/15`、`docs/16`、`AGENTS.md`、`README.md`、`HANDOVER.md`。

## 3. 明确不改

- R27 的婚姻/监护/继承**语义**不变：默认值逐位等于旧常量，`heirs` 默认仍是「配偶→子女→同户→同地」第一非空层独占；
- 不新增离婚、再婚、收养、遗嘱、户主、住址、迁出；
- 不改 `Fingerprint`、RNG、tick 语义、事件编码格式、`commands.wcin` 格式；
- 不改 Studio UI（命令面板只多一个可选 kind，不新增页面）。

## 4. 设计

### 4.1 文明法

```rust
pub enum InheritanceRule { SpouseFirst = 0, ChildrenFirst = 1, EqualSplit = 2 }

pub struct CivilLaw {
    pub adult_from_years: u32,           // 18
    pub spouse_max_age_gap: u32,         // 10
    pub max_marriages_per_day: u32,      // 16
    pub marry_to_years_male: u32,        // 59
    pub marry_to_years_female: u32,      // 49
    pub inheritance_tax_bp: BasisPoints, // 0
    pub inheritance_rule: InheritanceRule, // SpouseFirst
}
```

`WorldRules` 末尾追加 `civil`（schema 34→35）。默认值**逐位**等于被取代的常量，
所以默认世界行为零变化，六臂只换 `state_hash`。

### 4.2 继承三档

- `SpouseFirst`（默认）：有效配偶独占；无配偶才给子女；再退同户；再退同地点。
- `ChildrenFirst`：子女优先；无子女才给配偶；再退同户/同地。
- `EqualSplit`：配偶与子女同层，一起平分；两者皆无才退同户/同地。

### 4.3 遗产税

`inheritance_tax_bp > 0` 时，先从遗产里扣 `purse * bp / 10000` 进国库，余额再按继承人分。
默认 0 → 零变化。守衡：死者钱包清零后的每一文都落在「继承人份额 + 国库」。

### 4.4 命令

`set_civil_law` 载荷 10 字节：`[schema u8][field u8][value i64 大端]`。
`field` 是封闭编号 0..=6（对应 4.1 的 7 个字段），`value` 由模拟侧 `CivilLaw::validate()` 校验：

| 字段 | 合法范围 |
|---|---|
| `adult_from_years` | 14..=30 |
| `spouse_max_age_gap` | 0..=40 |
| `max_marriages_per_day` | 1..=256 |
| `marry_to_years_male` | `adult_from_years`..=99 |
| `marry_to_years_female` | `adult_from_years`..=99 |
| `inheritance_tax_bp` | 0..=10000 |
| `inheritance_rule` | 0..=2 |

裁决顺序沿用 R31 的固定序列；新增拒绝码 `CIVIL_LAW_OUT_OF_RANGE`（字段或值越界）。
接受后写 `command.accepted` 与「`civil_law.changed`」两条事件（后者带旧值与新值，便于回放解释）。

### 4.5 真实入口

- `worldctl command --world-dir <d> --kind set_civil_law --field 5 --value 1000`（遗产税 10%）；
- `worldctl info` 输出 `civil_law` 七字段，验收时可直接读。

## 5. 验收

1. `cargo test -p world-domain -p world-sim -p world-store -p app-api --all-targets` 全绿；
2. 单测覆盖：载荷往返/越界拒绝、`CivilLaw::validate` 七条边界、三档继承顺序、遗产税守衡、applier 拒绝非法值；
3. 真实 28 人 seed 1 一年：`state_hash` 换新、alive/being/events/treasury 与 R46 逐位相同；
4. 真实 1000 人 seed 20261129 1,000 tick：alive/being/health 与 R46 逐位相同；
5. 两档 `replay` `first_divergence=null`；
6. 命令实测：改 `inheritance_tax_bp` 后一年，国库比默认基线多出「各笔遗产 × 税率」的量级；
7. 六臂 `just test-population` exit 0，计数不变、只换六条 hash；
8. 全量 `cargo test --workspace` exit 0；`check-generated`/`check-repo-map`/`check-boundaries` exit 0。

## 6. 回滚

`schema 35` 的世界不能回退到 34 读；回滚方式是 `git revert` 本批提交并重建世界。
不动 `Fingerprint` 与 `commands.wcin` 格式，所以旧命令日志仍可读。

## 7. 风险

- **默认零变化靠测试钉死**：`defaults_are_bit_for_bit_the_old_constants` 与六臂计数；
- **遗产税会破坏「货币总量恒定」的直觉**：钱从死者钱包进国库，仍是转账，`tests/population/tests/money.rs` 的守恒断言必须仍然成立；
- **`EqualSplit` 是新语义**：只在显式设成 2 时生效，默认世界不受影响。
