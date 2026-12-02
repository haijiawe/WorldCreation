use population_baseline::{Baseline, ARMS};

fn main() {
    let baseline = Baseline::load();
    let mut out = serde_json::Map::new();
    for arm in ARMS {
        let report = baseline.measure(arm);
        out.insert(arm.to_owned(), report.json());
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::Value::Object(out)).expect("serialises")
    );
}
