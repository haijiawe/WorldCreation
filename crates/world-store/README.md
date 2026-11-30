# `world-store` — 快照容器、payload 编码与持久化写入协议

本 crate 只负责一件事：把一个已经序列化好的世界状态 payload 变成**可验证、原子落盘**的快照文件，并能把它读回来。

它**不**知道世界 schema（那是 `world-domain` 的事），**不**写 SQLite（提交指针属于状态写入方），**不**做调度，**不**依赖 `world-domain`。

```rust
use world_store::{read_snapshot, write_snapshot, Codec, SnapshotError};

# fn run() -> Result<(), SnapshotError> {
let path = std::path::Path::new("snapshots/world.wcsnap");

// 1) 调用方用自己的 codec 把状态编码成 payload（真实代码里是 world-domain 的值）
let payload: Vec<u8> = Codec::DEFAULT.serialize(&my_world_state).expect("encode");

// 2) 容器负责文件头、hash、原子写
let commit = write_snapshot(path, &payload, 1, Codec::DEFAULT)?;
assert_eq!(commit.schema_version, 1);

// 3) 读回来时 hash / length / 版本都已校验
let snapshot = read_snapshot(path)?;
assert_eq!(snapshot.content_hash(), commit.content_hash);
# Ok(())
# }
```

---

## 1. 文件格式（`docs/10` §2.3）

固定 55 字节文件头，之后是 payload。所有整数**小端、定宽**，因此任何平台上的字节布局完全一致。

| 偏移 | 长度 | 字段 | 说明 |
|---:|---:|---|---|
| 0 | 8 | `magic` | `WCSNAP\0\0` |
| 8 | 2 | `format_version` | `u16`，当前为 `1` |
| 10 | 1 | `codec` | `u8` payload 编码器 tag（`1`=postcard，`2`=bincode） |
| 11 | 4 | `schema_version` | `u32`，payload 的 schema 版本 |
| 15 | 32 | `payload_hash` | `blake3(未压缩 payload)` |
| 47 | 8 | `payload_len` | `u64`，未压缩 payload 字节数 |
| 55 | n | `compressed_payload` | v1 不做压缩，见 §7 |

两条内容身份规则（`docs/05` §9.2）：

* `payload_hash` **只**覆盖未压缩 payload。压缩后字节永远不参与内容身份，所以换压缩算法不会改变快照身份。
* 读完 payload 必须重算 hash 并比对 `payload_len`。不符 → `Corrupt`/`LengthMismatch`，**不修**，由调用方回到上一代已验证提交。

---

## 2. 公开 API

```rust
pub fn write_snapshot(
    path: impl AsRef<Path>, payload: &[u8], schema_version: u32, codec: Codec,
) -> Result<SnapshotCommit, SnapshotError>;

pub fn read_snapshot(path: impl AsRef<Path>) -> Result<Snapshot, SnapshotError>;
pub fn read_snapshot_with_schemas(
    path: impl AsRef<Path>, supported_schema_versions: &[u32],
) -> Result<Snapshot, SnapshotError>;
```

| 类型 | 用途 |
|---|---|
| `Snapshot` | 已校验的快照：`header()`、`payload()`、`codec()`、`schema_version()`、`content_hash()`、`payload_hash_hex()`、`decode_typed::<T>()`、`encode_file()`、`Snapshot::decode_file(&[u8])`、`Snapshot::inspect_header(&[u8])` |
| `SnapshotCommit` | 写入成功后真正落盘的内容身份：`path`、`format_version`、`codec`、`schema_version`、`content_hash`、`payload_len`、`file_len`、`content_hash_hex()` |
| `SnapshotHeader` | 55 字节头的解码结果，`encode()`/`decode()`/`require_codec()` |
| `Codec` | `Postcard`（=1，`DEFAULT`）、`Bincode`（=2，debug only）、`tag()`、`from_tag()`、`serialize()`/`deserialize()` |
| `PayloadCodec` | codec 抽象；`PostcardCodec`/`BincodeCodec` 两个真实实现 |
| `F32Bits`/`F64Bits` | 只装 IEEE-754 bits 的浮点，拒绝 NaN/∞，规范化 `-0.0` |
| `SUPPORTED_SCHEMA_VERSIONS` | 当前 `&[31]`（`snapshot.rs:95`，与 `SchemaVersion::CURRENT` 同源）；写入也按它校验 |
| `SnapshotError` | 见 §6 |
| `synthetic::*` | 仅用于测量与测试的合成世界状态聚合，不是领域 schema |

`SnapshotCommit` 的意义：调用方不需要再读一遍文件就知道自己写了什么，可以直接把 `content_hash`/`schema_version` 交给 SQLite 指针事务。

---

## 3. 冻结的编码器：postcard（snapshot v1）

**决定：`Codec::DEFAULT = Postcard`。** 未选中的 `bincode` 以真实实现保留，仅用于 debug/测量路径（`Codec::is_debug_only()`）。

### 3.1 测量方法

* 命令：`cargo bench -p world-store`（bench profile 与 release 同级优化；debug 测的是没有内联的 rustc，不算数）。
* 目标位置：`benches/snapshot_bench.rs`，**不在 `src/`**。它是唯一的 wall-clock（`Instant::now()`）读者，因为确定性红线禁止在 `world-*` 的 `src/`/`tests/` 里读时钟；bench 目标不链接进库、也不在提交路径上，所以放这里既能测量又不违反规则。
* 采样：**连跑 3 次独立进程**。体积在 3 次运行中逐字节相同；耗时在 1.5–2.3× 之间波动（见 §3.2 说明），所以报告区间而不是单次中位数。
* 数据：`world_store::synthetic::AggregateBatch` —— 按世界状态聚合的**形状**构造的确定性载荷（世界头、整数日历、LOD 区域、being 的 needs/traits/记忆、creature、带 tag 的事件日志、排序 `Vec` 索引、RNG 状态、`[u8;32]` 投影 hash），带 varint 友好小整数、字符串、`Option`、enum tag、定长数组、嵌套结构体与浮点位；用本地 SplitMix64 填充，无运行时熵。
* 协议：每个 (场景, codec) 先做一次 round-trip 断言（**不能 round-trip 的 codec 再快也不算数**）→ 3 次预热 → 计时 15 次（1 MiB 场景）/ 7 次（64 MiB 场景）→ 取中位数 p50；解码复用同一个编码缓冲区，测的是解析而不是重新分配。
* 包体大小由 postcard 编码确定，所以两种 codec 测的是**同一个值**，只有编码器不同。

环境（实测机器）：

| 项 | 值 |
|---|---|
| CPU | Intel Core i5-14600KF |
| 内存 | 32 GiB |
| OS | Windows 11（NT 10.0.26300.0，x86_64） |
| rustc / cargo | 1.96.0 |
| 依赖解析结果 | `postcard 1.1.3`、`bincode 2.0.1`、`blake3 1.8.7`、`serde 1.0.229` |

### 3.2 实测结果（连跑 3 次独立进程，报区间）

测试机同时在跑其他 crate 的编译/测试（本仓库多个 agent 并行工作），CPU 争用让**耗时波动 1.5–2.3×**；因此报 3 次运行的区间，而不是挑一次最好看的数字。体积不受争用影响，3 次运行逐字节相同。

| 场景 | 实例数 | codec | payload | encode p50（3 次区间） | decode p50（3 次区间） |
|---|---:|---|---:|---|---|
| small(1 KiB) → 目标 1 MiB | 1176 | **postcard (v1)** | 1.01 MiB | 1.77–3.25 ms | 1.82–3.40 ms |
| small(1 KiB) → 目标 1 MiB | 1176 | bincode (debug) | 1.06 MiB | 2.15–3.25 ms | 2.37–4.24 ms |
| large(1 MiB) → 目标 1 MiB | 1 | **postcard (v1)** | 788.37 KiB | 1.13–2.31 ms | 1.19–2.15 ms |
| large(1 MiB) → 目标 1 MiB | 1 | bincode (debug) | 880.56 KiB | 1.56–2.20 ms | 1.58–2.37 ms |
| large(1 MiB) → 目标 64 MiB | 84 | **postcard (v1)** | 66.59 MiB | 132.8–208.1 ms | 148.4–162.9 ms |
| large(1 MiB) → 目标 64 MiB | 84 | bincode (debug) | 75.20 MiB | 145.8–194.9 ms | 140.1–215.5 ms |

折算吞吐大致在 300–570 MiB/s（encode）与 250–560 MiB/s（decode）区间内，两个 codec 互相重叠。

体积比（bincode / postcard，>1 表示 bincode 更大）：

| 场景 | 比值 |
|---|---:|
| small → 1 MiB | 1.057× |
| large → 1 MiB | 1.117× |
| large → 64 MiB | 1.129× |

以上是 3 次运行的全部区间，未做归一化或取整加工。如实说明：

* **耗时在这台共享机器上不能作为定案依据。** 3 次运行里，64 MiB 场景的胜负**来回翻转**：其中一次 postcard encode 132.8 ms / decode 148.4 ms（胜），另一次 bincode encode 145.8 ms / decode 140.1 ms（decode 胜）；更早一次同样代码的 release 运行给出 postcard 139.6 / 119.4 ms 对 bincode 176.8 / 207.7 ms。区间完全重叠，差异小于噪声。
* **体积是确定且稳定的。** 3 次运行、两种 codec 的 payload 字节数完全相同（1.01/1.06 MiB、788.37/880.56 KiB、66.59/75.20 MiB），所以体积比可以直接当事实用。
* "large → 目标 1 MiB" 实际 788 KiB：该场景只有 1 个 ~1 MiB 实例，实例粒度决定无法正好命中 1 MiB；报的是实测字节数，不是目标值。
* 结论：v1 的选择依据是**体积 + 上游可维护性 + 配置面**（见 §3.3），不是耗时。要拿到可信的绝对耗时（以及 `docs/10` §1 的保存窗口），需要在**空闲机器**上用 `cargo bench` 重测；本 job 没有空闲机器，故列为未验证。

### 3.3 为什么是 postcard

1. **体积**：三个场景一致更小（小 5.7%–12.9%），且体积是**确定性事实**，不受机器负载影响。快照按代保留，体积直接换成磁盘占用与读回 I/O。
2. **耗时中性**：本机实测两者区间重叠、胜负翻转（§3.2），没有可信证据表明 bincode 更快；在没有可信优势时，选体积更小的一方。
3. **上游状况**：`bincode` 已停止开发。registry 里最新的 `3.0.0` 是**墓碑版本**——`src/lib.rs` 只有一行 `compile_error!("https://xkcd.com/2347/");`，README 明说最终发布"只包含这个 README 和一个只有编译错误的 lib.rs"，并推荐 postcard/wincode/rkyv；它连 `serde` feature 都不存在。因此实际能用的最新版是 `2.0.1`，本 crate 用 `=2.0.1` 精确钉住，并把字节布局锁进 golden 测试。
4. **配置面更小**：postcard 的布局由 schema + 版本决定；bincode 需要显式 `Configuration`（本 crate 钉 `standard()` = 小端 + varint + 无上限），多一个可能被误改的旋钮。

### 3.4 为什么保留落选者

`bincode` 不是摆设：它是测量基线，也是 debug 路径——当怀疑某个 payload 的字节异常来自 postcard 编码时，可用同一份值用另一个真实编码器交叉验证；`codec.rs` 与 `tests/` 里两个 codec 都跑 round-trip、确定性、golden 字节与尾随字节拒绝。代价是保留一个已停止维护的依赖，所以它：只出现在 `world-store`、被钉到精确版本、从不写进提交路径（`is_debug_only()`），并且没有 `derive` 等多余 feature。

---

## 4. 字节级确定性（`docs/10` §2.2 逐条对应）

| 规则 | 本 crate 怎么保证 |
|---|---|
| 1. 结构体按声明顺序编码；禁止直接序列化 `HashMap`/`HashSet` | 编码顺序完全由 serde 的声明顺序决定；本 crate 自己的类型全部按声明顺序、无重排。索引用排序后的 `Vec`（`Indexes` 就是 `Vec<(u32,u32)>`，按 key 排序），`synthetic` 里也没有 `HashMap`。golden 测试 `postcard_byte_layout_is_explicit_and_locked` 断言 `first|Option tag|Option tag|value|enum tag` 的确切字节 |
| 2. 枚举 tag 宽度、整数 varint 规则显式声明，不依赖实现默认值 | 枚举 tag 由声明顺序决定，golden 测试锁定（`Small::Two → 2`）；postcard 的版本被钉到 `=1.1.3`，其"整数即 varint"的规则写进本文件，并由 golden 字节测试锁住——升级 postcard 若改变布局会直接亮红灯。**浮点不依赖 varint**：`F32Bits`/`F64Bits` 存成 `[u8;4]`/`[u8;8]`，两种 codec 都写出定宽 4/8 字节（`bits_are_encoded_as_fixed_width_little_endian_bytes` 对两个 codec 都断言）。这同时消除了"浮点 bit 走 varint 反而变长"的问题（实测 u32 bit 走 varint 要 5 字节、u64 要 9 字节） |
| 3. `f32`/`f64` 只用 `to_bits()` 编码，禁止十进制文本往返 | 唯一入口是 `F32Bits::from_f32`/`F64Bits::from_f64`（内部 `to_bits()`）。NaN/∞ 被拒绝；`-0.0` 规范化为 `+0.0`，否则数值相等而字节不同会产生两个合法的内容身份 |
| 4. `Option` 用显式 tag，不用"缺省即默认" | serde 的 `Option` 在两种 codec 下都是显式 tag（`0x00` None / `0x01` Some），golden 测试逐字节锁定 |
| 5. 文件头版本与 payload 内 `schema_version` 分开，两者都要校验 | `format_version` 在文件头（未知 → `VersionUnsupported{FormatVersion}`），`schema_version` 也在文件头并被独立校验（未知 → `VersionUnsupported{SchemaVersion}`）；`synthetic::WorldSnapshotV1` 里还冗余带了一份 `schema_version`，用于发现"用错 `T` 解码" |

另外两条隐含要求也满足：**不使用 `serde_json`**（本 crate 不是依赖），**不使用自描述格式**（MessagePack/CBOR 未引入）。

---

## 5. 版本与迁移

* `format_version`：容器布局。当前 `1`；未知值 → `VersionUnsupported`，不猜。
* `schema_version`：payload 布局。当前 `SUPPORTED_SCHEMA_VERSIONS = &[31]`。读未知版本 → `VersionUnsupported`；**写未知版本也被拒绝**——写一个自己读不回来的 schema 是 bug，应该迁移后再写。
* 迁移缝：`read_snapshot_with_schemas(path, &[old, ...])` 显式给出一组可接受版本，供迁移器读旧文件；hash/length 校验与正常读完全一致。
* `N → N+1` 的义务（`docs/10` §2.4）：迁移必须有往返测试——旧快照 → 新格式 → 关键字段等价，且迁移后 hash 稳定。本 job 只冻结 v1 并提供缝；**还没有 v1→v2 迁移器，因此该往返测试本 job 无法提供**（见 §7）。

`format_version`/`codec` tag/`schema_version` 都是**不可逆边界**：不能由单个 job 私下改数字或复用编号。

---

## 6. 错误分类

```rust
pub enum SnapshotError {
    Io(IoFailure),                                              // operation/path/kind/raw_os_error/retryable
    Corrupt { field: Field, detail: String },                    // magic/截断/hash 不符/payload 解不开
    VersionUnsupported { field: Field, found: u64, supported: Vec<u64> },
    LengthMismatch { field: Field, expected: u64, found: u64 },
    CodecMismatch { field: Field, found: u8, expected: Option<u8> },
}
```

* `Display` 一律点名出问题的字段（`magic`/`format_version`/`codec`/`schema_version`/`payload_hash`/`payload_len`/`payload`/`file`），日志与测试不必解析结构。
* `IoFailure` 在**构造时**就完成重试分类，避免调用方与写入方对"该不该重试"各说一套：
  * 可重试：`Interrupted`/`WouldBlock`/`TimedOut`；Windows `ERROR_SHARING_VIOLATION(32)`/`ERROR_LOCK_VIOLATION(33)`；unix `EBUSY(16)`/`ETXTBSY(26)`/`EAGAIN(11)`。
  * 不可重试：`ERROR_ACCESS_DENIED(5)` —— 只读/ACL 保护的目标每次都会失败，重试只是延迟报告。
* `SnapshotError::is_retryable()` 只对 `Io` 为真；损坏与版本不符永远不可重试。
* 长度语义（区分"截断"与"头在说谎"）：
  * 文件短于 55 字节 → `Corrupt{File, "truncated header …"}`；
  * body 短于 `payload_len` → `Corrupt{File, "file truncated …"}`；
  * body 长于 `payload_len` → `LengthMismatch{PayloadLen, expected, found}`。

---

## 7. 写入协议与 Windows 行为（`docs/10` §2.3、§7）

`write_snapshot` 的步骤，顺序即安全性：

1. 内存里编码容器（文件头由 payload 推导）；
2. 在**目标同目录**创建唯一临时文件（`.<name>.tmp-<pid>-<n>`，同一卷，替换才是 rename 而不是复制）；
3. 写入 → `flush` → `sync_all`（内容先持久化，再让任何指针指向它）；
4. **重新打开并完整校验临时文件**（magic、版本、长度、hash）——读不回来的文件绝不允许成为提交快照；
5. 原子替换目标：`std::fs::rename`，对可重试失败做有界重试（6 次尝试，5/10/20/40/80 ms 退避，单次上限 200 ms），不可重试失败立即返回分类错误；
6. 再次读回目标并校验 hash，返回 `SnapshotCommit`。

**绝不先删除上一代。** 上一代一直是提交文件，直到第 5 步成功；第 1–4 步任何失败只损失临时文件（错误路径会尽力清理），第 5 步失败同时清理临时文件并保持上一代字节不变。因此"保存失败"永远不会等于"最后一个好快照没了"。

测试覆盖：可重试失败两次后成功（尝试次数 == 3）、重试耗尽返回 `is_retryable() == true` 且目标未被创建、不可重试失败后旧文件字节完全一致且无临时文件残留、真实只读目标文件（Windows `ERROR_ACCESS_DENIED`）失败后旧代仍可读。

### 平台偏差（必须知道）

* **用的是 `MoveFileExW` 回退路径，不是 `ReplaceFileW` 主路径。** `std::fs::rename` 在 Windows 上是 `MoveFileExW + MOVEFILE_REPLACE_EXISTING`，即 `docs/10` §7 允许的 fallback。主路径 `ReplaceFileW` 需要 `windows-sys` 与 `unsafe`，而本 crate 有 `#![forbid(unsafe_code)]`。后果：`ReplaceFileW` 提供的 ACL/属性保留与更强的原子性保证不由本实现提供，只靠"先写临时文件 + fsync + 重新校验 + rename"这套协议保证内容安全。若要升到主路径，需要显式决定放开 `unsafe` 或引入安全封装。
* 目标被别的进程以不共享方式打开时，rename 可能返回 32/33 并被重试；本次没有用真实占用文件的进程验证这条路径，只用注入错误验证了重试逻辑（**未验证**）。

---

## 8. 已知未验证 / 明确偏差

| 项 | 状态 |
|---|---|
| 空闲机器上的绝对耗时与保存窗口 | **未验证**。本机与其他 agent 的编译/测试并行，耗时波动 1.5–2.3×（§3.2）；要校准 `docs/10` §1 的保存窗口需在空闲机器上重跑 `cargo bench` |
| 1 GB 级 payload 的实际保存行为 | **未验证**。本 job 最大只测到 ~66 MiB（encode 0.13–0.21 s）。`docs/10` §1 的 0.3–0.8 s 估算对 1 GB 未在本机校准；1 GB 还涉及内存峰值与 Defender 停顿 |
| Windows Defender 对大写入的停顿 | **未验证**。docs/10 §7 提到的暂停没有在本机复现或度量 |
| `ReplaceFileW` 主路径 | 未实现（见 §7 平台偏差），只有 fallback |
| 压缩 | v1 **不做压缩**：文件头只有一个 `codec` 字节，压缩算法需要独立的 tag；本 job 契约不含压缩，payload 原样落盘。因为 `payload_hash` 只覆盖未压缩字节，以后加压缩不改内容身份 |
| 同场景 JSON vs 二进制基准 | **未测**。`docs/05` §9.2 把 JSON 对比列为 JOB-0002 出口项之一，但 `serde_json` 被禁止进入提交路径且本 crate 不依赖它；JSON 基线需在 `world-domain`/导出侧测 |
| 跨平台 hash 一致 CI | **未验证**。本机只有 Windows x86_64；布局是定宽小端 + 定宽浮点字节，理论上与端序无关，但没有在 Linux/macOS 跑过 |
| `N → N+1` 迁移往返 | 未实现（只有 `read_snapshot_with_schemas` 缝），因为尚无 v2 |
| 真实"目标文件被占用"的 rename 重试 | 只用注入错误测过逻辑，未用真实占用进程验证 |

---

## 9. 运行检查

```powershell
$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-k4'

cargo fmt -p world-store -- --check
cargo clippy -p world-store --all-targets -- -D warnings
cargo test -p world-store
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json

# 基准（dev-only 测量目标，不在 src/：它是唯一读 wall clock 的地方）
cargo bench -p world-store
```

`benches/snapshot_bench.rs` 是 `[[bench]]` + `harness = false` 的独立目标，不链接进 `world-store` 库，也不在提交路径上。放在 `benches/` 而不是 `src/bin/` 是必须的：确定性红线禁止 `world-*` 的 `src/`/`tests/` 里出现 `Instant::now()`，而测量需要一个单调时钟。

测试清单（`cargo test -p world-store`）：

* 单元测试 46 个：`error`（4）、`header`（8）、`codec`（9）、`bits`（5）、`snapshot`（11）、`synthetic`（6）、crate 根（2）。
* doc test 1 个。
* 集成测试 17 个（`tests/snapshot_container.rs`，只走公开 API、真实文件）：文件头往返与逐字段偏移、hash 篡改→`Corrupt` 且不修复、截断→`Corrupt` 不 panic、声明长度偏短→`LengthMismatch`、未知 schema→`VersionUnsupported`、显式 schema 列表、未知 codec tag→`CodecMismatch`、空 payload、write-read-write 字节一致、两次编码一致（两个 codec）、typed payload 往返、只读目标替换失败后旧代可读且无临时文件残留（`cfg(windows)`，Windows 的 `ERROR_ACCESS_DENIED` 语义）、覆盖写原子可读、缺目录/缺文件→分类 `Io`、`DEFAULT` 冻结断言。