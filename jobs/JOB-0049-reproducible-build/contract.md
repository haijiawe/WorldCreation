# JOB-0049 — 发布件可复现（CAP-116 六条缺口里的第一条）

> 状态：`completed`（**本批施工已完成**，能力判定仍 **partial**）。CAP-116 有六条登记缺口，
> 本批只关掉其中**一条**，而这条是唯一能在「无签名证书、无更新服务器、无 git remote（CI 从未真跑）」
> 这三重限制下**真取证**的一条：安装包字节不可复现。

## 身份

| 项 | 值 |
|---|---|
| Job | JOB-0049 |
| 能力 | CAP-116（安装、便携包、升级、回滚）——本批只动「可复现」 |
| Owner | 主理人（lead，亲手施工） |
| 起始 HEAD | `eaf46b1`（JOB-0048 收口） |
| schema 影响 | **无**。`SchemaVersion` 仍 5 |
| 注册表影响 | **无**。系统 37、冲突集 523 不变（打包不是系统） |

## Owned paths（本次只动这些）

- `apps/studio/src-tauri/build.rs`（35 行；加 msvc 分支下发 `/Brepro`）
- `tests/packaging/reproducible-build.ps1`（新建，362 行，三条腿 + 变异腿）
- `tests/packaging/README.md`（新增 `## Reproducible release artifacts` 一节）
- `justfile`（新增 `test-reproducible` recipe）
- `jobs/JOB-0049-reproducible-build/**`

## Forbidden paths（本次没有写）

- `tests/packaging/verify-installer.ps1`、`upgrade-rollback.ps1`、`clean-machine.ps1`、
  `local-ci-equivalence.ps1`：本批不重写既有门禁，只新增一条。
- `apps/studio/src-tauri/tauri.conf.json`：版本号与 bundle 配置一个字都没动。
- `crates/**`：**零 Rust 源码改动**。`build.rs` 是构建脚本，不进 `world-sim`。
- `tests/kernel-vectors`、`tests/world-golden`：未重生成（`WorldState` 布局没动）。

## 五条不可违反的不变量

1. **只断言哈希相等，不断言某个特定哈希**。门禁的判据是「两跑相同」，不是「等于 `07F7816D…`」——
   后者会在任何一次无关的代码改动后变成假红。
2. **不许比对缓存产物**。两轮构建前都删掉 `studio-host.exe`，并且断言日志里同时出现
   `Compiling studio-host` 与 ``Finished `release` profile``，否则退 2 并写明「比对缓存产物证明不了任何事」。
   这条在施工中**真的救过一次**（见 verification §5）。
3. **产物必须被证明是真的**。leg 2 除哈希相等外还要断言 `MZ` 头、≥1 MiB、含 `NullsoftInst`，
   否则「两个空文件也相等」会通过。
4. **leg 2 不许空转**。leg 3 拿**同样的字节**换一个 mtime 重打包，必须得到**不同**的安装包；
   如果哪天 NSIS 不再嵌入 mtime，leg 3 会红，而不是 leg 2 悄悄变成同义反复。
5. **变异腿必须只红该红的那条**。`-Mutation no-brepro` 删掉 `build.rs` 里那行之后，leg 1 必须红、
   leg 2/3 必须仍绿（它们与 `/Brepro` 无关），`finally` 必须把 `build.rs` 还原成逐字节相同。

## 为什么选这一条缺口

CAP-116 登记了六条缺口：①回滚腿是模拟的 ②升级是声明的版本差 ③无代码签名 ④无自动更新服务器
⑤便携包未做 ⑥安装包字节不可复现。

③ 需要证书（本机没有，且有安全敏感性）；④ 需要服务器（本仓库没有 git remote，也没有可部署的更新端点）；
① 需要仓库里存在一个**版本更窄的旧二进制**（没有）；② 同 ①。⑤ 可以真做，但它证明的是「解开能跑」，
与「同一份源码产出同一份字节」相比是更弱的主张。**⑥ 可以用「同一输入两次输出相同」钉死**，且它是
发布链的根问题——不能复现就意味着「我测的这个包」和「用户装的那个包」之间没有可验证的等式。

## 根因（不是一个含糊的「构建不稳定」）

两次构建的 `studio-host.exe` **同尺寸、只差 20 字节**，落在五处：

| 偏移 | 字节数 | 是什么 |
|---|---|---|
| `0x100` | 4 | COFF `TimeDateStamp`，`link.exe` 写入当前时钟 |
| `.rdata+0x185804/0x185820/0x18583c` | 各 4 | 三条 `IMAGE_DEBUG_DIRECTORY`（Type 2 `CODEVIEW`、12 `MISC`、13 `ILTCG`）抄同一枚时间戳 |
| `.rdata+0x185e50` | 16 | CodeView `RSDS` 的 PDB GUID，是**含那枚时间戳的内容哈希** |

所以不是「构建系统到处撒时间」，而是**一个时间戳进了一个 GUID**。修法是在 msvc 下让链接器用
确定性时间戳（`/Brepro`），而不是去改源码里的任何常量。

安装包侧的放大：`installer.nsi:13` 的 `SetCompressor /SOLID "lzma"` 把整包压成**一条流**，
文件属性表（含被嵌 exe 的 mtime）在流靠前的位置，那里一变，后面约 4.2 MB 全部重压。
20 字节就这么变成 1,151 字节——这正是历史证据里「同源三次 3,888,165 / 3,888,490 / 3,888,692 B」
的真因。

## 冻结项

- 归一化时间戳 `$SourceEpochSeconds = 1700000000`（`2023-11-14T22:13:20Z`）。
- `/Brepro` **只在 `CARGO_CFG_TARGET_ENV == "msvc"` 时下发**：别的工具链不认这个开关。
- `just test-reproducible` 的退出码沿用打包门禁的既有约定（0 通过 / 1 断言失败 / 2 用法或前置 /
  3 环境不可用 / 4 构建失败）。
- 该 recipe **故意不进 `just verify`**：~2.5 min、要 NSIS 缓存、要能跑完整 Tauri 构建。
- `SchemaVersion` 5；系统 37；冲突集 523；两条金样未重生成；人口基线未变。

## 验收命令（全部必须 exit 0）

```
just test-reproducible
pwsh -NoProfile -File tests/packaging/reproducible-build.ps1 -Mutation no-brepro   # 必须 exit 1，且只红 leg 1
cargo test -p world-sim --all-targets --no-fail-fast
cargo clippy -p world-sim --all-targets --all-features -- -D warnings
cargo fmt -p world-sim -- --check
cargo run -q -p kernel-vectors -- --check
cargo run -q -p world-golden -- --check
cargo test -p worldctl --test golden
just verify
just test-replay
just test-fault-injection
just test-e2e
```

## 变异要求

打包门禁自身带变异腿（`-Mutation no-brepro`）。本批没有第二个可变异对象——**零 Rust 源码改动**，
所以没有传统意义上的 6+ 条变异；取而代之的是三条腿的反向控制 + 一条代码变异，共 4 条，且每条都
有「红在哪一条断言上」的证据（verification §4）。

**注意**：`just test-reproducible -Mutation no-brepro` **不是合法用法**——`just` 会把 `-Mutation`
当成 recipe 名并报 `justfile does not contain recipe '-Mutation'`（实测 exit 1）。变异腿必须直接
调 `pwsh -File tests/packaging/reproducible-build.ps1 -Mutation no-brepro`。

## 回滚点

`eaf46b1`（JOB-0048 收口）。回滚只需删掉 `tests/packaging/reproducible-build.ps1`、`justfile` 里的
`test-reproducible` recipe 与 `build.rs` 里的 msvc 分支——`build.rs` 回到 `fn main() { tauri_build::build(); }`。