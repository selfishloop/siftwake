//! Validation harness, see docs/VALIDATION-PLAN-0.3.4.md. Modes print one
//! JSON object per line and end with a status of PASS or FAIL.
mod correct;
mod data;
mod faults;
mod model;
mod perf;
mod process;
mod tantivy_arm;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub fn arg<T: std::str::FromStr>(n: usize, default: T) -> T {
    (std::env::args().nth(n)).map_or(default, |s| s.parse().ok().expect("argument"))
}

/// `SIFTWAKE_LIGHT=1` runs every mode with the light WAL layer on.
pub fn light() -> bool {
    std::env::var("SIFTWAKE_LIGHT").is_ok_and(|v| v == "1")
}

fn main() {
    let dir = arg(2, String::from("data"));
    let name = || arg(3, String::new());
    let result = match arg(1, String::new()).as_str() {
        "correct" => correct::run(&dir, arg(3, 5000)),
        "writer" => faults::writer(&dir, arg(3, 3000), arg(4, 40), arg(5, 0) == 1, arg(6, 0)),
        "verify" => faults::verify_cli(&dir, arg(3, 3000), arg(4, 40), arg(5, 0) == 1, arg(6, 0)),
        "kill" => faults::kill(&dir, arg(3, 100), arg(4, 0) == 1),
        "full" => faults::full(&dir, arg(3, 60), arg(4, 0) == 1),
        "load" => perf::load(&dir, &name(), arg(4, 10_000), arg(5, 0), arg(6, 1000)),
        "search" => perf::search(&dir, &name(), arg(4, 10_000), arg(5, 200)),
        "range" => perf::range(&dir, arg(3, 10_000), arg(4, 30)),
        "ram" => perf::ram(&dir, &name(), arg(4, 10_000)),
        #[cfg(merge_all)]
        "merge" => perf::merge(&dir, arg(3, 10_000), arg(4, 0) == 1),
        "commit" => perf::commit(
            &dir,
            &name(),
            arg(4, 10_000),
            arg(5, 1),
            arg(6, 10),
            arg(7, 0) == 1,
        ),
        "concurrent" => {
            perf::concurrent(&dir, arg(3, 10_000), arg(4, 4), arg(5, 10), arg(6, 0) == 1)
        }
        "churn" => perf::churn(&dir, arg(3, 10_000), arg(4, 3)),
        "soak" => perf::soak(
            &dir,
            arg(3, 10_000),
            arg(4, 60),
            arg(5, 0) == 1,
            arg(6, 1) == 1,
            arg(7, 0),
        ),
        other => Err(format!("unknown mode {other:?}").into()),
    };
    if let Err(e) = result {
        println!(
            "{}",
            serde_json::json!({"status": "FAIL", "error": e.to_string()})
        );
        std::process::exit(1);
    }
}
