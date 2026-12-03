//! Seeded authorization action choices and exact ITF observations.
use serde::Serialize;
use worth_dst::{DstRunner, Seed, Spec};

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Row {
    pub took: &'static str,
    pub accepted: bool,
    pub gesture: bool,
    pub branch: bool,
    pub fork: bool,
    pub personal: bool,
    pub clock_allowed: bool,
    pub eligible: bool,
    pub before: u64,
    pub after: u64,
    pub target: u64,
    pub root: u64,
    pub resource: u64,
    pub depth: u64,
}

pub(super) fn seeds(case: &str, mut exercise: impl FnMut(u64, usize) -> Vec<Row>) {
    for seed in 0..256 {
        let mut states = vec![Row {
            took: "Init",
            ..Row::default()
        }];
        DstRunner::run(&Spec::new(Seed::new(seed), 0, 1), |_, runner| {
            let choice = runner.rng().pick(&[0, 1, 2, 3]);
            states.extend(exercise(seed, choice));
            Ok::<_, std::io::Error>(())
        })
        .unwrap();
        if let Some(directory) = std::env::var_os("WORTH_DST_TRACE_DIR") {
            let directory = std::path::PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            let trace = serde_json::json!({ "#meta": { "format": "ITF" }, "states": states });
            std::fs::write(
                directory.join(format!("auth_{case}_{seed}.itf.json")),
                serde_json::to_vec(&trace).unwrap(),
            )
            .unwrap();
        }
    }
}
