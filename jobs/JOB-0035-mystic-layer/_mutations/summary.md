| # | 变异 | 改了什么 | 抓它的测试 | exit | 失败数 | 还原 |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | `m1-realm-polarity` | 把 realm_of 的比较方向翻成 <=（修为越多境界越低） | `realm_of_never_decreases_as_units_grow` | 101 | 1 | True |
| 2 | `m2-realm-threshold-flat` | 把筑基门槛从 10_000 压到 1_000（阈值表不再严格递增） | `realm_ladder_is_closed_and_strictly_increasing` | 101 | 1 | True |
| 3 | `m3-cost-ceiling` | 把最高一档突破代价从 250/200/150 抬到 400/300/200（合计 900 > 上界 600） | `every_breakthrough_cost_stays_within_its_ceiling` | 101 | 1 | True |
| 4 | `m4-cooldown-off` | 把 evaluate 的冷却分支短路掉（天谴可在冷区内连发） | `cooldown_blocks_every_reroll_inside_the_window` | 101 | 1 | True |
| 5 | `m5-myth-audit-off` | 把神话层的 echo 审计短路掉（事实被改写也报 OK） | `audit_detects_a_rewritten_fact` | 101 | 1 | True |
| 6 | `m6-prophecy-audit-off` | 把预言层的 echo 审计短路掉（事实被改写也报 OK） | `audit_detects_a_rewritten_fact` | 101 | 1 | True |
| 7 | `m7-divination-moment-blind` | 把时刻的四个分量从派生种子里抹成 0（占卜对时刻不再敏感） | `every_input_component_changes_the_derived_seed` | 101 | 1 | True |
| 8 | `m8-karma-credit-skew` | 让贷方记 amount-1（借贷不再等额，业力凭空少一毫） | `two_sides_stay_equal_across_a_busy_ledger` | 101 | 1 | True |
