"""Double-entry resource ledger.

Every posting has a debit account and a credit account for one resource.
Transfers conserve the resource; sources/sinks use explicit ``env:`` accounts.
This is intentionally stricter than a plain inventory dict: if a resource
appears or disappears, it must appear in the transaction log.
"""
from __future__ import annotations

from dataclasses import dataclass, asdict
from typing import Iterable

from .config import EPS


PROTECTED_PREFIXES = ("npc:", "cell:", "market:", "government:")


@dataclass(frozen=True)
class Transaction:
    tx_id: str
    day: int
    resource: str
    debit: str
    credit: str
    amount: float
    reason: str


class Ledger:
    def __init__(self) -> None:
        self._balances: dict[str, dict[str, float]] = {}
        self.transactions: list[Transaction] = []
        self._next_id = 0

    # ---------- balances ----------
    def balance(self, resource: str, account: str) -> float:
        return self._balances.get(resource, {}).get(account, 0.0)

    def accounts(self, resource: str | None = None) -> dict[str, float]:
        if resource is not None:
            return dict(self._balances.get(resource, {}))
        merged: dict[str, float] = {}
        for res, accounts in self._balances.items():
            for account, value in accounts.items():
                merged[f"{account}|{res}"] = value
        return merged

    def _add(self, resource: str, account: str, delta: float) -> None:
        bucket = self._balances.setdefault(resource, {})
        bucket[account] = bucket.get(account, 0.0) + delta

    # ---------- postings ----------
    def post(
        self,
        resource: str,
        debit: str,
        credit: str,
        amount: float,
        reason: str,
        day: int,
    ) -> Transaction:
        if amount <= 0:
            raise ValueError("amount must be positive")
        if debit == credit:
            raise ValueError("debit and credit must differ")
        self._next_id += 1
        tx = Transaction(
            tx_id=f"tx{self._next_id:08d}",
            day=day,
            resource=resource,
            debit=debit,
            credit=credit,
            amount=float(amount),
            reason=reason,
        )
        self._add(resource, debit, -amount)
        self._add(resource, credit, amount)
        self.transactions.append(tx)
        return tx

    def mint(self, resource: str, account: str, amount: float, reason: str, day: int) -> Transaction:
        return self.post(resource, f"env:source:{resource}", account, amount, reason, day)

    def burn(self, resource: str, account: str, amount: float, reason: str, day: int) -> Transaction:
        return self.post(resource, account, f"env:sink:{resource}", amount, reason, day)

    def transfer(
        self,
        resource: str,
        debit: str,
        credit: str,
        amount: float,
        reason: str,
        day: int,
    ) -> Transaction:
        return self.post(resource, debit, credit, amount, reason, day)

    def convert(
        self,
        from_resource: str,
        from_account: str,
        to_resource: str,
        to_account: str,
        amount_in: float,
        efficiency: float,
        reason: str,
        day: int,
    ) -> tuple[Transaction, Transaction]:
        """Convert one resource to another with an explicit respiration sink.

        The unused fraction is burned from the source resource, so no mass is
        silently created.
        """
        if not 0.0 < efficiency <= 1.0:
            raise ValueError("efficiency must be in (0, 1]")
        amount_out = amount_in * efficiency
        loss = amount_in - amount_out
        tx1 = self.post(from_resource, from_account, f"env:sink:{from_resource}:conversion", amount_in, reason, day)
        tx2 = self.post(to_resource, f"env:source:{to_resource}:conversion", to_account, amount_out, reason, day)
        if loss > EPS:
            self.post(from_resource, f"env:source:{from_resource}:conversion", f"env:sink:{from_resource}:conversion", loss, f"{reason}:loss", day)
        return tx1, tx2

    # ---------- checks ----------
    def protected_negative(self) -> list[tuple[str, str, float]]:
        bad = []
        for resource, accounts in self._balances.items():
            for account, value in accounts.items():
                if account.startswith(PROTECTED_PREFIXES) and value < -EPS:
                    bad.append((resource, account, value))
        return bad

    def conservation_error(self, resource: str) -> float:
        return sum(self._balances.get(resource, {}).values())

    def resource_total(self, resource: str, prefixes: Iterable[str] = PROTECTED_PREFIXES) -> float:
        return sum(
            value
            for account, value in self._balances.get(resource, {}).items()
            if account.startswith(tuple(prefixes))
        )

    def check(self) -> dict:
        negative = self.protected_negative()
        resources = sorted(self._balances)
        return {
            "tx_count": len(self.transactions),
            "negative": negative,
            "conservation": {r: self.conservation_error(r) for r in resources},
            "resource_totals": {r: self.resource_total(r) for r in resources},
        }

    def snapshot(self) -> dict:
        return {
            "balances": {res: dict(accounts) for res, accounts in self._balances.items()},
            "tx_count": len(self.transactions),
            "last_tx": asdict(self.transactions[-1]) if self.transactions else None,
        }
