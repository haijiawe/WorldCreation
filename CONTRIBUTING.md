# 贡献指南

WorldCreation 是一个 Rust 世界模拟引擎，桌面端使用 Tauri 2 + React/TypeScript。改变行为前先读 `AGENTS.md`；它规定的批次顺序、架构红线和完成定义同样约束人类贡献者。

## 开发环境

- Rust stable（以 `rust-toolchain.toml` 为准）
- Node.js 22+ 与 pnpm
- `just`
- Python 3.12+（只改训练/工具链时需要）

Windows 上如果 `%TEMP%` 下编译出的程序无法执行，按 `AGENTS.md` §4.1 把 `TMP`/`TEMP` 指向可执行目录；这是环境规避，不是代码要求。

## 开始

```powershell
git clone <repo-url>
cd WorldCreation-main
just setup-check
just verify-fast
```

`just verify-fast` 只覆盖文档/边界/生成物检查和 `cargo check`；收口前跑 `just verify`。测试、基准或打包命令需要特定环境时，在 PR 里写明实际跑过的命令和退出码。

## 修改规则

- 先找当前 `jobs/<batch>/contract.md` 的范围边界；没有 contract 的改动先开 issue 说明目标与不做什么。
- 不跨 crate 走相对路径，不让 UI/训练脚本绕过公开 API；目录归属见 `docs/02-directory-rules.md`。
- 先补能区分正确与错误的测试，再改实现；不要改弱断言换绿灯。
- 不提交 `.tmp/`、`target/`、模型权重、证书、私钥、token 或本机绝对路径。
- 提交信息用中文或英文均可，但要说清“为什么”，不要只写“fix”。

## 许可证

本仓库以 [Apache License 2.0](LICENSE) 发布。提交贡献即表示你同意按 Apache-2.0 授权你的贡献；不要提交你无权授权的代码。