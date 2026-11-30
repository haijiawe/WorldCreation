# T3 英文注释转中文——核心 crate 批次契约

| 项 | 值 |
| --- | --- |
| JOB ID | t3-comments-zh-core |
| 阶段 | 注释本地化（第 3 批，最小 crate 验证） |

## 1. 目标

把 world-domain 与 world-store 两个 crate 中的纯英文注释翻译为中文，验证批量翻译的安全性。

## 2. 范围

### 允许修改

- crates/world-domain/**/*.rs（14 个文件）
- crates/world-store/**/*.rs（16 个文件）
- jobs/t3-comments-zh-core/contract.md
- jobs/t3-comments-zh-core/verification.md

### 禁止修改

其它任何 .rs 文件；任何非注释代码行；测试断言消息。

## 3. 翻译规则

- 翻译 //、///、//! 与块注释正文；中英混杂改成全中文。
- 专有名词保留原文：crate 名、类型/函数/常量名、命令/路径、协议/格式名、学术/行业术语。
- 保留 Markdown 结构、[链接] 语法、数字、单位、公式。
- units.rs 的权威单位定义：绝不能改数字、换算关系、公式；拿不准的术语保留英文。
- 围栏代码块内的数据/公式/旧代码按 T1/T2 经验保留原文。
- # Errors/# Panics 结构标题保留。

## 4. 硬约束

1. 只改注释文本，零代码改动。
2. 不许删注释、改断言消息。
3. 每改完一个 crate 跑一次 cargo check -p <crate>。
4. 每完成一个 crate 写 verification.md 对应小节。
5. 批量改写前备份到 .tmp/，不依赖 git checkout（R9 并行改动）。

## 5. 验收

- 独立 target 目录：.tmp/t3-target；TMP/TEMP 指向可执行目录（AGENTS §4.1）。
- 命令：cargo check/test -p world-domain、cargo check/test -p world-store、cargo fmt --all --check、cargo clippy -p world-domain -p world-store --all-targets -- -D warnings。
- 不跑 just verify（与 R9 抢编译锁）。
- 证据：改前改后英文注释行数、test 结果逐条对照、三段最长注释抽样、零代码改动证明。

## 6. 限制

- 最多修改 30 个文件。
- 本 brief 第 1 次运行（上限 3 次）。
