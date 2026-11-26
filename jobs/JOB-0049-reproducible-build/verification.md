# JOB-0049 验收记录 — 发布件可复现（CAP-116 第一条缺口）

| 项 | 值 |
| --- | --- |
| 判定 | **completed**（本批施工完成）／能力 CAP-116 仍 **partial** |

> 判定：**completed（本批施工完成）/ 能力 CAP-116 仍 partial**。
> 起始 HEAD `eaf46b1`；本批零 Rust 源码改动，`SchemaVersion` 仍 5，系统 37、冲突集 523，
> 两条金样未重生成，人口基线未变。
> 结论一句话：**发布件现在是源码的函数**——`just test-reproducible` 实测两条腿各自两跑哈希相等，
> 且第三条腿证明第二条腿不是空转；`tauri build` 自己留在 bundle 目录的那份**仍不可复现**，
> 这一点写在门禁输出里而不是藏起来。

## 1. 文件表

| 文件 | 规模 | 性质 |
|---|---|---|
| `tests/packaging/reproducible-build.ps1` | 19,760 B / 362 行 | 新建：三条腿 + 变异腿 |
| `apps/studio/src-tauri/build.rs` | 1,568 B / 35 行（原 12 行） | 改：msvc 下下发 `/Brepro` |
| `justfile` | 9,420 B / 177 行 | 改：新增 `test-reproducible` recipe |
| `tests/packaging/README.md` | 20,013 字符（原 16,197 B） | 改：新增 `## Reproducible release artifacts` |
| `jobs/JOB-0049-reproducible-build/contract.md` | 新建 | 契约 |
| `jobs/JOB-0049-reproducible-build/verification.md` | 本文件 | 验收 |
| `jobs/JOB-0049-reproducible-build/_mutations/` | 见 §5 | 反向控制证据 |

**没有动的东西**：`crates/**`（零 Rust 源码）、`tauri.conf.json`、`tests/kernel-vectors`、
`tests/world-golden`、`tests/population/baseline.json`、`verify-installer.ps1`/`upgrade-rollback.ps1`/
`clean-machine.ps1`/`local-ci-equivalence.ps1`。

`build.rs` 的改动只有一段：

```rust
let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
if env == "msvc" {
    println!("cargo:rustc-link-arg=/Brepro");
}
```

`fn main() { tauri_build::build(); }` 原样保留。

## 2. 三条腿的判据

| 腿 | 断言 | 失败含义 |
|---|---|---|
| 1 二进制 | 删掉 exe → 构建 → 取 SHA-256，两轮相等；且两轮日志都含 `Compiling studio-host` 与 ``Finished `release` profile`` | 链接不确定；或比对的是缓存产物（退 2） |
| 2 安装包 | exe mtime 归一化到 epoch `1700000000` → `makensis` 两轮 → 哈希相等；且产物是 PE、≥1 MiB、含 `NullsoftInst` | 打包不确定；或「两个空文件也相等」 |
| 3 机制控制 | **同字节**、mtime 加 1 小时 → 必须得到**不同**安装包 | leg 2 变成同义反复（NSIS 不再嵌入 mtime） |
| 变异 | 删掉 `build.rs` 里那行 → leg 1 必须红（leg 2/3 仍绿） | 门禁抓不到它声称要抓的东西 |

`-SkipMechanism` 可以跳过 leg 3，跳过时输出 `mechanism=skipped`——**跳过不等于通过**。

## 3. 行为证据

### 3.1 两次构建只差 20 字节，且五处全部可解释

同一棵树连构建两次（`_mutations/` 外的临时证据，逐字节 diff）：

- `studio-host.exe`：两次都是 **15,361,536 B**，`cmp` 报 **20 字节**不同，落在 5 段——
  偏移 `256`、`12719108`、`12719136`、`12719164` 各 1 字节，写入同一值 `0x6afe359e` → `0x6afe35e0`
  （差 `0x42` = **66 秒** = 两次构建间隔，即 Unix 时间戳 `1795044766` → `1795044832`）；
  偏移 `12720720` 是 **16 字节**整块变化 `3abac8a86e24ca4b9948988a170ecc14` → `3c0233d6aef03646a635b77a6eb472e5`。
- 安装包：4,287,411 → 4,288,562 B（差 **1,151 B**）。

PE 解析（`e_lfanew = 0xF8`、6 节、可选头 240 B）把这些偏移钉到结构上：

| 偏移 | 结构 |
|---|---|
| `256 = 0x100` | COFF `TimeDateStamp`（`e_lfanew 0xF8` → PE 签名 `0xF8`、`Machine 0xFC`、`TimeDateStamp 0x100`） |
| `12719108 / 12719136 / 12719164` | `.rdata+0x185804/0x185820/0x18583c`，三条 28 字节 `IMAGE_DEBUG_DIRECTORY`（Type 2 `CODEVIEW`、12 `MISC`、13 `ILTCG`），各抄同一枚时间戳。上下文 `000000009e35fe6a0000000002000000280000004c2ec2004c1ac200000000` |
| `12720720` | `.rdata+0x185e50`：CodeView `RSDS` 记录的 16 字节 PDB GUID，紧跟 `01000000`（age）与 `studio_host.pdb`；上下文含 `MSEdgeWebView.Loader`…`RSDS:...n$.K.H..........studio_host.pdb` |

**结论**：只有**一个**时间源（COFF 时间戳），GUID 是它的内容哈希，其余三处是它的拷贝。
所以修法不是「去撒时间的地方逐个抹」，而是让链接器一开始就写确定性时间戳。

### 3.2 安装包把 20 字节放大成 1.2 kB 的原因

- `installer.nsi:13` 是 `SetCompressor /SOLID "lzma"`：整包**一条压缩流**。
- 全文只有一条真 `File` 指令：`:683 File "${MAINBINARYSRCPATH}"`（另两条 WebView2 路径为空，不生效）。
- 文件属性表（含被嵌 exe 的 mtime）在流靠前位置 → 那里一变，后面约 4.2 MB 全部重压。
- 实测放大后面貌：`tauri build` 自己那份 C 4,288,811 → D 4,288,987 B，逐字节 diff **4,215,041 字节 / 16,454 段**不同，首差 `0xce18`。

**这才是历史证据里「同源三次 3,888,165 / 3,888,490 / 3,888,692 B」的真因**，不是「构建系统随机」。

### 3.3 修法一：`/Brepro` 让二进制逐字节相同

| 阶段 | 结果 |
|---|---|
| 加 `/Brepro` 前 A vs B | 20 字节不同 |
| 加 `/Brepro` 后 C vs D | **逐字节相同** `07F7816D062DB52A39F636F11F933962A9BD35837B8007432571E085A7AA122E` |
| D 的构建日志 | `Compiling studio-host v0.1.0` + ``Finished `release` profile [optimized] target(s) in 18.42s`` |

日志被显式核对，因为「两次都命中缓存所以相同」是最容易骗过门禁的假绿。

### 3.4 修法二：makensis 必须喂归一化 mtime（含四次否证）

| 实验 | 结果 |
|---|---|
| 同一 nsi + 同一 exe（mtime 不动）连跑两次 | `2B8310FDF47008D80899E30946AD9CB2832EF2E237A49F6B6ED8B5CC5AE8C7DA` 两次相同，4,289,584 B → **makensis 给定相同输入是确定的** |
| 只改 exe mtime（内容不动）：`07:00` | 4,291,347 B |
| 同上：`08:30` | 4,289,174 B |
| 同上：epoch1 | 4,290,559 B |
| 同上：epoch2 | 4,290,502 B → **四个不同哈希：mtime 进了包** |
| `SOURCE_DATE_EPOCH=1700000000` + 两次 makensis | **两次不同哈希** → NSIS 3.13 **不认**这个变量 |
| exe mtime 设为 `2023-11-14T22:13:20Z` + 中间完整重跑一次 `tauri build` | r1 与 r2 **逐字节相同** `41667864B7DEB18BD95067E893283A2ADB9765FEC5A6B5CC9C84DC4EAD6BFAE4`、**4,291,417 B** |

`SOURCE_DATE_EPOCH` 那条是这一批最容易搞错的地方：它是通用惯例，但在这里**实测无效**，
所以门禁里没有用它，而是显式 `(Get-Item $hostExe).LastWriteTimeUtc = $SourceEpoch`。

### 3.5 可复现的那个包是真安装包

`pwsh -File tests/packaging/verify-installer.ps1 -SkipBuild -InstallerPath .tmp\repro\r2.exe` → 

```
PACKAGING: PASS size=4291417 sha256=41667864…
```

即：PE 镜像、≥1 MiB、`NullsoftInst` 标记、版本资源 ProductName/FileVersion 全对。
**可复现的产物不是一个「为了相等而退化」的东西。**

### 3.6 门禁自己的输出

```
== leg 1 — host executable ==
   build 1 elapsed: 25s
   build 1 host:              15,361,536 B  sha256 07F7816D…
   build 1 recompiled:        yes (log line "Compiling studio-host")
   build 2 elapsed: 28.9s
   build 2 host:              15,361,536 B  sha256 07F7816D…
   bundler's own installer (NOT reproducible by design, see README): 4,289,130 B  sha256 72285A37…
== leg 2 — installer (normalised mtime) ==
   run a installer:           4,291,417 B  sha256 41667864…
   run b installer:           4,291,417 B  sha256 41667864…
   ok: the reproducible artifact is a real NSIS installer (PE, ≥1 MiB, NullsoftInst) [MZ=True, NullsoftInst=True]
== leg 3 — mechanism control (same bytes, different mtime) ==
   other-stamp installer:     4,289,781 B  sha256 36B78159…
PACKAGING: PASS host_sha256=07F7816D… installer_sha256=41667864… size=4291417 mechanism=confirmed mutation=none
```

`just test-reproducible`（即 recipe 入口，不只是直接跑脚本）实测 **exit 0**，输出同一行 PASS。

### 3.7 「bundler 自己那份不可复现」是实测结论，不是免责声明

同一次运行里 `tauri build` 自己留下的安装包是 4,289,130 B / `72285A37…`，与可复现那条腿的
4,291,417 B / `41667864…` **不同**。原因清楚：bundler 把刚链接出来的 exe 直接交给 `makensis`，
mtime 是「此刻」，中间没有钩子可插。发布必须走 `-Emit`，否则拿到的仍是不可复现的那份。

## 4. 变异与反向控制

本批零 Rust 源码改动，所以没有传统意义上的 6+ 条源码变异。取而代之的是**三条腿各自的反向控制**
加**一条代码变异**，共 4 条，每条都有「红在哪一条断言上」的证据。

| # | 控制 | 期望 | 实测 |
|---|---|---|---|
| C1 | leg 1 比对缓存产物（删掉 exe 前先不构建） | 退 2，理由为「比对缓存产物证明不了任何事」 | **施工中真实发生**（见 §5） |
| C2 | leg 2 产物为空 / 非安装包 | leg 2 红 | 由 `MZ` + ≥1 MiB + `NullsoftInst` 三条断言覆盖 |
| C3 | leg 3 用同 mtime | leg 3 红（说明 leg 2 空转） | 由 leg 3 本身承担 |
| M1 | `-Mutation no-brepro`：删掉 `cargo:rustc-link-arg=/Brepro` 那行 | **exit 1**，只红 leg 1，leg 2/3 仍绿 | **实测 exit 1**：leg 1 `55E69FF39E7ADF458D775A20A57AD206CCC75EBD942BFDD2A924146BC00CE21C` vs `B1AC929C67AC54A1D8DFDD3E4D4A8B585CCDAFD5B0FDE9C9C0F46F1D7B8AE8B7`；leg 2/3 PASS；`mutation restored: build.rs byte-identical: True` |

`build.rs` 还原核对：变异前 `8240E1AB909F29781BAC81FDD7C50440F23136548BCC29B0C5B83E1CA96E9268`，
变异后同一哈希（`finally` 无条件还原）。

**leg 2/3 在变异下仍绿是正确行为**，不是漏抓：它们与 `/Brepro` 无关，正是「三条腿独立」的证据。
一条腿红、另两条绿，比「三条一起红」信息量大得多。

## 5. 施工中门禁自己救了一次（值得记住的教训）

第一版门禁从 `$build.StdOut` 里找 `Compiling studio-host`，于是合法地退 2：

```
PACKAGING: FAIL exit=2 build 1 did not recompile studio-host, so comparing artifacts would prove nothing
```

原因：**cargo 的进度输出走 stderr**（`Compiling studio-host` / ``Finished `release` profile``），
而 **vite 的前端构建输出走 stdout**（`dist/assets/index-*.js`）；`Invoke-PackagingStep` 把两路分开存。
修法是把两个日志都读进来再匹配。

这正好验证了不变量 2 的价值：如果当初写的是「比对现成产物」，这一批会以**假的** PASS 结束。

## 6. 与前序 job 的关系

- **CAP-116 的既有三条门禁**（`verify-installer.ps1` / `upgrade-rollback.ps1` / `clean-machine.ps1`）
  一个字没改，本批是**新增第四条**，不是替换。
- `_mutations/` 里用的是同一套 `$SourceEpochSeconds` 归一化，所以可复现包可以交给
  `verify-installer.ps1 -SkipBuild` 复核——两条门禁**交叉验证**而不是各说各话。
- JOB-0048 的教训（「接线臂判据必须是身份不是量级」）在本批的等价物是：
  **判据必须是「两跑哈希相等」这个身份，而不是「日志里没报错」**。

## 7. 门禁（本批实测）

全部在 `eaf46b1` + 本批工作树上实测（`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-main`）。

| 门禁 | 结果 |
|---|---|
| `just test-reproducible` | **exit 0**，`PACKAGING: PASS … mechanism=confirmed`（见 §3.6） |
| `pwsh -File tests/packaging/reproducible-build.ps1 -Mutation no-brepro` | **exit 1**，只红 leg 1（见 §4） |
| `cargo test -p world-sim --all-targets --no-fail-fast` | **30 target / 917 passed / 0 failed / 0 ignored**（与 JOB-0048 基线**完全一致**——本批零 Rust 改动，这正是预期） |
| `cargo clippy -p world-sim --all-targets --all-features -- -D warnings` | 0 |
| `cargo fmt -p world-sim -- --check` | 0 |
| `cargo run -q -p kernel-vectors -- --check` | `OK … (3418 bytes, 44 vectors)`，**未重生成** |
| `cargo run -q -p world-golden -- --check` | `matches the generator (234 vectors, 33 archetype/seed worlds)`，**未重生成** |
| `cargo test -p worldctl --test golden` | 4 passed |
| `just verify` | **exit 0**：`setup-check: OK`、`boundary-check: OK modules=26 packages=23 dependency_edges=50 files_scanned=551 violations=0`、`check-generated: OK`、`check-assets: OK`；Rust 侧 **171 target / 3115 passed / 0 failed / 8 ignored**；studio 侧 `apps/studio` **332 passed (22 files)** 与契约生成器 **27 passed** |
| `just test-replay` | exit 0（16 + 4 passed） |
| `just test-fault-injection` | exit 0，`result=PASS windows=3/3 repeats=1` |
| `just test-e2e` | **首跑 exit 4**（见下），`just test-e2e-rebuild` 后 **exit 0 / `freshness=ok`** |
| `just test-population` | exit 0（8 + 3 passed），四臂**逐字节未变**：`trade_off` 706/18/312 `adbbce2f`、`trade_on` 874/65/191 `609b04c3`、`movement_on` 865/46/181 `7038fb91`、`world_live` 962/9/47 `eb099949` |

### 7.1 `test-e2e` 的 stale 不是本批造成的 bug，而是一条**跨门禁耦合**（新发现）

首跑原文：

```
E2E SMOKE: FAIL exit=4 reason=stale-artifact stale_by=56.5m
  binary_mtime=2026-11-18 23:18:08Z
  newest_input=apps/studio/dist/index.html newest_input_mtime=2026-11-19 00:14:36Z
```

`newest_input` 不是 `build.rs`，而是 **`apps/studio/dist/index.html`**——因为
`just test-reproducible` 每轮都会跑 `tauri build`，而 `tauri build` 的
`beforeBuildCommand` 是 `pnpm build`，它会重写 `apps/studio/dist/**`。于是：

> **跑过可复现门禁之后，`test-e2e` 必然 stale。** 这不是缺陷，是两条门禁共享同一个前端产物目录的
> 直接后果；`test-e2e-rebuild` 是既有的、文档化的修复路径（`freshness: OK - the binary is 23.1s
> newer than the newest input`）。

写进验收记录是因为它会持续发生：任何人在发布前先跑可复现门禁、再跑 e2e，都会看到 exit 4，
而正确的反应是 rebuild，不是去查 `build.rs`。

## 8. 偏差（记录，不辩解）

1. **没有做代码签名**（CAP-116 缺口③）。本机没有证书，且引入证书属于安全敏感决定，需用户明确授权。
2. **没有做自动更新服务器**（缺口④）。无 git remote，无部署端点。
3. **没有做便携包**（缺口⑤）。它与「可复现」是两个独立主张，本批选了更强的那条。
4. **没有做真实旧二进制回滚**（缺口①②）。仓库里不存在版本更窄的二进制，造一个是伪造证据。
5. **没有上 CI**。本仓库无 git remote，`local-ci-equivalence.ps1` 只在本机模拟；因此这份证据
   **无法由远端复现**，只能由任何人克隆后 `just test-reproducible` 重跑。
6. **`tauri build` 自己那份仍不可复现**，本批没有去改 Tauri bundler（那要 fork 上游），
   而是把可复现路径移到 `-Emit`。
7. **`/Brepro` 只在 msvc 下发**。非 msvc 目标上本门禁会红——那是**正确**的，因为它确实不成立。

## 9. 未验证

1. **跨机器可复现**。所有证据来自同一台机器、同一个工具链版本（`link.exe` 随 VS 更新而变）。
   跨机器的字节相等需要容器或固定工具链镜像，本机没有 docker。
2. **跨 rustc / Tauri 版本**。升级工具链后哈希必然变（这正是可复现的定义），门禁只断言
   「同一输入两跑相等」，不断言跨版本相等。
3. **`-Emit` 产物在干净机上的安装**。`verify-installer.ps1 -SkipBuild` 复核了产物结构，
   但没有在干净机装它；干净机安装由 `clean-machine.ps1` 覆盖另一份产物。
4. **leg 3 在极慢机器上的稳定性**。mtime 加 1 小时是粗粒度对抗输入，没做时间旅行或跨时区测试。
5. **NSIS 版本变化后的行为**。当前 makensis 3.13；若未来版本开始支持 `SOURCE_DATE_EPOCH`，
   归一化那段仍有效但不再是唯一手段，leg 3 会告诉你情况变了。

## 10. 结论

「安装包字节不可复现」这条登记了多个批次、被三次不同构建尺寸记录过的缺口，**现在关闭**：
发布件是源码的函数，且这一点由一条带反向控制的门禁**每次重新证明**，而不是由一段散文声明。

剩下五条缺口（签名、更新服务器、便携包、真实旧二进制回滚、真实版本差升级）一条未动，
它们各自需要本机没有的东西（证书、服务器、旧二进制），因此 CAP-116 的判定仍是 **partial**。
把这六条缺口写成「一条已关、五条待办」比写成「部分交付」有价值得多——**缺口不是均质的**。

## 11. 提交

- 提交：5a6408f
- 规模：**12 files changed, 966 insertions(+), 6 deletions(-)**
- 绑定：本文件在 `5a6408f` 之后以一个只改这两行的提交绑定，故仓库里读到的
  提交号就是施工提交本身。
