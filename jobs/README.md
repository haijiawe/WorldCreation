# jobs/ 说明

`jobs/` 是历史批次的过程证据，不是当前设计文档。每个目录的 `verification.md` 记录当时实际跑过的命令、退出码、证据和风险；`*.txt` 是原始日志。

`jobs/` 的历史记录（`*.txt`、`*.md`、`*.json`、脚本与日志等）里的作者机器绝对路径已替换为 `%USERPROFILE%`、`<repo>`、`<legacy-repo>` 等占位符；占位符不是可直接执行的路径，命令语义以同目录 `verification.md` 的说明为准。新批次请使用相对路径或占位符，不要把本机路径写进契约。

2026-12-03 的 Git 历史压缩把 `main` 压成 5 个里程碑；本目录与 `docs/archive/` 里的旧提交号是压缩前的历史快照标识，保留作证据，新 clone 不保证能解析。当前里程碑与约定见 `docs/22-history-rewrite.md`。