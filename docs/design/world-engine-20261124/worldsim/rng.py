"""Deterministic seed tree.

A single master seed derives named streams; adding/removing a stream does not
silently change another stream's sequence.
"""
from __future__ import annotations

import hashlib
import random


class SeedTree:
    def __init__(self, seed: int | str):
        self.seed = str(seed)

    def derive(self, path: str) -> int:
        digest = hashlib.sha256(f"{self.seed}:{path}".encode("utf-8")).hexdigest()
        return int(digest[:16], 16)

    def stream(self, path: str) -> random.Random:
        return random.Random(self.derive(path))
