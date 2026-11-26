import json
import pathlib

BASE = pathlib.Path(r"D:\WorldCreation\.tmp")
ARMS = ("trade_off", "trade_on", "movement_on", "world_live", "forage_only")

lines = []
for name in ARMS:
    old = json.loads((BASE / "g1-arms-ordinal" / f"{name}.json").read_text(encoding="utf-8-sig"))
    new = json.loads((BASE / "g1-arms" / f"{name}.json").read_text(encoding="utf-8-sig"))
    lines.append(
        "{:12s} ordinal alive={:4d} births={:2d} deaths={:3d} shipped={:6d} | "
        "grid alive={:4d} births={:2d} deaths={:3d} shipped={:6d}".format(
            name,
            old["alive"], old["births"], old["deaths"], old["transport"]["shipped"],
            new["alive"], new["births"], new["deaths"], new["transport"]["shipped"],
        )
    )
for seed in range(1, 7):
    old = json.loads((BASE / "g1-seeds-ordinal" / f"seed{seed}.json").read_text(encoding="utf-8-sig"))
    new = json.loads((BASE / "g1-seeds-grid" / f"seed{seed}.json").read_text(encoding="utf-8-sig"))
    lines.append(
        "seed {}: ordinal alive={:4d} shipped={:6d} | grid alive={:4d} shipped={:6d}".format(
            seed,
            old["alive"], old["transport"]["shipped"],
            new["alive"], new["transport"]["shipped"],
        )
    )
print("\n".join(lines))
(BASE / "g1-control.txt").write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
