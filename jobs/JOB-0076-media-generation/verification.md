# JOB-0076 验收记录：图像与语音生成（CAP-096）

- 判定：**completed**（能力 CAP-096 由「零代码」升为「部分」——真实端点未验收，见 §5）
- 落地提交：`5032ba6`
- 规模：24 个文件，+6,546 / −6
- 起始 HEAD：`f3bceeb`

## 1. 文件

| 文件 | 字节 | 说明 |
| --- | ---: | --- |
| `crates/model-client/src/media/mod.rs` | 15,575 | `MediaPort` trait、`MediaKind`、`MediaRequest`/`ImageOptions`/`SpeechOptions`、`MediaAsset`、超时常量（图 180 s / 语音 60 s / 上限 600 s） |
| `crates/model-client/src/media/wire.rs` | 23,243 | 纯函数：请求→JSON、回包 JSON→字节、字节→媒体类型（魔数嗅探） |
| `crates/model-client/src/media/openai.rs` | 19,915 | socket 半边：`deadline` + `tokio::select!` 取消、状态码分类 |
| `crates/model-client/src/media/config.rs` | 14,954 | 凭据与端点，只从环境变量读，`Debug` 一律 `<redacted>` |
| `crates/model-client/src/media/error.rs` | 10,112 | `MediaError`，含 `REASON_NOT_CONFIGURED` |
| `crates/model-client/tests/media_transport.rs` | 21,105 | 传输层测试 |
| `crates/app-api/src/media/asset.rs` | 24,342 | `MediaPaths`（`worldmedia://` URL、摘要文件名、侧车记录、`inspect` 四态），9 条单测 |
| `crates/app-api/src/media/mod.rs` | 23,125 | DTO（`MediaAssetDto`/`MediaStatusDto`/`MediaGenerateRequest`）、八个 reason 常量、`media_status`、`generate_media`，`block_on` 桥接 |
| `crates/app-api/tests/media.rs` | 13,797 | 10 条集成测试 |
| `apps/studio/src/media/client.ts` | 23,254 | `invoke` 封装 + 把 `ErrorCode`/`details.reason` 解释成人话 |
| `apps/studio/src/media/MediaPanel.tsx` | 16,117 | 图像与语音两块、未配置时的禁用态、结果显示 |
| `apps/studio/src/media/media.css` | 3,308 | 面板样式（令牌取自 `theme/tokens.css`，不自己定义 `:root`） |
| `apps/studio/src/media/MediaPanel.test.tsx` | 15,346 | 面板测试 |
| `crates/app-api/src/lib.rs` | 4,281 | `pub mod media;` + re-export |
| `apps/studio/src-tauri/src/lib.rs` | 149,133 | 命令数 doc `Twenty-eight`→`Thirty`、`media_status`、`media_generate`、`generate_handler!`、钉住清单 |
| `apps/studio/src/App.tsx` | 30,272 | `StudioPage` 加 `'media'`、`ICON_MEDIA`、`MediaRoute`、`PAGES` 一行、`mediaClient` 接缝 |
| `apps/studio/src/App.test.tsx` | 24,249 | 外壳页面表断言同步 |

## 2. 行为证据

### 2.1 同一个请求只花一次钱

`a_second_identical_request_is_served_from_disk`：同一个 `MediaRequest` 连做两次，桩端口的调用计数
`sport.calls() == 1`——第二次从磁盘命中，没有第二次请求。这条是「文件名是请求摘要」的直接后果，
也是不重复计费的唯一保证。

### 2.2 失败不留半个文件

`a_failed_generation_leaves_no_half_file_and_no_record`：端口返回错误后，媒体目录下既没有产物文件
也没有侧车记录。落地顺序是「先写字节再写记录」，崩在中间只会留下两种都能被 `inspect` 认成不可用
的状态，不会把半个文件当好图。

`a_damaged_asset_is_generated_again_instead_of_being_reused`：产物字节被改坏后，`inspect` 返回的是
`Mismatched` 而不是 `Fresh`，于是重新生成而不是复用坏文件。

### 2.3 未配置用的是一句共享的话

`an_unconfigured_endpoint_uses_the_shared_reason_word`：断言 `app-api` 侧的
`REASON_MEDIA_NOT_CONFIGURED` 与 `model_client` 的 `REASON_NOT_CONFIGURED` **字面量相等**——两侧
不能各起一个名字，否则界面按词解释时会漏掉一种。

`the_status_command_reports_an_unconfigured_endpoint`：`media_status` 在无凭据时直接给出未配置，
面板因此在用户点之前就知道该禁用按钮，而不是让人点了才失败。

### 2.4 URL 不含绝对路径

`the_url_never_contains_an_absolute_path`：`worldmedia://<world>/<kind>/<digest>.<ext>` 三段都是
可复现的标识，没有盘符也没有用户目录。这条同时保证「同一份世界换台机器，URL 不变」。

`the_asset_lands_under_the_world_directory`：产物落在 `WorldPaths` 派生的目录下，不是某个临时目录，
也不是 `app-api` 自己拼的路径（后者会让 `database-ownership` 规则失明）。

### 2.5 失败有词，且重试判定两侧一致

`a_timeout_maps_to_backpressure_with_its_own_reason`：超时映射为 `Backpressure` +
`details.reason = "media_generation_timeout"`。选 `Backpressure` 而不是 `INTERNAL` 的理由是
`ErrorCode::is_retryable()` 对 `Backpressure` 为真，而 `MediaError::Timeout::is_retryable()` 也为真
——两侧对「值得重试」的判断一致；超时是负载信号，不是调用方参数错。

`an_oversized_payload_is_refused_before_anything_is_written`：回包超过上限时在写盘之前就拒，磁盘上
不留任何东西。

### 2.6 大整数不进 JSON 数字

`the_dto_reports_bytes_as_a_decimal_string`：`bytes` 按十进制字符串传。JS 的 `number` 超过 2^53 就
不精确，产物字节数迟早会撞上这个边界（一张 4K 图加音频包很容易过 P级），所以不赌。

## 3. 集成

- **宿主**：新增 `media_status` 与 `media_generate` 两条命令（命令总数 28 → 30）。doc 计数原先写
  `Twenty-eight`（不是任务里以为的 `Twenty-seven`——旧统计过时），现已改为 `Thirty`。
- **界面**：左栏新增「媒体」一项，页面表由 `PAGES` 驱动，与既有页面同构。
- **桥接**：`MediaPort::generate` 是 `async fn`，而 `app-api` 是同步 crate（tokio 只开了
  `rt`/`sync`/`time`，没有 `net`）。`media/mod.rs` 用私有 `block_on`（`new_current_thread` +
  `enable_all`）桥接，与 `crates/app-api/src/ai/runtime.rs` 同构，不新增长驻 runtime、不新增依赖。
  超时与取消由端口自己负责（`openai.rs` 内的 `deadline` + `tokio::select!`），`app-api` 只做映射。

## 4. 门禁

| 命令 | exit | 关键读数 |
| --- | ---: | --- |
| `cargo fmt --all -- --check` | 0 | 首跑 1：三份新文件没有格式化（`asset.rs` 7 处、`media/mod.rs` 8 处、`tests/media.rs` 4 处折行差异），`cargo fmt --all` 后 0 |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | 0 | 首跑 101：`crates/app-api/src/media/mod.rs` 的 `collapsible_if`，改 let-chain 后 0 |
| `cargo test --workspace --all-targets --no-fail-fast` | 0 | 197 个 `test result: ok` 行，0 failed |
| `cargo test --manifest-path apps/studio/src-tauri/Cargo.toml` | 0 | 41 passed（含钉住命令清单那条） |
| `just verify` | 0 | `boundary-check` 0 违规、`kernel-vectors` 3418 B / 44 向量、`world-golden` 234 向量 / 33 世界（**两条金样均未重生成**）、contracts 27、`apps/studio` 56 文件 / 779 测试、Python 689 passed |
| `just test-replay` | 0 | 4 passed |
| `just test-fault-injection` | 0 | 三个窗口全过 |
| `just test-population` | 0 | 六臂全绿——媒体通路没有碰世界状态（不变量 1 的直接后果） |
| `just test-e2e-rebuild` → `just test-e2e` | 0 | `E2E SMOKE: PASS ready_in=0.44s freshness=ok`；首跑 freshness 门禁判 stale 是**门禁在做它该做的事**，rebuild 后 13.7 s 新于最新输入 |
| `pnpm -C apps/studio exec tsc --noEmit` | 0 | — |
| `pnpm -C apps/studio exec vitest run` | 0 | **56 文件 / 779 测试**（基线 55 / 759：+1 文件 +20 测试） |
| `cargo test -p app-api --test media` | 0 | 10 passed |

## 5. 偏差（一条不省）

1. **任务书写的命令数已过时。** 任务说「`Twenty-seven` → `Twenty-eight`」，实际文件里已经是
   `Twenty-eight` 且 `generate_handler!` 恰好 28 条；本单元加两条命令后是 30 条，doc 写 `Thirty`。
2. **多了一条 `media_status` 命令**（契约只要求 `media_generate`）。理由：面板必须在用户点击之前
   就知道端点没配，否则做不到「显示未配置而不是装作能生成」。先例是 `ai_status`。
3. **宿主 `media_generate` 只有 7 个参数，刻意不暴露 `timeout_ms`。** 8 个参数会触发
   `clippy::too_many_arguments` 被 `-D warnings` 拦下。`wire.timeout_ms` 恒为 `None` → 走种类默认
   （图像 180 s / 语音 60 s）。Rust 侧的 `MediaGenerateRequest` 仍然接受该字段，只是宿主壳没暴露。
4. **`generate_media` 比契约里「形如」的签名多一个 `correlation_id`。** `ApiError` 必须带
   correlation_id，与本 crate 的 `growth_export` 等入口惯例一致。
5. **`App.test.tsx` 的页面表断言改了。** 加页面必须同步外壳自己的 `PAGES`/`nav-*` 钉住断言，否则
   测试会红在「页面表与实现不一致」这条上。其余页面的断言一条未动。
6. **首跑 clippy 报 `collapsible_if`**（`crates/app-api/src/media/mod.rs`），改成 let-chain 后 exit 0；
   仓库已有同写法先例（`crates/app-api/src/catalog.rs`、`crates/app-api/src/projection.rs`）。
7. **没有真实端点调用。** 本机没有图像/语音 API key，所有测试都是桩。因此「未配置 → 禁用」是有实测
   的，「已配置 → 真实生成成功」只有桩证据。
8. **`worldmedia://` 没有注册 Tauri 协议处理器。** 面板只给 URL / 字节 / 摘要与「复制 URL」，不渲染
   图片预览、不播放音频，文案里明写这件事，不假装能预览。

## 6. 未验证

1. 真实图像端点（OpenAI images 兼容）与真实语音端点（audio/speech 兼容）的往返：无凭据。
2. 真实大图的耗时与 `DEFAULT_IMAGE_TIMEOUT_MS = 180_000` 是否足够：只有桩，没有排队场景。
3. `worldmedia://` 协议处理器：未实现，所以预览/播放未验证。
4. 产物在换机器后的可寻址性：URL 是纯函数，但只在同一台机器上验证过。
5. 并发两次同一请求（两个线程同时打到同一个摘要）：`write` 是「先写字节再写记录」，同一路径并发
   写可能互相踩；没有并发测试。当前调用方是单线程命令队列，所以风险未被触发。
6. 孤儿产物的清理：按契约不做，所以没有测试。

## 7. 与前序 job 的关系

- 与 JOB-0075 的关系：那个 job 只给「读」开了通路（`world_layer_view` 等），**唯一的写命令**是
  `advance_world`。本 job 加了两条会**写磁盘**的命令（`media_generate` 落产物文件），但没有一条
  会写世界状态——这是刻意的，也是不变量 1 的作用。
- 与 JOB-0063（成长日志导出）的关系：同一族「派生物落盘、世界状态只留摘要」的做法，那条用的是
  `growth/journal.jsonl` + `names.json`，这条用的是 `artifacts/media/`。
- 与 `docs/09-open-decisions.md` 的关系：本 job 没有新增待决问题；「世界状态里要不要记资产摘要」
  按不变量 1 明确为「不记」，如需反向决定应另开单并说明代价（快照格式与两条金样会漂移）。

## 8. 结论

CAP-096 从「一条代码都没有」变成「协议层 + 资产层 + 两条宿主命令 + 一个界面」的完整链路，且失败
路径与未配置路径都有测试。**能力保持 `部分`**：真实端点未验收、预览未实现，这两条是环境与范围
限制，不是遗漏。

诚实记录一处与「能生成」有关的边界：本 job 交付的是**通路**，不是**产物质量**。生成出来的图好看
不好看、语音像不像人，本 job 一个字都没管，也没有能力管。
