import json
import pathlib

BASE = pathlib.Path(r"D:\WorldCreation\.tmp")
out = []
for seed in range(1, 7):
    old = json.loads((BASE / "g1-seeds-ordinal" / f"seed{seed}.json").read_text(encoding="utf-8-sig"))
    new = json.loads((BASE / "g1-seeds-grid" / f"seed{seed}.json").read_text(encoding="utf-8-sig"))
    go, gn = old["grain_by_location"], new["grain_by_location"]
    opened = [k for k in gn if go.get(k, 0) == 0 and gn[k] > 0]
    closed = [k for k in go if gn.get(k, 0) == 0 and go[k] > 0]
    changed = [(k, go.get(k, 0), gn.get(k, 0)) for k in sorted(set(go) | set(gn)) if go.get(k, 0) != gn.get(k, 0)]
    out.append(
        "seed {}: opened={} closed={} changed={} {}".format(seed, len(opened), len(closed), len(changed), changed)
    )
print("\n".join(out))
(BASE / "g1-criterion.txt").write_text("\n".join(out) + "\n", encoding="utf-8", newline="\n")
