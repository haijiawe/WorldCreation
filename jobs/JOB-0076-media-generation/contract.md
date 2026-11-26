# JOB-0076 契约：图像与语音生成（CAP-096）

- 状态：completed
- 能力：CAP-096（图像/语音生成、角色立绘、场景背景、资产 URL）
- 起始 HEAD：`f3bceeb`
- 归属：`model-client`（协议层）+ `app-api`（资产与命令）+ `apps/studio`（面板）+ 宿主（IPC）

## 这个 job 要解决什么

`docs/06-feature-matrix.md` 的 CAP-096 一行代码都没有：没有生成客户端、没有资产落盘、没有 URL 方案、没有界面。
本 job 把它做成一条**能定位、能复现、失败有词**的通路，并为「世界状态里要不要存资产」给出一个明确的
否定答案。

## 必须遵守的不变量

1. **世界状态里不存 URL、不存字节、不存路径。** 资产是派生物。`WorldState` 本轮一个字段都不加，
   所以快照格式、两条金样、六臂基线都不该因为「图生成过了」而漂移。
2. **同一个请求永远落到同一个文件。** 文件名是请求摘要，不是时间戳、不是序号、不是随机 id。
   本 crate 的 `deterministic_scan` 会拒绝 `app-api` 里的墙钟调用，这个方案天生合规。
3. **路径只能从 `world_store::WorldPaths` 派生。** 自己拼 `<data_dir>/worlds/<id>/...` 会让
   `database-ownership` 边界规则失明。
4. **认格式靠魔数，不靠服务端自报的 `Content-Type`。** 服务端说什么都可能是错的，字节不会。
5. **超时按种类分开。** 图像默认 180 s、语音 60 s，都不是文本路径的 20 s：一张图比一次补全慢
   一个量级，共用一个上限只会让一边错。
6. **`ErrorCode` 十元闭集不许新增。** 新语义一律走既有码 + `details.reason`，理由词是常量，
   界面按词解释。
7. **失败不留半个文件。** 先写字节再写侧车记录；中途崩掉只会留下「有文件没记录」或「记录对不上
   文件」，两种都被 `inspect` 认成不可用。
8. **未配置就是未配置。** 没有端点/凭据时面板显示「未配置」并禁用按钮，不许用占位图或假音频
   冒充生成结果。
9. **不许为了绿而降低断言强度。** 已有的 `apps/studio` 断言一条都不能改弱；新增页面要同步外壳
   自己的页面表断言。

## 不属于本 job 的事

- 真实端点验收：本机没有图像/语音 API key，所有测试都是桩。「已配置 → 真生成成功」这条路
  只有桩证据，写在 verification 的未验证清单里。
- `worldmedia://` 协议处理器：面板只给 URL / 字节 / 摘要与「复制 URL」，**不渲染图片预览、
  不播放音频**，文案里明写这件事。要预览得另开一单注册 Tauri 的 `register_uri_scheme_protocol`。
- 世界状态里的资产引用（例如「这个角色的立绘是哪个摘要」）：按不变量 1，本轮不做。
- 生成结果的缓存淘汰与孤儿清理：旧文件不会被误用（请求变了就指向另一个名字），但也不会被删。

## 验收命令

```
cargo test -p app-api --test media
cargo test -p app-api --all-targets
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo check --manifest-path apps/studio/src-tauri/Cargo.toml --all-targets
cargo clippy --manifest-path apps/studio/src-tauri/Cargo.toml --all-targets -- -D warnings
pnpm -C apps/studio exec tsc --noEmit
pnpm -C apps/studio exec vitest run
just verify
just test-replay
just test-fault-injection
just test-population
just test-e2e
```

## 回滚点

`f3bceeb`。回滚会同时抹掉协议层、资产层、两条宿主命令与「媒体」页面；世界状态与金样不受影响
（本 job 没有碰它们）。
