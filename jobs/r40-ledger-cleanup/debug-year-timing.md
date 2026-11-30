# R40 debug 一年实测（8,760 tick）原始记录

- 命令：`worldctl new --seed 1 --archetype realistic_earth --beings 28`（不带 `--name`，默认 `类地世界`）
- 构建：**debug**（`cargo run`，无 `--release`）
- 墙钟：tick 一次 **148.96 秒**（`Stopwatch` 计时，含进程启动与装载）
- 结果：`state_hash=5ddcfcc0…`、28 alive / 28 being、events 4,069、archive 8,674 条 / 789,080 字节、payload 475,386 字节、treasury 1758、species 128、health 全零
- 对照 R38 release：同 `state_hash=5ddcfcc0…`、同 28 alive / 28 being、同 events 4,069、同 payload 475,386 字节、同 treasury 1758
- 偏差记录：第一次带 `--name r40debug` 跑出 `world_id=7c04c158…`、一年 `09ad77bb…` / 27 alive，名字进 `world_id` 再进 RNG 分流；该读数只作偏差证据，不进基线
