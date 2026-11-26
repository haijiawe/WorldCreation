# model-probe

一台机器、一档硬件、一条通道上，**单 proposal 的 P50 / P95 到底是多少** —— 用测量回答，而不是用猜测。

`model-probe` 是一个无头基准工具：它按生产路径（`model-client` 的 `ModelPort`，不是自己写的 HTTP）发送 N 个提案请求，记录每个请求的 `latency_ms` / `usage` / `finish_reason`，算出分位数，然后把 docs/10 §5 的 **P5** 判成**分档**结论，而不是一个数字。

它存在的第二个理由：P5 是 `P95 ≤ 2000 ms`，但 "这台机器" 不是一台机器。§8 实测 CPU-only 的 `llama-server`（`-ngl 0`，llama-3.2-1b-instruct-q8_0，45 prompt + 16 completion）单次 **2138 ms**，已经超预算；而云端端点通常只有零头。用一个布尔值表达，必然对其中一档撒谎。所以每次运行同时给出 `p5_cpu_ok` 与 `p5_cloud_ok`，并说明**这次测的是哪一档**、哪一档**没测**。

## 快速开始

```powershell
# 本地 llama-server（默认 provider）
cargo run -p model-probe -- run `
  --base-url http://127.0.0.1:18080 `
  --model llama-3.2-1b-instruct-q8_0 `
  --requests 100

# 云端（需要环境变量里的密钥）
$env:WORLDCREATION_MODEL_API_KEY = '...'
cargo run -p model-probe -- run `
  --base-url https://api.anthropic.com `
  --model claude-sonnet-4-5 `
  --provider anthropic `
  --requests 100 --json --out .tmp/probe/cloud

# 或交给脚本（找不到 workspace 根的问题它已经处理）
./tools/dev/model-probe/run-probe.ps1 -BaseUrl http://127.0.0.1:18080 `
  -Model llama-3.2-1b-instruct-q8_0 -Requests 100 -Out .tmp/probe/cpu
```

## 用法

```
model-probe run --base-url <url> --model <id>
                [--provider llama|anthropic]
                [--requests N]          # 默认 30
                [--concurrency N]       # 默认 1
                [--timeout-ms N]        # 默认 20000（见下方「扩展项」）
                [--out <dir>]           # 写 report.json + report.txt
                [--json]                # stdout 只打一行 JSON
model-probe --help | -h | help
```

| 选项 | 默认 | 含义 |
| --- | --- | --- |
| `--base-url` | 必填 | 端点。允许带 userinfo（`http://user:pass@host:port`），但**报告里只出现剥掉 userinfo 的形式** |
| `--model` | 必填 | 模型 id，原样进入 `ModelRequest.model` |
| `--provider` | `llama` | `llama` = 本地/自托管 OpenAI 兼容端点（**local 档**）；`anthropic` = 托管 Messages API（**cloud 档**） |
| `--requests` | `30` | 样本数，`1..=100000` |
| `--concurrency` | `1` | 同时在途的请求数，会被静默 clamp 到 `--requests` |
| `--timeout-ms` | `20000` | 单请求 deadline，作为端口的 deadline cap 施加 |
| `--out` | 无 | 目录；写 `report.json` 与 `report.txt`（目录不存在会创建） |
| `--json` | 关 | stdout 打一行紧凑 JSON；`--out` 的产物两种格式都写 |

### 退出码（契约 §4.9 冻结）

| 码 | 含义 |
| --- | --- |
| `0` | 完成了测量，且没有请求失败 |
| `1` | 完成了测量，但至少一个请求失败（**报告照常输出** —— 通道有病时更需要它） |
| `2` | 什么都没测：用法错误，或环境不可用（无密钥、`--out` 不可写、runtime 起不来） |

`--help` 是**结果**不是诊断，所以走 **stdout** + 退出码 0（与 `tools/dev/worldctl` 把 usage 打到 stderr 的做法不同，那是有意为之：本工具的 stdout 是给人/脚本读的结果流）。所有错误走 stderr，带 `model-probe: ` 前缀，stdout 保持安静。

## 输出

### JSON（`--json` 或 `report.json`）

```jsonc
{
  "tool": "model-probe",
  "schema_version": 1,
  "provider": "llama",
  "p5_tier": "local",
  "base_url": "http://127.0.0.1:18080",   // userinfo 已剥掉
  "model": "llama-3.2-1b-instruct-q8_0",
  "generated_at_tick": null,               // 没有 world tick，就是 null
  "requests": 100,
  "concurrency": 1,
  "warmup_requests": 0,
  "timeout_ms": 20000,
  "api_key_present": false,                // 只报存在性，绝不报密钥本身
  "percentile_method": "nearest_rank",
  "health": { "ready": true, "detail": "...", "model_id": "...", "context_tokens": 8192 },
  "summary": {
    "sent_count": 100, "sample_count": 100, "failure_count": 0,
    "p50_ms": 1870, "p95_ms": 2138, "min_ms": 1699, "max_ms": 2401,
    "empty_completion_count": 0, "http_error_count": 0
  },
  "p5_threshold_ms": 2000,
  "p5_cpu_ok": false,
  "p5_cloud_ok": false,
  "p5_cpu_measured": true,
  "p5_cloud_measured": false,
  "p5_sample_sufficient": true,
  "p5_required_samples": 100,
  "p5_verdict": "CPU 档不满足 P5（P95 2138 ms > 2000 ms），需分档：…",
  "p5": { /* 同上，分组一份，便于人读 */ },
  "requests_detail": [
    {
      "index": 1, "request_id": "probe-0001", "latency_ms": 1870,
      "usage": { "prompt_tokens": 45, "completion_tokens": 16 },
      "finish_reason": "stop", "text_bytes": 18, "empty_completion": false,
      "error": null
    }
  ]
}
```

`p5_*` 既扁平也分组是刻意的：脚本 `grep p5_cpu_ok`，人读 `p5` 对象。

### 人类可读（默认，或 `report.txt`）

```
model-probe report
provider=llama tier=local model=llama-3.2-1b-instruct-q8_0
base_url=http://127.0.0.1:18080
generated_at_tick=null (no world tick; the clock is only used to time requests)
run: requests=100 concurrency=1 warmup_requests=0 timeout_ms=20000 api_key_present=false
health: ready=true detail=... model_id=... context_tokens=8192
summary: sent=100 samples=100 failures=0 http_errors=0 empty_completions=0
latency_ms: p50=1870 p95=2138 min=1699 max=2401 (method=nearest_rank samples=100)
p5: threshold_ms=2000 tier=local cpu_ok=false cloud_ok=false cpu_measured=true ...
p5_verdict: CPU 档不满足 P5（P95 2138 ms > 2000 ms），需分档：...
request: index=1 request_id=probe-0001 latency_ms=1870 usage_prompt=45 ...
```

两种渲染来自同一个 `Report` 结构体，因此**不可能在数字上打架**；`--json` 与人类可读模式的 `sample_count` / `failure_count` / `p5_verdict` 完全一致（并有 process 级测试守着这一点）。

## P5 为什么必须分档

docs/10 §5 的 P5 行：默认 GGUF 8GB VRAM 可载、上下文 ≤8k、**单 proposal P95 ≤ 2 s**、样本量 **≥100 次调用**。

- `provider=llama` → **local 档**（CPU/自托管；§8 实测 2138 ms，**不满足**）
- `provider=anthropic` → **cloud 档**（托管）

判定规则（`src/report.rs`）：

```
samples  = sample_count >= 100          // docs/10 §5 的样本量下限
passes   = p95_ms <= 2000 && empty_completion_count == 0 && sample_count > 0 && samples
cpu_ok   = tier == local && passes
cloud_ok = tier == cloud && passes
```

* **没测的那一档恒为 `false`**，并用 `p5_cpu_measured` / `p5_cloud_measured` 区分「没测」与「测了但不达标」——这正是 `false` 不能被读成「失败」的原因。
* **空完成**（HTTP 200 但内容为空）计入 `empty_completion_count`，且让本档 P5 不算通过：proposal 实际不可用，这是 §8 警告的静默失败形态。
* **样本不足**（`sample_count < 100`）**同样让本档布尔为 `false`**：布尔值是「本档是否满足 P5」的决策依据，一次 3 个样本的冒烟跑不足以说「满足」——那正是 P5 文档里样本量要求的本意。`p5_verdict` 在这种情况下会**第一句就说清**：延迟在预算内、但样本不足、本次**不作 P5 结论**，并建议 `--requests 100` 以上补测。「没测那一档」（`*_measured=false`）与「测了但不达标」（`*_measured=true` 且 `*_ok=false`）仍然分得开。
* `p5_verdict` 永远点名本档，并且**永远**补上「另一档本次未测」的句子——两档必须分开报。

## 统计口径（可复核）

* **分位数算法**：`nearest_rank`，`rank = ceil(percent * n / 100)`（至少 1），取排序后 `rank` 位。n=100 时 P95 = 第 95 个。输出里带 `percentile_method` 与 `samples`。
* **只统计成功样本**：失败/超时没有「proposal 延迟」，把它们塞进分布会让有病通道显得快。失败单独计入 `failure_count`，其中 `error_code == MODEL_HTTP` 的计入 `http_error_count`。
* **预热轮数 = 0**，并且如实输出 `warmup_requests: 0`：不偷偷丢掉第一次（通常最慢的）调用。
* **样本量**：docs/10 §5 要求 ≥100 次调用才有资格宣称 P5；默认 `--requests 30` 只够看趋势，正式判定请 `--requests 100`。
* **时钟只用于测量**：延迟来自每个调用前后的 `Instant`，只进统计；结果字段里没有任何墙上时钟读数（`generated_at_tick: null` 就是这个工具没有 world tick 的诚实表达，而不是拿 `Instant::now` 顶替）。

## 密钥卫生

* 密钥只从环境变量 `WORLDCREATION_MODEL_API_KEY` 读（`model-client` 的 anthropic 适配器也读同一个变量）。
* 报告里只有 `api_key_present: true/false`。
* `--base-url` 里的 userinfo 在**进入 spec 时**就被剥掉（`display_base_url`），只有开端口用原始值。
* 错误详情、health 文本、以及最终两份产物都会再过一遍 redactor：密钥本身、它的 percent-encoded 形式、所有 `scheme://user:pass@` 片段都会被替换成 `***`。
* **stderr 也一样**：连用法错误（例如「`--base-url` 不可用」会回引那个 URL）都先过 redactor 再打印——诊断信息也是输出，也可能夹带 userinfo。
* 若忘了设密钥而用 `--provider anthropic`：**退出码 2**（环境错误），而不是 30 个失败的请求。

## 测试策略

不需要真实模型，也不需要网络：

* `src/**` 的单元测试覆盖统计、脱敏、CLI 解析、P5 判定与渲染——端到端逻辑用 `model-client` 的 `MockModelPort` 走 `Ports` 这个注入点。
* `tests/cli.rs` 起**真二进制**，端点是一个纯 `std::net` 写的 loopback stub（`tests/support/mod.rs`）：`/health` 回 `{"status":"ok"}`，`/v1/chat/completions` 回 45/16 token 的 OpenAI 兼容响应；另有两种变体（HTTP 500、慢响应）用来测 `http_error_count` 与 deadline。
* 契约点名的用例都有：已知延迟序列的 P50/P95、空响应计数、`--requests 0` → 退出 2、`--json` 与人类可读一致、`base_url` userinfo 被剥、密钥不出现在任何输出。

```powershell
cargo test -p model-probe --all-targets
cargo clippy -p model-probe --all-targets --all-features -- -D warnings
cargo fmt -p model-probe -- --check
cargo run -p model-probe -- --help
```

## 依赖与边界

* 只依赖 `model-client`（走 `ModelPort`，**本 crate 里没有 HTTP**）与 `serde_json`。
* 额外依赖 `tokio`（仅 `rt` + `macros`）：`ModelPort::complete` 是 async trait，而这个同步的一次性 CLI 必须自带一个最小 runtime。这条已在 `docs/dependency-rules.json` 的 `model-probe` rationale 里写明。
* RNG 固定：`Sampling::greedy(64)`（温度 0、seed 0），请求带与生产同形的 JSON schema（`intent` 枚举），所以测的是**约束解码**路径，不是自由文本。

## 已知局限 / 契约歧义

1. **`--timeout-ms` 是契约外的扩展项**。§4.9 的 CLI 清单里没有它，但探针必须能给单请求设上限（否则一条挂住的通道会把工具一起挂住）。默认 20000，与 `model-client` 的 `DEFAULT_REQUEST_TIMEOUT_MS` 一致。
2. **真实端点未经端到端验证**：本 crate 的验证只到 loopback stub 与 mock 为止。真实 `llama-server`（`-ngl 0`，2138 ms 那组基线）与真实云端 API 的端到端需要主理人在接线后跑一次 `--requests 100` 留证。
3. **CPU 与 GPU 都归 "local" 档**：`--provider llama` 无法区分 `-ngl 0` 与全 GPU offload。若要在 GPU 机器上宣称「本地档满足 P5」，请在报告里附上 `llama-server` 的 offload 参数与 `/health` 的 `n_ctx`。
4. **`--concurrency > 1` 会把排队算进延迟**：延迟是「发出到回来」的墙钟时长，含队列等待。单 proposal 的 P5 请用默认 `--concurrency 1`。
5. **`p5_cpu_ok` / `p5_cloud_ok` 与「能否宣称」是同一件事**：布尔值就是「本档是否满足 P5」的决策依据，样本不足时也必须是 `false`（否则一次 3 个样本的冒烟跑会被读成「满足」）。`p5_sample_sufficient` 与 `p5_verdict` 负责把「延迟够了但样本不够」和「延迟不达标」讲清楚。

## 接线状态

本 crate 需要根 `Cargo.toml` 的 `members` 里加上一行 `"tools/dev/model-probe",` 之后才能用 `-p model-probe` 调用；这一行由主理人添加（并行施工单元不允许改根 `Cargo.toml`）。`justfile` 的接线同理。