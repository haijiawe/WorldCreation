// R78 取证复现：把六臂的完整计数字段打成一个 JSON 数组，供 `repin-baseline.mjs` 读取。
// 只在需要重测六臂锚点时手动运行，不参与 `cargo test --workspace` 或 `just verify`：
//   cargo run -p population-baseline --example measure_arms > jobs/r78-topsoil/measured-arms.json
use population_baseline::{Baseline, ARMS};

fn main() {
    let baseline = Baseline::load();
    let mut readings = Vec::new();
    for arm in ARMS {
        let report = baseline.measure(arm);
        readings.push(serde_json::json!({
            "arm": arm,
            "report": {
                "alive": report.alive,
                "births": report.births,
                "deaths": report.deaths,
                "deaths_by_location": report.deaths_by_location,
                "grain_by_location": report.grain_by_location,
                "transport": {
                    "shipped": report.shipped,
                    "delivered": report.delivered,
                    "burned": report.burned,
                    "levy": report.levy,
                },
                "state_hash": report.state_hash,
            }
        }));
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&readings).expect("serialize readings")
    );
}
