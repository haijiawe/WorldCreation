"""Compare the cohort anchors (±1% beings) against the 1,000-being baseline runs.

Prints, per arm: alive/births/deaths drift, the largest per-location death drift,
the largest per-location GRAIN drift, the transport drift and the settlement share.
Nothing here is a gate; it is the measurement the tolerance reasons cite.
"""

import json
import pathlib

EVIDENCE = pathlib.Path(r"D:\WorldCreation\jobs\JOB-0029-population-gate-arms\evidence")


def load(name):
    return json.loads((EVIDENCE / name).read_text(encoding="utf-8"))


def share(report):
    location, alive = max(report["alive_by_location"].items(), key=lambda kv: kv[1])
    return location, alive, 100.0 * alive / report["alive"]


def compare(arm):
    base = load(f"{arm}-run1.json")
    print(f"=== {arm} ===")
    loc, alive, pct = share(base)
    print(f"  baseline: alive={base['alive']} births={base['births']} deaths={base['deaths']} "
          f"max settlement {loc}={alive} ({pct:.2f}%)")
    for beings, label in ((990, "beings990"), (1010, "beings1010")):
        other = load(f"anchor-{arm}-{label}.json")
        loc2, alive2, pct2 = share(other)
        print(f"  {label}: alive={other['alive']} ({other['alive'] - base['alive']:+}) "
              f"births={other['births']} ({other['births'] - base['births']:+}) "
              f"deaths={other['deaths']} ({other['deaths'] - base['deaths']:+}) "
              f"max settlement {loc2}={alive2} ({pct2:.2f}%)")
        keys = sorted(set(base["deaths_by_location"]) | set(other["deaths_by_location"]))
        drift = sorted(
            ((abs(other["deaths_by_location"].get(k, 0) - base["deaths_by_location"].get(k, 0)), k,
              base["deaths_by_location"].get(k, 0), other["deaths_by_location"].get(k, 0))
             for k in keys), reverse=True)
        print("    deaths_by_location drift: " + ", ".join(
            f"{k} {b}->{m} ({m - b:+})" for _, k, b, m in drift[:4]))
        gkeys = sorted(set(base["grain_by_location"]) | set(other["grain_by_location"]))
        grain = sorted(
            ((abs(other["grain_by_location"].get(k, 0) - base["grain_by_location"].get(k, 0)), k,
              base["grain_by_location"].get(k, 0), other["grain_by_location"].get(k, 0))
             for k in gkeys), reverse=True)
        print("    grain drift: " + ", ".join(f"{k} {b}->{m} ({m - b:+})" for _, k, b, m in grain[:3]))
        for counter in ("shipped", "delivered", "burned", "levy"):
            b = base["transport"][counter]
            m = other["transport"][counter]
            pct_drift = 0.0 if b == 0 else 100.0 * (m - b) / b
            print(f"    {counter}: {b} -> {m} ({pct_drift:+.2f}%)")
        new_locations = sorted(set(other["deaths_by_location"]) - set(base["deaths_by_location"]))
        print(f"    deaths at locations with no baseline deaths: {new_locations or 'none'}")


for arm in ("movement_on", "world_live"):
    compare(arm)
    print()