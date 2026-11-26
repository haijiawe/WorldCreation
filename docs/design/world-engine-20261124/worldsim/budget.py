"""Runtime budget and latency accounting."""
from __future__ import annotations

import time
from dataclasses import dataclass, field


@dataclass
class RuntimeBudget:
    max_model_calls: int
    max_thoughts: int
    max_tokens: int
    max_cpu_seconds: float
    max_p95_step_ms: float
    model_calls: int = 0
    thoughts: int = 0
    tokens: int = 0
    steps_ms: list[float] = field(default_factory=list)
    started: float = field(default_factory=time.perf_counter)
    degraded: bool = False

    def record_thought(self, model_call: bool = False, tokens: int = 0) -> None:
        self.thoughts += 1
        if model_call:
            self.model_calls += 1
        self.tokens += tokens

    def record_step(self, elapsed_ms: float) -> None:
        self.steps_ms.append(float(elapsed_ms))
        if elapsed_ms > self.max_p95_step_ms:
            self.degraded = True

    def p95(self) -> float:
        if not self.steps_ms:
            return 0.0
        values = sorted(self.steps_ms)
        idx = min(len(values) - 1, int(0.95 * len(values)))
        return values[idx]

    def check(self) -> dict:
        elapsed = time.perf_counter() - self.started
        p95 = self.p95()
        ok = (
            self.model_calls <= self.max_model_calls
            and self.thoughts <= self.max_thoughts
            and self.tokens <= self.max_tokens
            and elapsed <= self.max_cpu_seconds
            and p95 <= self.max_p95_step_ms
        )
        return {
            "ok": ok,
            "model_calls": self.model_calls,
            "thoughts": self.thoughts,
            "tokens": self.tokens,
            "cpu_seconds": round(elapsed, 4),
            "p95_step_ms": round(p95, 4),
            "steps": len(self.steps_ms),
            "degraded": self.degraded,
        }
